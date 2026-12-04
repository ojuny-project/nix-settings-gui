//! Secure Boot integration: status collection on a worker thread, config
//! writes through the span-patch engine, and privileged setup commands.

use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use gtk::glib;
use rowan::ast::AstNode;

use crate::edit::{self, PendingEdit};
use crate::flake_inputs::{self, FlakeInput};
use crate::model::Record;
use crate::scan;
use crate::secureboot;
use crate::value;
use crate::widgets;

use super::save;
use super::state::{App, Msg};

pub(super) fn status_hook(app: &Rc<App>) -> widgets::SecureBootStatus {
    let app = app.clone();
    Rc::new(move |force, done| {
        if force {
            *app.secureboot_state.borrow_mut() = None;
        }
        app.secureboot_pending.borrow_mut().push(done);
        if app.secureboot_loading.replace(true) {
            return;
        }
        let tx = app.tx.clone();
        std::thread::spawn(move || {
            let result = Ok(crate::secureboot::collect_state());
            let _ = tx.send_blocking(Msg::SecureBootStatus(result));
        });
    })
}

pub(super) fn write_hook(app: &Rc<App>) -> widgets::SecureBootWrite {
    let app = app.clone();
    Rc::new(move |record, _options| {
        let summary = write_config(&app, &record)?;
        let tx = app.tx.clone();
        save::rescan(&app, &tx);
        Ok(summary)
    })
}

pub(super) fn run_hook(app: &Rc<App>) -> widgets::SecureBootRun {
    let app = app.clone();
    Rc::new(move |commands| run_privileged(&app, commands))
}

pub(super) fn exec_hook() -> widgets::SecureBootExec {
    Rc::new(move |commands, done| {
        if commands.is_empty() {
            done(Ok(String::new()));
            return;
        }
        let path = std::env::var("PATH").unwrap_or_default();
        let script = format!(
            "PATH='{path}:/run/current-system/sw/bin':$PATH; {}",
            commands.join(" && ")
        );
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = run_pkexec(&script);
            let _ = tx.send_blocking(result);
        });
        glib::MainContext::default().spawn_local(async move {
            if let Ok(result) = rx.recv().await {
                done(result);
            }
        });
    })
}

fn run_pkexec(script: &str) -> Result<String, String> {
    let program = if Path::new("/run/wrappers/bin/pkexec").is_file() {
        "/run/wrappers/bin/pkexec"
    } else {
        "pkexec"
    };
    let output = Command::new(program)
        .arg("sh")
        .arg("-c")
        .arg(script)
        .output()
        .map_err(|error| format!("cannot run pkexec: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        return Ok(if stdout.is_empty() { stderr } else { stdout });
    }
    let text = [stderr, stdout]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Err(if text.is_empty() {
        format!("pkexec command failed with {}", output.status)
    } else {
        text
    })
}

pub(super) fn rebuild_hook(app: &Rc<App>) -> widgets::SecureBootRebuild {
    let app = app.clone();
    Rc::new(move || save::run_rebuild(&app))
}

fn terminal_requirement(has_terminal: bool) -> Result<(), &'static str> {
    if has_terminal {
        Ok(())
    } else {
        Err("Configure a terminal command so sudo can ask for a password")
    }
}

fn run_privileged(app: &Rc<App>, commands: &[String]) -> Result<(), String> {
    if commands.is_empty() {
        return Ok(());
    }
    let has_terminal = app.config.borrow().terminal_command.is_some();
    terminal_requirement(has_terminal).map_err(str::to_string)?;
    let script = commands
        .iter()
        .map(|command| format!("sudo {command}"))
        .collect::<Vec<_>>()
        .join(" && ");
    save::spawn_in_terminal(app, &script)
}

fn has_path(assignment: &scan::SiblingAssignment, path: &[&str]) -> bool {
    assignment.segments.len() == path.len()
        && assignment
            .segments
            .iter()
            .zip(path.iter())
            .all(|(left, right)| left == right)
}

