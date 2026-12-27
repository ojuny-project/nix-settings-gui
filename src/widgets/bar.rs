use super::context::{BuildContext, ChangeHook};
use super::editor::Editor;
use super::nix::attr_key;
use super::submodule::{append_settings_rows, build_extra_editor, scan_direct_children};
use super::tile_list::{BarSections, SharedBarSections, TileSection, WidgetTileList};
use super::tile_nix::{center_tiles_nix, tile_emit_from_tile, tiles_nix, TileEmit};
use crate::model::Record;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
fn is_overflow_field(name: &str) -> bool {
    matches!(
        name,
        "leftOverflowMode"
            | "leftOverflowPosition"
            | "centerOverflowMode"
            | "centerOverflowPosition"
            | "rightOverflowMode"
            | "rightOverflowPosition"
    )
}

fn settings_row_visible(hidden: bool, advanced: bool) -> bool {
    !hidden || advanced
}

struct BarChildren {
    left: Option<String>,
    right: Option<String>,
    center: Option<String>,
    extras: Vec<Record>,
}

fn split_bar_children(children: Vec<Record>) -> BarChildren {
    let mut left = None;
    let mut right = None;
    let mut center = None;
    let mut extras = Vec::new();
    for child in children {
        match child.segments.last().map(String::as_str) {
            Some("leftWidgets") => left = Some(child.value),
            Some("rightWidgets") => right = Some(child.value),
            Some("centerWidgets") => center = Some(child.value),
            _ => extras.push(child),
        }
    }
    BarChildren {
        left,
        right,
        center,
        extras,
    }
}

fn split_dock_children(children: Vec<Record>) -> (Option<String>, Vec<Record>) {
    let mut widgets = None;
    let mut extras = Vec::new();
    for child in children {
        if child.segments.last().map(String::as_str) == Some("widgets") {
            widgets = Some(child.value);
        } else {
            extras.push(child);
        }
    }
    (widgets, extras)
}

fn overflow_prefix(name: &str) -> Option<&'static str> {
    name.strip_prefix("leftOverflow")
        .map(|_| "left")
        .or_else(|| name.strip_prefix("centerOverflow").map(|_| "center"))
        .or_else(|| name.strip_prefix("rightOverflow").map(|_| "right"))
}

fn render_section_overflow(
    root: &gtk::Box,
    extras: &[(Record, Editor)],
    section: &str,
    ctx: &BuildContext,
) {
    let rows: Vec<(Record, Editor)> = extras
        .iter()
        .filter(|(record, _)| {
            record
                .segments
                .last()
                .map(String::as_str)
                .and_then(overflow_prefix)
                == Some(section)
        })
        .cloned()
        .collect();
    if rows.is_empty() {
        return;
    }
    let label = gtk::Label::builder()
        .xalign(0.0)
        .label("Overflow")
        .css_classes(["dim-label"])
        .build();
    root.append(&label);
    append_settings_rows(root, &rows, ctx);
}

pub(crate) fn build_bar(record: &Record, ctx: &BuildContext) -> Editor {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_hexpand(true);
    let hint = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .label("Drag to reorder. Move widgets between sections with drag or the row menu. Use the arrow to configure a widget.")
        .css_classes(["dim-label", "caption"])
        .build();
    root.append(&hint);
    let on_change: ChangeHook = Rc::new(RefCell::new(None));

    let scanned = scan_direct_children(record, true);
    let comment_for = |name: &str| {
        scanned
            .iter()
            .find(|child| child.segments.last().map(String::as_str) == Some(name))
            .and_then(|child| child.comment.clone())
    };
    let left_comment = comment_for("leftWidgets");
    let center_comment = comment_for("centerWidgets");
    let right_comment = comment_for("rightWidgets");
    let BarChildren {
        left: left_value,
        right: right_value,
        center: center_value,
        extras,
    } = split_bar_children(scanned);

    let left_present = left_value.is_some();
    let right_present = right_value.is_some();
    let center_present = center_value.is_some();
    let presets = ctx.presets.get(&record.file).cloned().unwrap_or_default();

    let shared: SharedBarSections = Rc::new(RefCell::new(None));
    let left = WidgetTileList::build(
        TileSection::BarLeft,
        left_value.as_deref().unwrap_or("{ }"),
        left_comment,
        &presets,
        ctx,
        &on_change,
        Some(shared.clone()),
    );
    let center = WidgetTileList::build(
        TileSection::BarCenter,
        center_value.as_deref().unwrap_or("[ ]"),
        center_comment,
        &presets,
        ctx,
        &on_change,
        Some(shared.clone()),
    );
    let right = WidgetTileList::build(
        TileSection::BarRight,
        right_value.as_deref().unwrap_or("{ }"),
        right_comment,
        &presets,
        ctx,
        &on_change,
        Some(shared.clone()),
    );
    *shared.borrow_mut() = Some(BarSections {
        left: Some(left.clone()),
        center: Some(center.clone()),
        right: Some(right.clone()),
    });
    let extras: Vec<(Record, Editor)> = extras
        .into_iter()
        .map(|record| {
            let editor = build_extra_editor(&record, ctx);
            (record, editor)
        })
        .collect();

    root.append(left.root());
    render_section_overflow(&root, &extras, "left", ctx);
    root.append(center.root());
    render_section_overflow(&root, &extras, "center", ctx);
    root.append(right.root());
    render_section_overflow(&root, &extras, "right", ctx);

    let rest: Vec<(Record, Editor)> = extras
        .iter()
        .filter(|(record, _)| {
            !record
                .segments
                .last()
                .map(String::as_str)
                .is_some_and(is_overflow_field)
        })
        .cloned()
        .collect();
    if rest
        .iter()
        .any(|(record, _)| settings_row_visible(record.spec.hidden, ctx.advanced))
    {
        let heading = gtk::Label::builder()
            .xalign(0.0)
            .label("Settings")
            .css_classes(["heading"])
            .build();
        root.append(&heading);
        append_settings_rows(&root, &rest, ctx);
    }

    Editor::Bar {
        root,
        left,
        right,
        center,
        left_present,
        right_present,
        center_present,
        extras,
        on_change,
    }
}

