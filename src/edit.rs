use std::collections::BTreeMap;
use std::path::Path;

use crate::scan;

/// A single in-place replacement: `file[start..end]` becomes `value`. Spans
/// index the original file text, as produced by the scanner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEdit {
    pub file: String,
    pub start: usize,
    pub end: usize,
    pub value: String,
}

/// Apply every edit in one batch. Edits are grouped by file, applied from the
/// end backwards so earlier offsets stay valid, parse-checked with `rnix`,
/// formatted with `nixfmt`, and written atomically. If any file fails to parse
/// nothing is written and an error is returned, so the batch is all-or-nothing.
fn parse_error_offset(error: &rnix::parser::ParseError) -> Option<usize> {
    use rnix::parser::ParseError as Error;
    let range = match error {
        Error::Unexpected(range)
        | Error::UnexpectedExtra(range)
        | Error::UnexpectedDoubleBind(range) => *range,
        Error::UnexpectedWanted(_, range, _) => *range,
        Error::DuplicatedArgs(range, _) => *range,
        _ => return None,
    };
    Some(usize::from(range.start()))
}

fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let prefix = &text[..offset.min(text.len())];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    (line, column)
}

pub fn apply(edits: &[PendingEdit], root: &str) -> Result<usize, String> {
    let mut by_file: BTreeMap<&str, Vec<&PendingEdit>> = BTreeMap::new();
    for edit in edits {
        if !editable(&edit.file, root) {
            continue;
        }
        by_file.entry(edit.file.as_str()).or_default().push(edit);
    }

    let mut staged: Vec<(&str, String)> = Vec::new();
    for (file, file_edits) in &by_file {
        let mut text =
            std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?;
        let mut unique: Vec<&PendingEdit> = Vec::new();
        for edit in file_edits {
            if edit.start > edit.end || edit.end > text.len() {
                return Err(format!(
                    "span {}..{} out of range for {file}",
                    edit.start, edit.end
                ));
            }
            if let Some(existing) = unique
                .iter()
                .find(|candidate| candidate.start == edit.start && candidate.end == edit.end)
            {
                if existing.value != edit.value {
                    return Err(format!(
                        "{file}:{}..{} has conflicting values: {} and {}; nothing written",
                        edit.start, edit.end, existing.value, edit.value
                    ));
                }
                continue;
            }
            if let Some(existing) = unique
                .iter()
                .find(|candidate| candidate.start < edit.end && edit.start < candidate.end)
            {
                return Err(format!(
                    "{file}: edits {}..{} and {}..{} overlap; nothing written",
                    existing.start, existing.end, edit.start, edit.end
                ));
            }
            unique.push(edit);
        }

        let mut ordered = unique;
        ordered.sort_by_key(|a| std::cmp::Reverse(a.start));
        for edit in ordered {
            text.replace_range(edit.start..edit.end, &edit.value);
        }
        let parsed = rnix::Root::parse(&text);
        if let Some(error) = parsed.errors().first() {
            if let Some(offset) = parse_error_offset(error) {
                let (line, column) = line_column(&text, offset);
                return Err(format!(
                    "edit would make {file}:{line}:{column} unparseable: {error}; nothing written"
                ));
            }
            return Err(format!(
                "edit would make {file} unparseable: {error}; nothing written"
            ));
        }
        staged.push((file, text));
    }

    for (file, text) in &staged {
        let formatted = nixfmt(text).unwrap_or_else(|| text.clone());
        write_atomic(file, &formatted)?;
    }
    Ok(staged.len())
}

/// Insert `block` (a comment plus an assignment) directly after the opening
/// brace of the module body selected by `origin`, then reformat. `origin` is
/// empty for a plain file and `modules.<kind>.<name>` for a dendritic module.
pub fn insert_assignment(file: &str, origin: &str, block: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?;
    let offset = scan::body_insert_offset(&text, origin)
        .ok_or_else(|| format!("cannot locate a module body in {file}"))?;
    let insertion = format!("\n{block}\n");
    let mut patched = String::with_capacity(text.len() + insertion.len());
    patched.push_str(&text[..offset]);
    patched.push_str(&insertion);
    patched.push_str(&text[offset..]);
    if rnix::Root::parse(&patched).ok().is_err() {
        return Err(format!("new assignment would make {file} unparseable"));
    }
    let formatted = nixfmt(&patched).unwrap_or(patched);
    write_atomic(file, &formatted)
}