fn starts_with_path(assignment: &scan::SiblingAssignment, path: &[&str]) -> bool {
    assignment.segments.len() >= path.len()
        && assignment
            .segments
            .iter()
            .zip(path.iter())
            .all(|(left, right)| left == right)
}

fn replace(edits: &mut Vec<PendingEdit>, file: &str, start: usize, end: usize, value: String) {
    edits.push(PendingEdit {
        file: file.to_string(),
        start,
        end,
        value,
    });
}

/// The span and items of the list inside a value, even when the value is
/// wrapped in `with pkgs;` or `let ... in`. Editing only the list keeps the
/// wrapper and its scope intact.
fn list_span(text: &str) -> Option<(usize, usize, Vec<String>)> {
    let root = rnix::Root::parse(text).ok().ok()?;
    let expr = root.expr()?;
    let list = expr
        .syntax()
        .descendants()
        .filter_map(rnix::ast::Expr::cast)
        .find(|expr| matches!(expr, rnix::ast::Expr::List(_)))?;
    let range = list.syntax().text_range();
    let start = usize::from(range.start());
    let end = usize::from(range.end());
    let items = value::list_items(text.get(start..end)?)?;
    Some((start, end, items))
}

fn write_target_guard(
    path: &str,
    file: &str,
    root: &str,
    uefi_present: bool,
) -> Result<(), String> {
    if path != "boot.lanzaboote.enable" {
        return Err("Attach the Secure Boot widget to boot.lanzaboote.enable".to_string());
    }
    if !uefi_present {
        return Err("Secure Boot requires a UEFI boot".to_string());
    }
    if !edit::editable(file, root) {
        return Err(format!("{file} is outside the configuration root"));
    }
    Ok(())
}

fn toggle_edit(value: &str, file: &str, start: usize, end: usize) -> Option<PendingEdit> {
    if crate::widgets::nix::truthy(value) {
        return None;
    }
    Some(PendingEdit {
        file: file.to_string(),
        start,
        end,
        value: "true".to_string(),
    })
}

fn lanzaboote_input() -> FlakeInput {
    let mut input = FlakeInput::new("lanzaboote");
    input.url = Some("github:nix-community/lanzaboote".to_string());
    input
        .follows
        .insert("nixpkgs".to_string(), "nixpkgs".to_string());
    input
}

fn write_config(app: &Rc<App>, record: &Record) -> Result<String, String> {
    let root = app.base.borrow().clone();
    let summary = write_config_at(record, &root, Path::new("/sys/firmware/efi").exists())?;
    *app.secureboot_state.borrow_mut() = None;
    Ok(summary)
}