fn commented(comment: Option<&str>, assignment: String) -> String {
    match comment {
        Some(comment) if !comment.is_empty() => format!("{comment}\n{assignment}"),
        _ => assignment,
    }
}

/// Serialize one direct child of a bespoke attrset. Nested records belong to a
/// dedicated control (widgets, leftWidgets, ...); emitting one here under its
/// leaf name would shadow or duplicate sibling keys.
fn extra_part(record: &Record, editor: &Editor) -> Option<String> {
    if record.segments.len() != 1 {
        return None;
    }
    let name = record.segments.last()?;
    Some(commented(
        record.comment.as_deref(),
        format!("{} = {};", attr_key(name), editor.to_nix()),
    ))
}

pub(crate) fn bar_nix(
    left: &WidgetTileList,
    right: &WidgetTileList,
    center: &WidgetTileList,
    left_present: bool,
    right_present: bool,
    center_present: bool,
    extras: &[(Record, Editor)],
) -> String {
    let mut parts = Vec::new();
    if left_present || !left.tiles.borrow().is_empty() {
        let entries: Vec<TileEmit> = left
            .tiles
            .borrow()
            .iter()
            .map(tile_emit_from_tile)
            .collect();
        parts.push(commented(
            left.comment.as_deref(),
            format!("leftWidgets = {};", tiles_nix(&entries)),
        ));
    }
    if center_present || !center.tiles.borrow().is_empty() {
        let ids: Vec<String> = center
            .tiles
            .borrow()
            .iter()
            .map(|tile| tile.id.clone())
            .collect();
        parts.push(commented(
            center.comment.as_deref(),
            format!("centerWidgets = {};", center_tiles_nix(&ids)),
        ));
    }
    if right_present || !right.tiles.borrow().is_empty() {
        let entries: Vec<TileEmit> = right
            .tiles
            .borrow()
            .iter()
            .map(tile_emit_from_tile)
            .collect();
        parts.push(commented(
            right.comment.as_deref(),
            format!("rightWidgets = {};", tiles_nix(&entries)),
        ));
    }
    for (record, editor) in extras {
        if let Some(part) = extra_part(record, editor) {
            parts.push(part);
        }
    }
    format!("{{ {} }}", parts.join(" "))
}
pub(crate) fn build_dock(record: &Record, ctx: &BuildContext) -> Editor {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_hexpand(true);
    let hint = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .label("Drag to reorder. Use the arrow to configure a widget.")
        .css_classes(["dim-label", "caption"])
        .build();
    root.append(&hint);
    let on_change: ChangeHook = Rc::new(RefCell::new(None));

    let scanned = scan_direct_children(record, true);
    let widgets_comment = scanned
        .iter()
        .find(|child| child.segments.last().map(String::as_str) == Some("widgets"))
        .and_then(|child| child.comment.clone());
    let (widgets_value, extras) = split_dock_children(scanned);
    let widgets_present = widgets_value.is_some();
    let presets = {
        let mut presets = ctx.presets.get(&record.file).cloned().unwrap_or_default();
        for (file, file_presets) in ctx.presets.iter() {
            if file.as_str() == record.file.as_str() {
                continue;
            }
            presets.extend(
                file_presets
                    .iter()
                    .filter(|(spec, _)| {
                        spec.sections
                            .iter()
                            .any(|section| section.as_str() == "dock")
                    })
                    .cloned(),
            );
        }
        presets
    };

    let widgets = WidgetTileList::build(
        TileSection::Dock,
        widgets_value.as_deref().unwrap_or("{ }"),
        widgets_comment,
        &presets,
        ctx,
        &on_change,
        None,
    );
    root.append(widgets.root());

    let extras: Vec<(Record, Editor)> = extras
        .into_iter()
        .map(|record| {
            let editor = build_extra_editor(&record, ctx);
            (record, editor)
        })
        .collect();
    if extras
        .iter()
        .any(|(record, _)| settings_row_visible(record.spec.hidden, ctx.advanced))
    {
        let settings = gtk::Label::builder()
            .xalign(0.0)
            .label("Settings")
            .css_classes(["heading"])
            .build();
        root.append(&settings);
        append_settings_rows(&root, &extras, ctx);
    }

    Editor::Dock {
        root,
        widgets,
        widgets_present,
        extras,
        on_change,
    }
}

