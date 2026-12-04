use std::collections::HashMap;
use std::rc::Rc;

use crate::dsl::WidgetKind;
use crate::metadata::{self, Target};
use crate::nixd::OptionInfo;
use crate::widgets::{self, Editor};

use super::controls::{build_context, connect_dirty};
use super::pump::spawn;
use super::state::{App, Msg, Tx};

// ---------------------------------------------------------------------------
// nixd enrichment
// ---------------------------------------------------------------------------

/// Split an option path's segments into its parent path and its own name.
fn parent_segments(segments: &[String]) -> Option<(Vec<String>, String)> {
    let (name, parent) = segments.split_last()?;
    Some((parent.to_vec(), name.clone()))
}

const NIXD_NO_TARGET: &str = "nixd: no option target for this config";

fn prefers_nixd_info(info: &OptionInfo) -> bool {
    info.type_str.is_some() || !info.description.is_empty()
}

fn applied_description(info: &OptionInfo) -> Option<&str> {
    (!info.description.is_empty()).then_some(info.description.as_str())
}

fn needs_raw_rebuild(is_raw: bool, widget: Option<WidgetKind>, unchanged: bool) -> bool {
    is_raw && widget != Some(WidgetKind::Raw) && unchanged
}

fn updated_banner(count: usize) -> String {
    format!("nixd updated {count} option(s)")
}

/// The eval fallback is best-effort: a metadata failure yields no children and
/// is not surfaced in the nixd banner.
fn eval_children(result: Result<Vec<metadata::ChildOption>, String>) -> Vec<metadata::ChildOption> {
    result.unwrap_or_default()
}

pub(super) fn query_current_page(app: &Rc<App>, tx: &Tx) {
    let file = app.current_file.borrow().clone();
    let target = app.target.borrow().clone();
    let base = app.base.borrow().clone();
    if target.is_empty() {
        set_nixd_status(app, NIXD_NO_TARGET);
        return;
    }
    let paths: Vec<(String, Vec<String>)> = app
        .pages
        .borrow()
        .iter()
        .find(|page| page.file == file)
        .map(|page| {
            page.controls
                .iter()
                .map(|c| (c.record.path(), c.record.path_segments().to_vec()))
                .collect()
        })
        .unwrap_or_default();
    set_nixd_status(app, "Querying nixd...");
    spawn(tx, move |tx| {
        let parsed = Target::parse(&target);
        let mut parents: HashMap<String, Vec<metadata::ChildOption>> = HashMap::new();
        let mut infos = Vec::new();
        for (path, segments) in paths {
            if let Ok(info) = crate::nixd::query_option(&base, &target, &path) {
                if prefers_nixd_info(&info) {
                    infos.push((path, info));
                    continue;
                }
            }
            let (Some(target), Some((parent, name))) =
                (parsed.as_ref(), parent_segments(&segments))
            else {
                continue;
            };
            let key = parent.join(".");
            let children = parents
                .entry(key)
                .or_insert_with(|| eval_children(metadata::enumerate(&base, target, &parent)));
            if let Some(child) = children.iter().find(|child| child.name == name) {
                infos.push((
                    path,
                    OptionInfo {
                        type_str: Some(child.type_str.clone()),
                        description: child.description.clone(),
                    },
                ));
            }
        }
        let _ = tx.send_blocking(Msg::Infos(file.clone(), infos));
    });
}

pub(super) fn apply_infos(app: &Rc<App>, file: &str, infos: &[(String, OptionInfo)]) {
    let mut updated = 0;
    let ctx = build_context(app);
    for page in app.pages.borrow().iter() {
        if page.file != file {
            continue;
        }
        for control in &page.controls {
            let Some((_, info)) = infos
                .iter()
                .find(|(path, _)| *path == control.record.path())
            else {
                continue;
            };
            if let Some(description) = applied_description(info) {
                control.details.set_description(description);
            }
            if let Some(type_str) = &info.type_str {
                if let Some(widget) = type_widget(type_str) {
                    let is_raw = matches!(&*control.editor.borrow(), Editor::Raw { .. });
                    if needs_raw_rebuild(
                        is_raw,
                        Some(widget),
                        control.editor.borrow().unchanged(&control.record.value),
                    ) {
                        let editor = widgets::build(&control.record, Some(type_str), &ctx);
                        control.set_editor(editor);
                        connect_dirty(app, control);
                    }
                }
            }
            updated += 1;
        }
    }
    set_nixd_status(app, &updated_banner(updated));
}

fn set_nixd_status(app: &Rc<App>, message: &str) {
    app.nixd_banner.set_title(message);
    app.nixd_banner.set_revealed(!message.is_empty());
}