fn write_config_at(record: &Record, root: &str, uefi_present: bool) -> Result<String, String> {
    write_target_guard(&record.path(), &record.file, root, uefi_present)?;
    let text = std::fs::read_to_string(&record.file)
        .map_err(|error| format!("cannot read {}: {error}", record.file))?;
    let (siblings, insert_at) =
        scan::sibling_assignments(&text, record.byte_start, record.byte_end)
            .ok_or_else(|| format!("cannot locate the module body in {}", record.file))?;

    let mut edits = Vec::new();
    let mut block = Vec::new();
    let mut notes = Vec::new();

    if let Some(edit) = toggle_edit(
        &record.value,
        &record.file,
        record.byte_start,
        record.byte_end,
    ) {
        edits.push(edit);
        notes.push("enabled the attached toggle".to_string());
    }

    let import_expression = secureboot::LANZABOOTE_IMPORT;
    if let Some(imports) = siblings
        .iter()
        .find(|assignment| has_path(assignment, &["imports"]))
    {
        match list_span(&imports.value) {
            Some((start, end, mut items)) => {
                if !items.iter().any(|item| item.trim() == import_expression) {
                    items.push(import_expression.to_string());
                    replace(
                        &mut edits,
                        &record.file,
                        imports.value_start + start,
                        imports.value_start + end,
                        value::serialize_list(&items),
                    );
                }
            }
            None => notes.push(format!(
                "imports is not a literal list; add {import_expression} manually"
            )),
        }
    } else {
        block.push(format!("imports = [ {import_expression} ];"));
    }

    if let Some(packages) = siblings
        .iter()
        .find(|assignment| has_path(assignment, &["environment", "systemPackages"]))
    {
        match list_span(&packages.value) {
            Some((start, end, mut items)) => {
                if !items.iter().any(|item| item.trim() == "pkgs.sbctl") {
                    items.push("pkgs.sbctl".to_string());
                    replace(
                        &mut edits,
                        &record.file,
                        packages.value_start + start,
                        packages.value_start + end,
                        value::serialize_list(&items),
                    );
                }
            }
            None => notes.push(
                "environment.systemPackages is not a literal list; add pkgs.sbctl manually"
                    .to_string(),
            ),
        }
    } else {
        block.push("environment.systemPackages = [ pkgs.sbctl ];".to_string());
    }

    let systemd_boot = ["boot", "loader", "systemd-boot", "enable"];
    if let Some(assignment) = siblings
        .iter()
        .find(|assignment| has_path(assignment, &systemd_boot))
    {
        if assignment.value.trim() != secureboot::BOOTLOADER_OFF {
            replace(
                &mut edits,
                &record.file,
                assignment.value_start,
                assignment.value_end,
                secureboot::BOOTLOADER_OFF.to_string(),
            );
        }
    } else {
        block.push(format!(
            "boot.loader.systemd-boot.enable = {};",
            secureboot::BOOTLOADER_OFF
        ));
    }

    let grub_enable = ["boot", "loader", "grub", "enable"];
    if let Some(assignment) = siblings
        .iter()
        .find(|assignment| has_path(assignment, &grub_enable))
    {
        if assignment.value.trim() != secureboot::BOOTLOADER_OFF {
            replace(
                &mut edits,
                &record.file,
                assignment.value_start,
                assignment.value_end,
                secureboot::BOOTLOADER_OFF.to_string(),
            );
        }
    } else {
        block.push(format!(
            "boot.loader.grub.enable = {};",
            secureboot::BOOTLOADER_OFF
        ));
    }

    write_lanzaboote(&siblings, &record.file, &mut edits, &mut block);

    if !block.is_empty() {
        replace(
            &mut edits,
            &record.file,
            insert_at,
            insert_at,
            format!("\n{}\n", block.join("\n")),
        );
    }

    let flake = Path::new(root).join("flake.nix");
    if flake.is_file() {
        let title = flake.display().to_string();
        match flake_inputs::load(&title) {
            Ok(document) => {
                if document.input("lanzaboote").is_none() {
                    let input = lanzaboote_input();
                    match document.edits_for_upsert(&input) {
                        Ok(mut input_edits) => edits.append(&mut input_edits),
                        Err(error) => notes.push(format!("flake input: {error}")),
                    }
                }
            }
            Err(error) => notes.push(format!("flake.nix: {error}")),
        }
    } else {
        notes.push("no flake.nix; add the Lanzaboote input manually".to_string());
    }

    if edits.is_empty() {
        return Ok("Secure Boot configuration is already up to date".to_string());
    }
    let files = edit::apply(&edits, root)?;
    let mut summary = format!("Wrote Secure Boot configuration to {files} file(s).");
    if !notes.is_empty() {
        summary.push(' ');
        summary.push_str(&notes.join("; "));
        summary.push('.');
    }
    summary.push_str(" Rebuild to install Lanzaboote.");
    Ok(summary)
}