pub(crate) fn dock_nix(
    widgets: &WidgetTileList,
    widgets_present: bool,
    extras: &[(Record, Editor)],
) -> String {
    let mut parts = Vec::new();
    if widgets_present || !widgets.tiles.borrow().is_empty() {
        let entries: Vec<TileEmit> = widgets
            .tiles
            .borrow()
            .iter()
            .map(tile_emit_from_tile)
            .collect();
        parts.push(commented(
            widgets.comment.as_deref(),
            format!("widgets = {};", tiles_nix(&entries)),
        ));
    }
    for (record, editor) in extras {
        if let Some(part) = extra_part(record, editor) {
            parts.push(part);
        }
    }
    format!("{{ {} }}", parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(name: &str, value: &str) -> Record {
        Record {
            segments: vec![name.to_string()],
            value: value.to_string(),
            ..Record::default()
        }
    }

    #[test]
    // INVENTORY: ojuny.3.1
    fn the_bar_editor_shows_left_center_and_right_sections_with_headings() {
        let sections = split_bar_children(vec![
            child("leftWidgets", "{ layout = { enabled = true; }; }"),
            child("centerWidgets", "[ \"clock\" ]"),
            child("rightWidgets", "{ tray = { enabled = true; }; }"),
            child("position", "\"top\""),
        ]);
        assert!(sections.left.is_some());
        assert!(sections.center.is_some());
        assert!(sections.right.is_some());
        assert_eq!(sections.extras.len(), 1);
        assert_eq!(TileSection::BarLeft.heading(), "Left widgets");
        assert_eq!(TileSection::BarCenter.heading(), "Center widgets");
        assert_eq!(TileSection::BarRight.heading(), "Right widgets");
    }

    #[test]
    // INVENTORY: ojuny.3.4
    fn section_overflow_fields_render_under_their_section() {
        for (name, section) in [
            ("leftOverflowMode", "left"),
            ("leftOverflowPosition", "left"),
            ("centerOverflowMode", "center"),
            ("centerOverflowPosition", "center"),
            ("rightOverflowMode", "right"),
            ("rightOverflowPosition", "right"),
        ] {
            assert!(is_overflow_field(name));
            assert_eq!(overflow_prefix(name), Some(section));
        }
        assert!(!is_overflow_field("position"));
        assert_eq!(overflow_prefix("position"), None);
    }

    #[test]
    // INVENTORY: ojuny.3.7
    fn hidden_settings_rows_follow_the_advanced_toggle() {
        assert!(settings_row_visible(false, false));
        assert!(settings_row_visible(false, true));
        assert!(!settings_row_visible(true, false));
        assert!(settings_row_visible(true, true));
    }

    #[test]
    // INVENTORY: ojuny.4.1
    fn the_dock_editor_edits_the_same_shape_in_its_own_control() {
        let (widgets, extras) = split_dock_children(vec![
            child("widgets", "{ dockLauncher = { enabled = true; }; }"),
            child("position", "\"bottom\""),
        ]);
        assert!(widgets.is_some());
        assert_eq!(extras.len(), 1);
        assert_eq!(TileSection::Dock.heading(), "Widgets");
        assert_eq!(TileSection::Dock.key(), "dock");
    }

    #[test]
    fn direct_scan_keeps_an_unannotated_dock_widgets_set_whole() {
        let record = Record {
            value: r#"{
              widgets = {
                dockLauncher = { enabled = true; _order = 10; };
                appsDock = { enabled = true; _order = 20; };
              };
              position = 1;
            }"#
            .to_string(),
            ..Record::default()
        };
        let scanned = scan_direct_children(&record, true);
        assert_eq!(scanned.len(), 2);
        assert_eq!(scanned[0].segments, vec!["widgets".to_string()]);
        assert!(scanned[0].value.contains("dockLauncher"));
        let (widgets, extras) = split_dock_children(scanned);
        assert!(widgets.is_some());
        assert_eq!(extras.len(), 1);
        assert_eq!(extras[0].segments, vec!["position".to_string()]);
    }

    #[test]
    fn direct_scan_captures_the_option_comment_on_a_child() {
        let record = Record {
            value: r#"{
              # @option label = "Widgets"; description = "Dock items";
              widgets = { dockLauncher = { enabled = true; _order = 10; }; };
              # @option widget = "dropdown"; label = "Position";
              position = 1;
            }"#
            .to_string(),
            ..Record::default()
        };
        let scanned = scan_direct_children(&record, true);
        assert_eq!(
            scanned[0].comment.as_deref(),
            Some("# @option label = \"Widgets\"; description = \"Dock items\";")
        );
        assert_eq!(
            scanned[1].comment.as_deref(),
            Some("# @option widget = \"dropdown\"; label = \"Position\";")
        );
    }
}