/// Insert `block` directly at `offset`, then reformat. Used to add a snippet
/// instance at an `@insert` marker, whose line start is the offset, so the
/// marker shifts down and the snippet lands above it.
pub fn insert_at(file: &str, offset: usize, block: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?;
    if offset > text.len() || !text.is_char_boundary(offset) {
        return Err(format!("insert offset {offset} out of range for {file}"));
    }
    let insertion = format!("{block}\n");
    let mut patched = String::with_capacity(text.len() + insertion.len());
    patched.push_str(&text[..offset]);
    patched.push_str(&insertion);
    patched.push_str(&text[offset..]);
    if rnix::Root::parse(&patched).ok().is_err() {
        return Err(format!("new snippet would make {file} unparseable"));
    }
    let formatted = nixfmt(&patched).unwrap_or(patched);
    write_atomic(file, &formatted)
}

fn nixfmt(input: &str) -> Option<String> {
    let mut child = std::process::Command::new("nixfmt")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    use std::io::Write;
    if let Some(stdin) = child.stdin.as_mut() {
        let _ = stdin.write_all(input.as_bytes());
    }
    // Drop stdin to ensure EOF
    drop(child.stdin.take());
    let mut stdout = child.stdout.take()?;
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        use std::io::Read;
        let _ = stdout.read_to_end(&mut out);
        let _ = out_tx.send(out);
    });
    // Wait for process with timeout
    let (status_tx, status_rx) =
        std::sync::mpsc::channel::<std::io::Result<std::process::ExitStatus>>();
    let child_pid = child.id();
    std::thread::spawn(move || {
        let status = child.wait();
        let _ = status_tx.send(status);
    });
    match status_rx.recv_timeout(std::time::Duration::from_secs(30)) {
        Ok(Ok(status)) => {
            if status.success() {
                match out_rx.recv_timeout(std::time::Duration::from_secs(5)) {
                    Ok(out) => String::from_utf8(out).ok(),
                    Err(_) => None,
                }
            } else {
                None
            }
        }
        Ok(Err(_)) => None,
        Err(_) => {
            // Timeout waiting for process - kill it
            let _ = std::process::Command::new("kill")
                .arg("-9")
                .arg(child_pid.to_string())
                .status();
            None
        }
    }
}

fn write_atomic(file: &str, contents: &str) -> Result<(), String> {
    let path = Path::new(file);
    let tmp = path.with_extension("nix-settings-gui.tmp");
    std::fs::write(&tmp, contents).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace {file}: {e}"))?;
    Ok(())
}