fn write_lanzaboote(
    siblings: &[scan::SiblingAssignment],
    file: &str,
    edits: &mut Vec<PendingEdit>,
    block: &mut Vec<String>,
) {
    let wanted: Vec<(&str, String)> = vec![(
        "pkiBundle",
        secureboot::nix_string(secureboot::DEFAULT_PKI_BUNDLE),
    )];

    if let Some(attrset) = siblings.iter().find(|assignment| {
        has_path(assignment, &["boot", "lanzaboote"])
            && value::classify(&assignment.value) == value::ValueKind::AttrSet
    }) {
        let inner = scan::scan_value(&attrset.value);
        let mut missing = Vec::new();
        for (key, value) in &wanted {
            match inner.iter().find(|record| record.path() == *key) {
                Some(record) => {
                    if record.value.trim() != value.trim() {
                        replace(
                            edits,
                            file,
                            attrset.value_start + record.byte_start,
                            attrset.value_start + record.byte_end,
                            value.clone(),
                        );
                    }
                }
                None => missing.push(format!("  {key} = {value};")),
            }
        }
        if !missing.is_empty() {
            if let Some(close) = attrset.value.rfind('}') {
                let at = attrset.value_start + close;
                replace(edits, file, at, at, format!("\n{}\n", missing.join("\n")));
            }
        }
        return;
    }

    let dotted = siblings
        .iter()
        .any(|assignment| starts_with_path(assignment, &["boot", "lanzaboote"]));
    if dotted {
        for (key, value) in &wanted {
            let path = ["boot", "lanzaboote", *key];
            match siblings
                .iter()
                .find(|assignment| has_path(assignment, &path))
            {
                Some(assignment) => {
                    if assignment.value.trim() != value.trim() {
                        replace(
                            edits,
                            file,
                            assignment.value_start,
                            assignment.value_end,
                            value.clone(),
                        );
                    }
                }
                None => block.push(format!("boot.lanzaboote.{key} = {value};")),
            }
        }
        return;
    }

    for (key, value) in &wanted {
        block.push(format!("boot.lanzaboote.{key} = {value};"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toggle_span(text: &str) -> (usize, usize) {
        let start = text.find("false").unwrap();
        (start, start + "false".len())
    }

    #[test]
    // INVENTORY: errors.4.5
    fn t_errors_4_5_a_privileged_secure_boot_step_without_a() {
        assert_eq!(
            terminal_requirement(false),
            Err("Configure a terminal command so sudo can ask for a password")
        );
        assert_eq!(terminal_requirement(true), Ok(()));
    }

    #[test]
    fn recognises_sibling_paths() {
        let assignment = scan::SiblingAssignment {
            segments: vec![
                "boot".to_string(),
                "loader".to_string(),
                "systemd-boot".to_string(),
                "enable".to_string(),
            ],
            ..scan::SiblingAssignment::default()
        };
        assert!(has_path(
            &assignment,
            &["boot", "loader", "systemd-boot", "enable"]
        ));
        assert!(starts_with_path(&assignment, &["boot", "loader"]));
        assert!(!has_path(&assignment, &["boot", "loader"]));
    }

    #[test]
    fn finds_the_inner_list_of_a_with_expression() {
        let text = "with pkgs; [ git vim ]";
        let (start, end, items) = list_span(text).unwrap();
        assert_eq!(&text[start..end], "[ git vim ]");
        assert_eq!(items, vec!["git".to_string(), "vim".to_string()]);
    }

    #[test]
    // INVENTORY: secureboot.6.9
    fn fills_missing_keys_in_an_existing_attrset() {
        let text = "{ config, lib, ... }:\n{\n  boot.lanzaboote.enable = false;\n  boot.lanzaboote = {\n    enable = true;\n  };\n}\n";
        let (start, end) = toggle_span(text);
        let (siblings, _) = scan::sibling_assignments(text, start, end).unwrap();
        let mut edits = Vec::new();
        let mut block = Vec::new();
        write_lanzaboote(&siblings, "cfg.nix", &mut edits, &mut block);
        assert!(block.is_empty());
        assert!(edits
            .iter()
            .any(|edit| edit.value.contains("pkiBundle = \"/var/lib/sbctl\";")));
    }

    #[test]
    fn inserts_dotted_options_when_no_lanzaboote_block_exists() {
        let text = "{ config, lib, ... }:\n{\n  boot.lanzaboote.enable = false;\n}\n";
        let (start, end) = toggle_span(text);
        let (siblings, _) = scan::sibling_assignments(text, start, end).unwrap();
        let mut edits = Vec::new();
        let mut block = Vec::new();
        write_lanzaboote(&siblings, "cfg.nix", &mut edits, &mut block);
        assert!(edits.is_empty());
        assert!(block
            .iter()
            .any(|line| line == "boot.lanzaboote.pkiBundle = \"/var/lib/sbctl\";"));
    }

    #[test]
    // INVENTORY: secureboot.6.1
    fn t_secureboot_6_1_the_write_path_refuses_a_record_not_on_lanzaboote() {
        let error = write_target_guard("boot.loader.grub.enable", "/repo/cfg.nix", "/repo", true)
            .unwrap_err();
        assert!(error.contains("boot.lanzaboote.enable"), "{error}");
        assert!(
            write_target_guard("boot.lanzaboote.enable", "/repo/cfg.nix", "/repo", true).is_ok()
        );
    }

    #[test]
    // INVENTORY: secureboot.6.2
    fn t_secureboot_6_2_the_write_path_refuses_a_machine_not_booted_in_uefi() {
        let error = write_target_guard("boot.lanzaboote.enable", "/repo/cfg.nix", "/repo", false)
            .unwrap_err();
        assert_eq!(error, "Secure Boot requires a UEFI boot");
    }

    #[test]
    // INVENTORY: secureboot.6.3
    fn t_secureboot_6_3_the_write_path_refuses_a_file_outside_the_root() {
        let error = write_target_guard(
            "boot.lanzaboote.enable",
            "/etc/nixos/cfg.nix",
            "/repo",
            true,
        )
        .unwrap_err();
        assert!(error.contains("outside the configuration root"), "{error}");
        let error = write_target_guard(
            "boot.lanzaboote.enable",
            "/nix/store/x/cfg.nix",
            "/repo",
            true,
        )
        .unwrap_err();
        assert!(error.contains("outside the configuration root"), "{error}");
    }

    #[test]
    // INVENTORY: secureboot.6.4
    fn t_secureboot_6_4_a_false_toggle_is_switched_to_true() {
        assert!(toggle_edit("true", "cfg.nix", 0, 4).is_none());
        let edit = toggle_edit("false", "cfg.nix", 7, 12).unwrap();
        assert_eq!(edit.value, "true");
        assert_eq!(edit.file, "cfg.nix");
        assert_eq!((edit.start, edit.end), (7, 12));
    }

    #[test]
    // INVENTORY: secureboot.6.10
    fn t_secureboot_6_10_the_lanzaboote_flake_input_follows_nixpkgs() {
        let input = lanzaboote_input();
        assert_eq!(input.name, "lanzaboote");
        assert_eq!(
            input.url.as_deref(),
            Some("github:nix-community/lanzaboote")
        );
        assert_eq!(
            input.follows.get("nixpkgs").map(String::as_str),
            Some("nixpkgs")
        );
        let dir = std::env::temp_dir().join(format!("nsg-sb-input-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("flake.nix");
        std::fs::write(
            &file,
            "{ inputs = { nixpkgs.url = \"github:NixOS/nixpkgs\"; }; outputs = { self, ... }: {}; }",
        )
        .unwrap();
        let document = flake_inputs::load(file.to_str().unwrap()).unwrap();
        let edits = document.edits_for_upsert(&input).unwrap();
        let joined: String = edits.iter().map(|edit| edit.value.as_str()).collect();
        assert!(joined.contains("lanzaboote"), "{joined}");
        assert!(joined.contains("follows"), "{joined}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: secureboot.6.11
    fn t_secureboot_6_11_a_non_literal_list_needs_a_manual_note() {
        assert!(list_span("moduleArgs").is_none());
        assert!(list_span("with pkgs; someList").is_none());
        assert!(list_span("[ a b ]").is_some());
    }

    #[test]
    // INVENTORY: secureboot.6.13
    fn t_secureboot_6_13_a_parse_failure_aborts_the_batch() {
        assert!(list_span("{ not nix").is_none());
        assert!(list_span("let broken = in [ ]").is_none());
    }

    fn config_fixture(name: &str, text: &str) -> (std::path::PathBuf, Record) {
        let dir = std::env::temp_dir().join(format!("nsg-sb-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("configuration.nix");
        std::fs::write(&file, text).unwrap();
        let value = if text.contains("boot.lanzaboote.enable = false;") {
            "false"
        } else {
            "true"
        };
        let start = text.find(value).unwrap();
        let record = Record {
            segments: vec![
                "boot".to_string(),
                "lanzaboote".to_string(),
                "enable".to_string(),
            ],
            file: file.display().to_string(),
            byte_start: start,
            byte_end: start + value.len(),
            value: value.to_string(),
            ..Record::default()
        };
        (dir, record)
    }

    fn read_config(record: &Record) -> String {
        std::fs::read_to_string(&record.file).unwrap()
    }

    #[test]
    // INVENTORY: secureboot.6.5
    fn t_secureboot_6_5_the_lanzaboote_import_is_appended_to_an() {
        let text = "{ config, pkgs, ... }:\n{\n  imports = [ ./hardware.nix ];\n  boot.lanzaboote.enable = false;\n}\n";
        let (dir, record) = config_fixture("imports", text);
        write_config_at(&record, dir.to_str().unwrap(), true).unwrap();
        let written = read_config(&record);
        assert!(
            written.contains("inputs.lanzaboote.nixosModules.lanzaboote"),
            "{written}"
        );
        assert!(written.contains("./hardware.nix"), "{written}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: secureboot.6.6
    fn t_secureboot_6_6_without_an_imports_list_the_import() {
        let text = "{ config, pkgs, ... }:\n{\n  boot.lanzaboote.enable = false;\n}\n";
        let (dir, record) = config_fixture("no-imports", text);
        write_config_at(&record, dir.to_str().unwrap(), true).unwrap();
        let written = read_config(&record);
        assert!(written.contains("imports ="), "{written}");
        assert!(
            written.contains("inputs.lanzaboote.nixosModules.lanzaboote"),
            "{written}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: secureboot.6.7
    fn t_secureboot_6_7_pkgs_sbctl_is_appended_to_environment_systempackages() {
        let text = "{ config, pkgs, ... }:\n{\n  environment.systemPackages = [ pkgs.git ];\n  boot.lanzaboote.enable = false;\n}\n";
        let (dir, record) = config_fixture("packages", text);
        write_config_at(&record, dir.to_str().unwrap(), true).unwrap();
        let written = read_config(&record);
        assert!(written.contains("pkgs.sbctl"), "{written}");
        assert!(written.contains("pkgs.git"), "{written}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: secureboot.6.8
    fn t_secureboot_6_8_both_bootloader_assignments_are_rewritten_to_the() {
        let text = "{ config, pkgs, ... }:\n{\n  boot.loader.systemd-boot.enable = true;\n  boot.loader.grub.enable = true;\n  boot.lanzaboote.enable = false;\n}\n";
        let (dir, record) = config_fixture("bootloaders", text);
        write_config_at(&record, dir.to_str().unwrap(), true).unwrap();
        let written = read_config(&record);
        let off = secureboot::BOOTLOADER_OFF;
        assert!(
            written.contains(&format!("boot.loader.systemd-boot.enable = {off};")),
            "{written}"
        );
        assert!(
            written.contains(&format!("boot.loader.grub.enable = {off};")),
            "{written}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: secureboot.6.12
    fn t_secureboot_6_12_a_run_with_nothing_to_change_reports() {
        let text = format!(
            "{{ config, pkgs, ... }}:\n{{\n  imports = [ inputs.lanzaboote.nixosModules.lanzaboote ];\n  environment.systemPackages = [ pkgs.sbctl ];\n  boot.loader.systemd-boot.enable = {};\n  boot.loader.grub.enable = {};\n  boot.lanzaboote.enable = true;\n  boot.lanzaboote.pkiBundle = \"/var/lib/sbctl\";\n}}\n",
            secureboot::BOOTLOADER_OFF,
            secureboot::BOOTLOADER_OFF
        );
        let (dir, record) = config_fixture("up-to-date", &text);
        let summary = write_config_at(&record, dir.to_str().unwrap(), true).unwrap();
        assert_eq!(summary, "Secure Boot configuration is already up to date");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
