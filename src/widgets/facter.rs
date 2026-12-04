use super::basic::build_dropdown;
use super::context::BuildContext;
use super::dispatch::resolve_choices;
use super::editor::Editor;
use super::facter_detect::{self, HardwareDetection};
use super::nix::{normalize_path, parse_string_literal, unwrap_modifiers};
use crate::model::Record;
use gtk::prelude::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) fn report_path(base: &str) -> PathBuf {
    let root = normalize_path(Path::new(base));
    let preferred = root.join("modules").join("facter.json");
    if preferred.is_file() {
        return preferred;
    }
    let mut found = Vec::new();
    find_reports(&root, &mut found);
    found.sort();
    found.into_iter().next().unwrap_or(preferred)
}

fn find_reports(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.')
            || matches!(name.as_ref(), "result" | "target")
            || name.starts_with("result-")
        {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            find_reports(&path, found);
        } else if name == "facter.json" {
            found.push(path);
        }
    }
}

fn missing_report_message(path: &Path) -> String {
    format!(
        "No hardware report at {}. Choose a profile manually.",
        path.display()
    )
}

pub(crate) fn build_facter(record: &Record, type_str: Option<&str>, ctx: &BuildContext) -> Editor {
    let (catalog, catalog_error) = match &record.spec.profile_catalog {
        Some(path) => {
            let resolved = resolve_from_base(&ctx.base, path);
            match facter_detect::ProfileCatalog::load(&resolved) {
                Ok(catalog) => (catalog, None),
                Err(error) => (facter_detect::ProfileCatalog::builtin(), Some(error)),
            }
        }
        None => (facter_detect::ProfileCatalog::builtin(), None),
    };
    let mut choices = resolve_choices(&record.spec, type_str);
    if choices.is_empty() {
        choices.push("auto".to_string());
        choices.extend(facter_detect::profile_choices(&catalog));
    }
    let value_text = unwrap_modifiers(&record.value);
    let editor = build_dropdown(&choices, &value_text);
    let Editor::Dropdown { combo, choices } = editor else {
        return editor;
    };

    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.set_hexpand(true);
    let path = match &record.spec.report_path {
        Some(path) => resolve_from_base(&ctx.base, path),
        None => report_path(&ctx.base),
    };
    let report = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| facter_detect::detect_report(&text, &catalog));
    let present = report.is_some();
    let detection = report.unwrap_or_else(HardwareDetection::empty);

    if !present {
        let empty = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .label(missing_report_message(&path))
            .css_classes(["dim-label", "caption"])
            .build();
        root.append(&empty);
    }
    if let Some(error) = catalog_error {
        let label = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .label(format!("Using the builtin profile catalog. {error}"))
            .css_classes(["dim-label", "caption"])
            .build();
        root.append(&label);
    }

    let grid = gtk::Grid::new();
    grid.set_column_spacing(12);
    grid.set_row_spacing(6);
    let profile_caption = gtk::Label::builder()
        .xalign(1.0)
        .label("Hardware profile")
        .css_classes(["dim-label", "caption"])
        .build();
    grid.attach(&profile_caption, 0, 0, 1, 1);
    grid.attach(&combo, 1, 0, 1, 1);
    let model_label = status_row(&grid, 1, "Detected model");
    let profile_label = status_row(&grid, 2, "Detected profile");
    let state_label = status_row(&grid, 3, "Coverage state");
    let gpu_label = status_row(&grid, 4, "Effective GPU");
    let source_label = status_row(&grid, 5, "GPU source");
    let managed_label = status_row(&grid, 6, "Profile manages GPU");
    root.append(&grid);

    let update: Rc<dyn Fn(&gtk::DropDown)> = {
        let choices = choices.clone();
        let detection = detection.clone();
        Rc::new(move |combo| {
            model_label.set_text(&detection.model);
            profile_label.set_text(&detection.profile);
            state_label.set_text(&detection.state);
            let selected = choices
                .get(combo.selected() as usize)
                .map(|choice| parse_string_literal(choice))
                .unwrap_or_else(|| "auto".to_string());
            let (_, gpu) = facter_detect::effective(&selected, &detection, &catalog);
            gpu_label.set_text(&gpu.layout);
            source_label.set_text(&gpu.source);
            managed_label.set_text(if gpu.managed { "Yes" } else { "No" });
        })
    };
    update(&combo);
    {
        let update = update.clone();
        combo.connect_selected_notify(move |combo| update(combo));
    }

    Editor::Facter {
        root,
        combo,
        choices,
    }
}