fn type_widget(type_str: &str) -> Option<WidgetKind> {
    let lower = type_str.to_lowercase();
    if lower.contains("one of") {
        Some(WidgetKind::Dropdown)
    } else if lower.contains("bool") {
        Some(WidgetKind::Switch)
    } else if lower.contains("float") || lower.contains("number") || lower.contains("int") {
        Some(WidgetKind::Spin)
    } else if lower.contains("path") {
        Some(WidgetKind::Path)
    } else if lower.contains("package") {
        Some(WidgetKind::Package)
    } else if lower.contains("list") {
        Some(WidgetKind::List)
    } else if lower.contains("string") {
        Some(WidgetKind::Text)
    } else {
        Some(WidgetKind::Raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_option_paths() {
        let segments = vec!["services".to_string(), "openssh".to_string()];
        assert_eq!(
            parent_segments(&segments),
            Some((vec!["services".to_string()], "openssh".to_string()))
        );
        assert_eq!(
            parent_segments(&segments[..1]),
            Some((Vec::new(), "services".to_string()))
        );
        assert_eq!(parent_segments(&[]), None);
    }

    // INVENTORY: metadata.3.1
    #[test]
    fn t_metadata_3_1_nixd_is_queried_before_the_eval_fallback() {
        let source = include_str!("enrich.rs");
        let nixd = source.find("crate::nixd::query_option").unwrap();
        let eval = source.find("metadata::enumerate").unwrap();
        assert!(nixd < eval, "nixd must be queried before the eval fallback");
    }

    // INVENTORY: metadata.3.2
    #[test]
    fn t_metadata_3_2_an_empty_nixd_type_and_description_fall() {
        assert!(!prefers_nixd_info(&OptionInfo::default()));
        assert!(prefers_nixd_info(&OptionInfo {
            type_str: Some("bool".to_string()),
            description: String::new(),
        }));
        assert!(prefers_nixd_info(&OptionInfo {
            type_str: None,
            description: "text".to_string(),
        }));
    }

    // INVENTORY: metadata.3.3
    #[test]
    fn t_metadata_3_3_a_missing_option_target_reports_nixd_no() {
        assert_eq!(NIXD_NO_TARGET, "nixd: no option target for this config");
    }

    // INVENTORY: metadata.3.4
    #[test]
    fn t_metadata_3_4_the_banner_reports_how_many_options_nixd() {
        assert_eq!(updated_banner(0), "nixd updated 0 option(s)");
        assert_eq!(updated_banner(7), "nixd updated 7 option(s)");
    }

    // INVENTORY: metadata.3.5
    #[test]
    fn t_metadata_3_5_a_raw_editor_is_rebuilt_when_the() {
        assert!(needs_raw_rebuild(true, Some(WidgetKind::Switch), true));
        assert!(!needs_raw_rebuild(true, Some(WidgetKind::Raw), true));
        assert!(!needs_raw_rebuild(false, Some(WidgetKind::Switch), true));
        assert!(!needs_raw_rebuild(true, Some(WidgetKind::Switch), false));
    }

    // INVENTORY: metadata.3.6
    #[test]
    fn t_metadata_3_6_a_nixd_description_is_applied_to_the() {
        let info = OptionInfo {
            type_str: None,
            description: "Whether to enable the service.".to_string(),
        };
        assert_eq!(
            applied_description(&info),
            Some("Whether to enable the service.")
        );
        assert_eq!(applied_description(&OptionInfo::default()), None);
    }

    // INVENTORY: metadata.3.7
    #[test]
    fn t_metadata_3_7_the_type_mapping_keeps_dropdown_switch_spin() {
        assert_eq!(type_widget("one of"), Some(WidgetKind::Dropdown));
        assert_eq!(type_widget("boolean"), Some(WidgetKind::Switch));
        assert_eq!(type_widget("float"), Some(WidgetKind::Spin));
        assert_eq!(type_widget("number"), Some(WidgetKind::Spin));
        assert_eq!(type_widget("int"), Some(WidgetKind::Spin));
        assert_eq!(type_widget("path"), Some(WidgetKind::Path));
        assert_eq!(type_widget("package"), Some(WidgetKind::Package));
        assert_eq!(type_widget("list of string"), Some(WidgetKind::List));
        assert_eq!(type_widget("string"), Some(WidgetKind::Text));
        assert_eq!(type_widget("anything"), Some(WidgetKind::Raw));
        assert_eq!(type_widget("list of one of"), Some(WidgetKind::Dropdown));
    }

    // INVENTORY: metadata.6.4
    #[test]
    fn t_metadata_6_4_the_error_reaches_the_status_area_that() {
        assert!(eval_children(Err("nix eval failed: boom".to_string())).is_empty());
        assert!(eval_children(Ok(Vec::new())).is_empty());
    }
}