/// Whether `file` lives inside the config root and is safe to edit. Files under
/// the Nix store are read-only and never written.
pub fn editable(file: &str, root: &str) -> bool {
    !file.starts_with("/nix/store") && Path::new(file).starts_with(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // INVENTORY: edit.5.1
    // INVENTORY: edit.5.2
    fn rejects_files_outside_root() {
        assert!(editable("/home/u/repos/x/a.nix", "/home/u/repos/x"));
        assert!(!editable("/nix/store/abc/a.nix", "/home/u/repos/x"));
        assert!(!editable("/etc/nixos/a.nix", "/home/u/repos/x"));
    }

    #[test]
    // INVENTORY: edit.1.3
    // INVENTORY: edit.6.1
    fn applies_and_inserts_edits() {
        let dir = std::env::temp_dir().join(format!("nsg-edit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root_dir = dir.display().to_string();
        let file = dir.join("cfg.nix");
        let original = "{ ... }: {\n  a = 1;\n}\n";
        std::fs::write(&file, original).unwrap();
        let path = file.display().to_string();

        let start = original.find('1').unwrap();
        let edits = vec![PendingEdit {
            file: path.clone(),
            start,
            end: start + 1,
            value: "2".to_string(),
        }];
        assert_eq!(apply(&edits, &root_dir).unwrap(), 1);
        let updated = std::fs::read_to_string(&file).unwrap();
        assert!(updated.contains("a = 2;"));

        insert_assignment(&path, "", "/* @option widget = \"switch\"; */\nb = true;").unwrap();
        let updated = std::fs::read_to_string(&file).unwrap();
        assert!(updated.contains("b = true;"));
        assert!(rnix::Root::parse(&updated).ok().is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    // INVENTORY: edit.7.1
    // INVENTORY: edit.7.2
    fn inserts_above_marker_and_shifts_it_down() {
        let dir = std::env::temp_dir().join(format!("nsg-insert-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("cfg.nix");
        let original = "{ ... }: {\n  a = 1;\n  /* @insert name = \"x\"; */\n}\n";
        std::fs::write(&file, original).unwrap();
        let path = file.display().to_string();
        let marker = original.find("/* @insert").unwrap();
        let line_start = original[..marker].rfind('\n').map(|i| i + 1).unwrap();

        insert_at(
            &path,
            line_start,
            "# @option widget = \"text\";\nb = \"v\";",
        )
        .unwrap();
        let updated = std::fs::read_to_string(&file).unwrap();
        assert!(rnix::Root::parse(&updated).ok().is_ok());
        let b = updated.find("b = \"v\";").unwrap();
        let marker = updated.find("@insert").unwrap();
        assert!(b < marker, "snippet should sit above the marker");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    // INVENTORY: edit.2.1
    // INVENTORY: edit.2.2
    // INVENTORY: edit.2.4
    fn refuses_unparseable_result() {
        let dir = std::env::temp_dir().join(format!("nsg-edit-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root_dir = dir.display().to_string();
        let file = dir.join("cfg.nix");
        let original = "{ ... }: {\n  a = 1;\n}\n";
        std::fs::write(&file, original).unwrap();
        let start = original.find('1').unwrap();
        let edits = vec![PendingEdit {
            file: file.display().to_string(),
            start,
            end: start + 1,
            value: "{".to_string(),
        }];
        let error = apply(&edits, &root_dir).unwrap_err();
        assert!(error.contains("unparseable"), "{error}");
        assert!(error.contains("cfg.nix:"), "{error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deduplicates_identical_spans_and_rejects_conflicts() {
        let dir = std::env::temp_dir().join(format!("nsg-edit-span-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root_dir = dir.display().to_string();
        let file = dir.join("cfg.nix");
        let original = "{ ... }: {\n  a = 1;\n}\n";
        std::fs::write(&file, original).unwrap();
        let path = file.display().to_string();
        let start = original.find('1').unwrap();

        let same = vec![
            PendingEdit {
                file: path.clone(),
                start,
                end: start + 1,
                value: "2".to_string(),
            },
            PendingEdit {
                file: path.clone(),
                start,
                end: start + 1,
                value: "2".to_string(),
            },
        ];
        assert_eq!(apply(&same, &root_dir).unwrap(), 1);
        assert!(std::fs::read_to_string(&file).unwrap().contains("a = 2;"));

        let conflict = vec![
            PendingEdit {
                file: path.clone(),
                start,
                end: start + 1,
                value: "3".to_string(),
            },
            PendingEdit {
                file: path.clone(),
                start,
                end: start + 1,
                value: "4".to_string(),
            },
        ];
        let error = apply(&conflict, &root_dir).unwrap_err();
        assert!(error.contains("conflicting values"), "{error}");
        assert!(std::fs::read_to_string(&file).unwrap().contains("a = 2;"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nsg-edit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    // INVENTORY: edit.1.1
    #[test]
    fn t_edit_1_1_edits_are_grouped_per_file() {
        let dir = temp_dir("grouped");
        let root = dir.display().to_string();
        let a = dir.join("a.nix");
        let b = dir.join("b.nix");
        std::fs::write(&a, "{ ... }: {\n  a = 1;\n}\n").unwrap();
        std::fs::write(&b, "{ ... }: {\n  b = 2;\n}\n").unwrap();
        let a_text = std::fs::read_to_string(&a).unwrap();
        let b_text = std::fs::read_to_string(&b).unwrap();
        let edits = vec![
            PendingEdit {
                file: a.display().to_string(),
                start: a_text.find('1').unwrap(),
                end: a_text.find('1').unwrap() + 1,
                value: "10".into(),
            },
            PendingEdit {
                file: b.display().to_string(),
                start: b_text.find('2').unwrap(),
                end: b_text.find('2').unwrap() + 1,
                value: "20".into(),
            },
        ];
        assert_eq!(apply(&edits, &root).unwrap(), 2);
        assert!(std::fs::read_to_string(&a).unwrap().contains("a = 10;"));
        assert!(std::fs::read_to_string(&b).unwrap().contains("b = 20;"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.1.2
    #[test]
    fn t_edit_1_2_within_a_file_the_edits_are_sorted() {
        let dir = temp_dir("descending");
        let root = dir.display().to_string();
        let file = dir.join("cfg.nix");
        let original = "{ ... }: {\n  a = 1;\n  b = 2;\n  c = 3;\n}\n";
        std::fs::write(&file, original).unwrap();
        let path = file.display().to_string();
        let edits = vec![
            PendingEdit {
                file: path.clone(),
                start: original.find('1').unwrap(),
                end: original.find('1').unwrap() + 1,
                value: "10".into(),
            },
            PendingEdit {
                file: path.clone(),
                start: original.find('2').unwrap(),
                end: original.find('2').unwrap() + 1,
                value: "20".into(),
            },
            PendingEdit {
                file: path.clone(),
                start: original.find('3').unwrap(),
                end: original.find('3').unwrap() + 1,
                value: "30".into(),
            },
        ];
        assert_eq!(apply(&edits, &root).unwrap(), 1);
        let updated = std::fs::read_to_string(&file).unwrap();
        assert!(updated.contains("a = 10;"), "{updated}");
        assert!(updated.contains("b = 20;"), "{updated}");
        assert!(updated.contains("c = 30;"), "{updated}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.1.4
    #[test]
    fn t_edit_1_4_an_edit_for_a_file_outside_the() {
        let dir = temp_dir("outside");
        let root = dir.join("root");
        std::fs::create_dir_all(&root).unwrap();
        let outside = dir.join("outside.nix");
        let original = "{ ... }: {\n  a = 1;\n}\n";
        std::fs::write(&outside, original).unwrap();
        let edits = vec![PendingEdit {
            file: outside.display().to_string(),
            start: original.find('1').unwrap(),
            end: original.find('1').unwrap() + 1,
            value: "2".into(),
        }];
        assert_eq!(apply(&edits, &root.display().to_string()).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.1.5
    #[test]
    fn t_edit_1_5_a_span_outside_the_file_rejects_the() {
        let dir = temp_dir("out-of-range");
        let root = dir.display().to_string();
        let file = dir.join("cfg.nix");
        std::fs::write(&file, "{ ... }: {\n  a = 1;\n}\n").unwrap();
        let edits = vec![PendingEdit {
            file: file.display().to_string(),
            start: 0,
            end: 10_000,
            value: "x".into(),
        }];
        let error = apply(&edits, &root).unwrap_err();
        assert!(error.contains("out of range"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.2.3
    #[test]
    fn t_edit_2_3_the_returned_count_is_the_number_of_files_written() {
        let dir = temp_dir("count");
        let root = dir.display().to_string();
        let a = dir.join("a.nix");
        let b = dir.join("b.nix");
        std::fs::write(&a, "{ ... }: {\n  a = 1;\n}\n").unwrap();
        std::fs::write(&b, "{ ... }: {\n  b = 2;\n}\n").unwrap();
        let a_text = std::fs::read_to_string(&a).unwrap();
        let b_text = std::fs::read_to_string(&b).unwrap();
        let edits = vec![
            PendingEdit {
                file: a.display().to_string(),
                start: a_text.find('1').unwrap(),
                end: a_text.find('1').unwrap() + 1,
                value: "10".into(),
            },
            PendingEdit {
                file: b.display().to_string(),
                start: b_text.find('2').unwrap(),
                end: b_text.find('2').unwrap() + 1,
                value: "20".into(),
            },
        ];
        assert_eq!(apply(&edits, &root).unwrap(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.4.2
    #[test]
    fn t_edit_4_2_the_temporary_file_is_renamed_over_the() {
        let dir = temp_dir("rename");
        let file = dir.join("module.nix");
        std::fs::write(&file, "{ ... }: {\n  a = 1;\n}\n").unwrap();
        write_atomic(&file.display().to_string(), "{ ... }: {\n  a = 2;\n}\n").unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("a = 2;"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.4.3
    #[test]
    fn t_edit_4_3_a_write_failure_is_reported_as_cannot() {
        let dir = temp_dir("write-failure");
        let file = dir.join("missing").join("module.nix");
        let error = write_atomic(&file.display().to_string(), "{ }\n").unwrap_err();
        assert!(error.starts_with("cannot write"), "{error}");
        assert!(error.contains("nix-settings-gui.tmp"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.4.4
    #[test]
    fn t_edit_4_4_a_rename_failure_is_reported_as_cannot() {
        let dir = temp_dir("rename-failure");
        let file = dir.join("module.nix");
        std::fs::create_dir_all(&file).unwrap();
        let error = write_atomic(&file.display().to_string(), "{ }\n").unwrap_err();
        assert!(error.starts_with("cannot replace"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.4.5
    #[test]
    fn t_edit_4_5_a_successful_write_leaves_no_temporary_file() {
        let dir = temp_dir("no-tmp");
        let file = dir.join("module.nix");
        std::fs::write(&file, "{ }\n").unwrap();
        write_atomic(&file.display().to_string(), "{ ... }: { }\n").unwrap();
        let tmp = file.with_extension("nix-settings-gui.tmp");
        assert!(!tmp.exists(), "temporary file left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.5.3
    #[test]
    fn t_edit_5_3_the_root_path_itself_is_editable() {
        assert!(editable("/home/u/repos/x", "/home/u/repos/x"));
    }

    // INVENTORY: edit.5.4
    #[test]
    fn t_edit_5_4_a_sibling_path_sharing_the_root_as() {
        assert!(!editable("/home/u/repos/xy/a.nix", "/home/u/repos/x"));
    }

    // INVENTORY: edit.6.2
    #[test]
    fn t_edit_6_2_a_dendritic_origin_inserts_into_that_flake() {
        let dir = temp_dir("dendritic");
        let file = dir.join("module.nix");
        let original =
            "{ self, ... }: {\n  flake.modules.nixos.audio = { config, ... }: {\n  };\n}\n";
        std::fs::write(&file, original).unwrap();
        insert_assignment(
            &file.display().to_string(),
            "modules.nixos.audio",
            "/* @option widget = \"switch\"; */\nservices.pipewire.enable = true;",
        )
        .unwrap();
        let updated = std::fs::read_to_string(&file).unwrap();
        assert!(
            updated.contains("services.pipewire.enable = true;"),
            "{updated}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.6.3
    #[test]
    fn t_edit_6_3_a_body_that_cannot_be_found_errors() {
        let dir = temp_dir("no-body");
        let file = dir.join("module.nix");
        std::fs::write(&file, "{ self, ... }: { }\n").unwrap();
        let error = insert_assignment(
            &file.display().to_string(),
            "modules.nixos.missing",
            "a = 1;",
        )
        .unwrap_err();
        assert!(error.contains("cannot locate a module body"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.6.4
    #[test]
    fn t_edit_6_4_an_insert_that_would_not_parse_is() {
        let dir = temp_dir("bad-insert");
        let file = dir.join("module.nix");
        let original = "{ ... }: {\n}\n";
        std::fs::write(&file, original).unwrap();
        let error = insert_assignment(&file.display().to_string(), "", "b = ;").unwrap_err();
        assert!(error.contains("unparseable"), "{error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.6.6
    #[test]
    fn t_edit_6_6_the_insert_is_written_atomically() {
        let dir = temp_dir("insert-tmp");
        let file = dir.join("module.nix");
        std::fs::write(&file, "{ ... }: {\n}\n").unwrap();
        insert_assignment(&file.display().to_string(), "", "a = 1;").unwrap();
        let tmp = file.with_extension("nix-settings-gui.tmp");
        assert!(!tmp.exists(), "temporary file left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.7.3
    #[test]
    fn t_edit_7_3_an_offset_past_the_end_of_the() {
        let dir = temp_dir("past-eof");
        let file = dir.join("module.nix");
        std::fs::write(&file, "{ ... }: {\n}\n").unwrap();
        let error = insert_at(&file.display().to_string(), 10_000, "a = 1;").unwrap_err();
        assert!(error.contains("out of range"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.7.4
    #[test]
    fn t_edit_7_4_an_offset_that_is_not_a_character() {
        let dir = temp_dir("char-boundary");
        let file = dir.join("module.nix");
        let original = "{ ... }: {\n# é\n}\n";
        std::fs::write(&file, original).unwrap();
        let offset = original.find('é').unwrap() + 1;
        let error = insert_at(&file.display().to_string(), offset, "a = 1;").unwrap_err();
        assert!(error.contains("out of range"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.7.5
    #[test]
    fn t_edit_7_5_an_insert_that_would_not_parse_is() {
        let dir = temp_dir("bad-snippet");
        let file = dir.join("module.nix");
        let original = "{ ... }: {\n}\n";
        std::fs::write(&file, original).unwrap();
        let offset = original.find('}').unwrap();
        let error = insert_at(&file.display().to_string(), offset, "}").unwrap_err();
        assert!(error.contains("unparseable"), "{error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn with_stub_nixfmt<T>(script: &str, action: impl FnOnce() -> T) -> T {
        use std::os::unix::fs::PermissionsExt;
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let dir = temp_dir("nixfmt-stub");
        let stub = dir.join("nixfmt");
        std::fs::write(&stub, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let previous = std::env::var_os("PATH");
        std::env::set_var(
            "PATH",
            format!(
                "{}:{}",
                dir.display(),
                previous.as_deref().unwrap_or_default().to_string_lossy()
            ),
        );
        let result = action();
        match previous {
            Some(previous) => std::env::set_var("PATH", previous),
            None => std::env::remove_var("PATH"),
        }
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    // INVENTORY: edit.3.1
    #[test]
    fn t_edit_3_1_nixfmt_is_spawned_with_the_text_on() {
        let formatted = with_stub_nixfmt("cat", || nixfmt("{ a = 1; }"));
        assert_eq!(formatted.as_deref(), Some("{ a = 1; }"));
    }

    // INVENTORY: edit.3.2
    #[test]
    fn t_edit_3_2_a_missing_nixfmt_leaves_the_text_unformatted() {
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let dir = temp_dir("missing-nixfmt");
        let previous = std::env::var_os("PATH");
        std::env::set_var("PATH", &dir);
        let formatted = nixfmt("{ a = 1; }");
        match previous {
            Some(previous) => std::env::set_var("PATH", previous),
            None => std::env::remove_var("PATH"),
        }
        assert!(formatted.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.3.3
    #[test]
    fn t_edit_3_3_a_non_zero_nixfmt_exit_leaves_the() {
        let formatted = with_stub_nixfmt("cat >/dev/null\nexit 1", || nixfmt("{ a = 1; }"));
        assert!(formatted.is_none());
    }

    // INVENTORY: edit.3.4
    #[test]
    fn t_edit_3_4_a_run_over_30_seconds_is_killed() {
        let formatted = with_stub_nixfmt("sleep 40", || nixfmt("{ a = 1; }"));
        assert!(formatted.is_none());
    }

    // INVENTORY: edit.3.5
    #[test]
    fn t_edit_3_5_an_output_read_that_takes_over_5() {
        let formatted = with_stub_nixfmt("sleep 7 &\nexit 0", || nixfmt("{ a = 1; }"));
        assert!(formatted.is_none());
    }

    // INVENTORY: edit.4.1
    #[test]
    fn t_edit_4_1_the_new_text_is_written_to_file() {
        let dir = temp_dir("tmp-first");
        let file = dir.join("module.nix");
        std::fs::create_dir_all(&file).unwrap();
        let error =
            write_atomic(&file.display().to_string(), "{ ... }: {\n  a = 2;\n}\n").unwrap_err();
        assert!(error.starts_with("cannot replace"), "{error}");
        let tmp = file.with_extension("nix-settings-gui.tmp");
        assert!(tmp.is_file(), "temporary file was not written first");
        assert!(std::fs::read_to_string(&tmp).unwrap().contains("a = 2;"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.6.5
    #[test]
    fn t_edit_6_5_the_inserted_file_is_formatted_with_nixfmt() {
        let dir = temp_dir("insert-formatted");
        let file = dir.join("module.nix");
        std::fs::write(&file, "{ ... }: {\n}\n").unwrap();
        with_stub_nixfmt("printf '# formatted\\n'; cat", || {
            insert_assignment(&file.display().to_string(), "", "a = 1;")
        })
        .unwrap();
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("# formatted"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: edit.7.6
    #[test]
    fn t_edit_7_6_the_inserted_file_is_formatted_with_nixfmt() {
        let dir = temp_dir("snippet-formatted");
        let file = dir.join("module.nix");
        let original = "{ ... }: {\n  /* @insert name = \"x\"; */\n}\n";
        std::fs::write(&file, original).unwrap();
        let offset = original.find("  /* @insert").unwrap();
        with_stub_nixfmt("printf '# formatted\\n'; cat", || {
            insert_at(&file.display().to_string(), offset, "a = 1;")
        })
        .unwrap();
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("# formatted"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