fn resolve_from_base(base: &str, path: &str) -> PathBuf {
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        normalize_path(Path::new(base)).join(candidate)
    }
}

fn status_row(grid: &gtk::Grid, row: i32, caption: &str) -> gtk::Label {
    let caption = gtk::Label::builder()
        .xalign(1.0)
        .label(caption)
        .css_classes(["dim-label", "caption"])
        .build();
    let value = gtk::Label::builder()
        .xalign(0.0)
        .selectable(true)
        .wrap(true)
        .build();
    grid.attach(&caption, 0, row, 1, 1);
    grid.attach(&value, 1, row, 1, 1);
    value
}

#[cfg(test)]
mod tests {
    use super::{facter_detect, missing_report_message, report_path, resolve_from_base};
    use std::path::{Path, PathBuf};

    #[test]
    // INVENTORY: facter.1.1
    fn resolves_the_report_from_the_flake_root() {
        assert_eq!(
            report_path("/repo"),
            PathBuf::from("/repo/modules/facter.json")
        );
    }

    #[test]
    // INVENTORY: facter.1.2
    fn finds_an_existing_report_in_a_nested_module_tree() {
        let root =
            std::env::temp_dir().join(format!("nix-settings-gui-facter-{}", std::process::id()));
        let nested = root.join("modules/07-system");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("facter.json"), "{}").unwrap();
        assert_eq!(
            report_path(root.to_str().unwrap()),
            nested.join("facter.json")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    // INVENTORY: facter.1.3
    fn the_report_walk_skips_hidden_result_and_target_paths() {
        let root = std::env::temp_dir().join(format!(
            "nix-settings-gui-facter-skip-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join(".hidden/facter.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join("result")).unwrap();
        std::fs::write(root.join("result/facter.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join("result-old")).unwrap();
        std::fs::write(root.join("result-old/facter.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("target/facter.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join("modules")).unwrap();
        std::fs::write(root.join("modules/facter.json"), "{}").unwrap();
        assert_eq!(
            report_path(root.to_str().unwrap()),
            root.join("modules/facter.json")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    // INVENTORY: facter.1.4
    fn report_path_override_resolves_relative_to_the_base() {
        assert_eq!(
            resolve_from_base("/repo", "modules/report.json"),
            PathBuf::from("/repo/modules/report.json")
        );
        assert_eq!(
            resolve_from_base("/repo", "/tmp/report.json"),
            PathBuf::from("/tmp/report.json")
        );
    }

    #[test]
    // INVENTORY: facter.1.8
    fn a_malformed_report_yields_no_detection() {
        let catalog = facter_detect::ProfileCatalog::builtin();
        assert!(facter_detect::detect_report("{ not json", &catalog).is_none());
        let empty = facter_detect::HardwareDetection::empty();
        assert_eq!(empty.model, "unknown");
        assert_eq!(empty.profile, "unmatched");
        assert_eq!(empty.state, "unmatched");
        assert_eq!(empty.gpu.layout, "unknown");
    }

    #[test]
    // INVENTORY: facter.1.5
    fn t_facter_1_5_a_missing_report_names_the_path_and_keeps_the_dropdown() {
        let message = missing_report_message(Path::new("/repo/modules/facter.json"));
        assert_eq!(
            message,
            "No hardware report at /repo/modules/facter.json. Choose a profile manually."
        );
        let catalog = facter_detect::ProfileCatalog::builtin();
        assert!(facter_detect::detect_report("{ not json", &catalog).is_none());
    }
}
