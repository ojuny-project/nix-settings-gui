#![cfg_attr(not(feature = "ojuny-widgets"), allow(dead_code))]

use super::basic::build_raw;
use super::context::{BuildContext, ChangeHook};
use super::dispatch::{build, full_path};
use super::editor::Editor;
use super::names::{field_caption, field_help};
use crate::dsl::WidgetKind;
use crate::model::Record;
use crate::scan;
use crate::value;
use gtk::prelude::*;
use std::rc::Rc;
pub(crate) fn build_submodule(
    record: &Record,
    type_str: Option<&str>,
    ctx: &BuildContext,
) -> Editor {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.set_hexpand(true);
    let depth = ctx.depth + 1;
    let mut children = Vec::new();

    let scanned = scan_children(record, ctx.advanced);
    let ranks = crate::model::group_ranks(&scanned);
    let mut indexed: Vec<(usize, Record)> = scanned.into_iter().enumerate().collect();
    indexed.sort_by(|(ai, a), (bi, b)| crate::model::record_order(a, *ai, b, *bi, &ranks));

    for (_index, child) in indexed {
        let mut child_ctx = ctx.clone();
        child_ctx.depth = depth;
        child_ctx.path_prefix = full_path(record, ctx);
        let editor = build(&child, type_str, &child_ctx);
        root.append(&build_child_row(&child, &editor, depth, ctx.expand_details));
        children.push((child, editor));
    }
    Editor::Submodule { root, children }
}

pub(crate) fn flow_box(max_columns: u32) -> gtk::FlowBox {
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_homogeneous(true);
    flow.set_column_spacing(12);
    flow.set_row_spacing(6);
    flow.set_max_children_per_line(max_columns.max(1));
    flow.set_valign(gtk::Align::Start);
    flow
}

/// A row of labelled controls that wraps to an equal-width grid. Non-nestable:
/// children keep declaration order and do not indent further.
pub(crate) fn build_horizontal_submodule(
    record: &Record,
    type_str: Option<&str>,
    ctx: &BuildContext,
) -> Editor {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.set_hexpand(true);
    let flow = flow_box(record.spec.max_columns.unwrap_or(4));

    let mut children = Vec::new();
    for child in scan_children(record, ctx.advanced) {
        let mut child_ctx = ctx.clone();
        child_ctx.path_prefix = full_path(record, ctx);
        let editor = build(&child, type_str, &child_ctx);
        let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
        cell.set_hexpand(true);
        let label = child
            .spec
            .label
            .clone()
            .or_else(|| child.segments.last().cloned())
            .unwrap_or_else(|| child.path());
        let heading = gtk::Label::builder()
            .xalign(0.0)
            .label(label)
            .css_classes(["dim-label"])
            .build();
        if let Some(desc) = child.spec.description.as_deref() {
            heading.set_tooltip_text(Some(desc));
        }
        cell.append(&heading);
        let details = super::InfoDetails::new(
            child.spec.description.as_deref(),
            &child.origin,
            ctx.expand_details,
        );
        cell.append(&details.root);
        cell.append(&editor.root());
        flow.append(&cell);
        children.push((child, editor));
    }
    root.append(&flow);
    Editor::HorizontalSubmodule { root, children }
}
/// An editor for a bespoke widget's child record. Annotated or bare attribute
/// sets render as raw text so the widget can rewrite its value without
/// dropping nested content.
pub(crate) fn build_bespoke_child(record: &Record, ctx: &BuildContext) -> Editor {
    let composite = matches!(
        record.spec.widget,
        Some(WidgetKind::Submodule) | Some(WidgetKind::HorizontalSubmodule)
    ) || (record.spec.widget.is_none()
        && value::classify(&record.value) == value::ValueKind::AttrSet);
    if composite {
        let (view, root) = build_raw(&record.value, &record.spec);
        Editor::Raw { view, root }
    } else {
        build(record, None, ctx)
    }
}

pub(crate) fn build_position_dropdown(value_text: &str, tooltip: Option<&str>) -> Editor {
    let labels = ["Top", "Bottom", "Left", "Right"];
    let values = ["0", "1", "2", "3"];
    let selected = value_text.trim().parse::<i64>().unwrap_or(0).clamp(0, 3) as usize;
    let combo = gtk::DropDown::from_strings(&labels);
    combo.set_selected(selected as u32);
    combo.set_halign(gtk::Align::Start);
    if let Some(text) = tooltip {
        combo.set_tooltip_text(Some(text));
    }
    Editor::Dropdown {
        combo,
        choices: values.map(String::from).to_vec(),
    }
}

pub(crate) fn build_extra_editor(record: &Record, ctx: &BuildContext) -> Editor {
    let name = record
        .segments
        .last()
        .map(String::as_str)
        .unwrap_or_default();
    if name == "position" {
        build_position_dropdown(&record.value, record.spec.description.as_deref())
    } else {
        build_bespoke_child(record, ctx)
    }
}

pub(crate) fn build_pair_row(
    first: &Record,
    first_editor: &Editor,
    second: &Record,
    second_editor: &Editor,
) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_margin_start(12);
    for (record, editor) in [(first, first_editor), (second, second_editor)] {
        let name = record.segments.last().cloned().unwrap_or_default();
        let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let caption = gtk::Label::builder()
            .xalign(0.0)
            .label(
                record
                    .spec
                    .label
                    .clone()
                    .unwrap_or_else(|| field_caption(&name)),
            )
            .css_classes(["dim-label"])
            .build();
        if let Some(help) = record
            .spec
            .description
            .as_deref()
            .or_else(|| field_help(&name))
        {
            caption.set_tooltip_text(Some(help));
        }
        cell.append(&caption);
        cell.append(&editor.root());
        row.append(&cell);
    }
    row.upcast()
}
pub(crate) fn autohide_delay_pair<'a>(
    extras: &[&'a (Record, Editor)],
    index: usize,
) -> Option<&'a (Record, Editor)> {
    let (record, _) = extras.get(index)?;
    if record.segments.last().map(String::as_str) != Some("autoHide") {
        return None;
    }
    let (next, _) = extras.get(index + 1)?;
    if next.segments.last().map(String::as_str) == Some("autoHideDelay") {
        extras.get(index + 1).copied()
    } else {
        None
    }
}

pub(crate) fn horizontal_run(extras: &[&(Record, Editor)], index: usize) -> usize {
    let Some((first, _)) = extras.get(index) else {
        return 0;
    };
    if !first.spec.horizontal {
        return 0;
    }
    let group = first.spec.group.as_deref();
    let mut len = 1;
    for (record, _) in &extras[index + 1..] {
        if !record.spec.horizontal || record.spec.group.as_deref() != group {
            break;
        }
        len += 1;
    }
    len
}

pub(crate) fn append_flow_group(root: &gtk::Box, group: &[&(Record, Editor)]) {
    if let Some((first, _)) = group.first() {
        if let Some(name) = &first.spec.group {
            root.append(
                &gtk::Label::builder()
                    .xalign(0.0)
                    .label(name)
                    .css_classes(["dim-label"])
                    .build(),
            );
        }
        let flow = flow_box(first.spec.max_columns.unwrap_or(4));
        for (record, editor) in group {
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
            cell.set_hexpand(true);
            let label = record.spec.label.clone().unwrap_or_else(|| {
                record
                    .segments
                    .last()
                    .cloned()
                    .unwrap_or_else(|| record.path())
            });
            let caption = gtk::Label::builder()
                .xalign(0.0)
                .label(label)
                .css_classes(["dim-label"])
                .build();
            cell.append(&caption);
            cell.append(&editor.root());
            flow.append(&cell);
        }
        root.append(&flow);
    }
}

pub(crate) fn append_settings_rows(
    root: &gtk::Box,
    extras: &[(Record, Editor)],
    ctx: &BuildContext,
) {
    let visible: Vec<&(Record, Editor)> = extras
        .iter()
        .filter(|(record, _)| !(record.spec.hidden && !ctx.advanced))
        .collect();
    let mut index = 0;
    while index < visible.len() {
        let (record, editor) = visible[index];
        let run = horizontal_run(&visible, index);
        if run >= 2 {
            append_flow_group(root, &visible[index..index + run]);
            index += run;
            continue;
        }
        match autohide_delay_pair(&visible, index) {
            Some((delay_record, delay_editor)) => {
                root.append(&build_pair_row(record, editor, delay_record, delay_editor));
                index += 2;
            }
            None => {
                root.append(&build_child_row(record, editor, 1, ctx.expand_details));
                index += 1;
            }
        }
    }
}

/// Wrap the change hook so a row added after wiring still notifies the app's
/// handler, which the hook only holds once editing has begun.
pub(crate) fn hook_notify(on_change: &ChangeHook) -> Rc<dyn Fn()> {
    let hook = on_change.clone();
    Rc::new(move || {
        if let Some(cb) = hook.borrow().as_ref() {
            cb();
        }
    })
}
/// Scan a submodule value's direct children into offset records, dropping
/// hidden controls while the Advanced toggle is off.
pub(crate) fn scan_children(record: &Record, advanced: bool) -> Vec<Record> {
    let mut scanned = Vec::new();
    for mut child in scan::scan_value(&record.value) {
        offset_record(&mut child, record.byte_start, &record.file);
        if child.spec.hidden && !advanced {
            continue;
        }
        scanned.push(child);
    }
    scanned
}

/// Scan a collection's direct entries, keeping nested attribute sets whole.
pub(crate) fn scan_direct_children(record: &Record, advanced: bool) -> Vec<Record> {
    let mut scanned = Vec::new();
    for mut child in scan::scan_value_direct(&record.value) {
        offset_record(&mut child, record.byte_start, &record.file);
        if child.spec.hidden && !advanced {
            continue;
        }
        scanned.push(child);
    }
    scanned
}

/// One nested control: heading, editor, and a collapsible details row, indented
/// by `depth * 12` pixels (capped at four levels).
pub(crate) fn build_child_row(
    record: &Record,
    editor: &Editor,
    depth: usize,
    expanded: bool,
) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
    row.set_margin_start((depth.min(4) * 12) as i32);
    let name = record.segments.last().cloned().unwrap_or_default();
    let label = record
        .spec
        .label
        .clone()
        .unwrap_or_else(|| field_caption(&name));
    let heading = gtk::Label::builder()
        .xalign(0.0)
        .label(label)
        .css_classes(["dim-label"])
        .build();
    if let Some(help) = record
        .spec
        .description
        .as_deref()
        .or_else(|| field_help(&name))
    {
        heading.set_tooltip_text(Some(help));
    }
    row.append(&heading);
    row.append(&editor.root());
    let details =
        super::InfoDetails::new(record.spec.description.as_deref(), &record.origin, expanded);
    row.append(&details.root);
    row.upcast()
}

/// Shift a fragment record's spans into whole-file offsets.
pub(crate) fn offset_record(record: &mut Record, base: usize, file: &str) {
    record.byte_start += base;
    record.byte_end += base;
    if let Some((start, end)) = record.comment_span {
        record.comment_span = Some((start + base, end + base));
    }
    record.file = file.to_string();
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // INVENTORY: structure.1.5
    // INVENTORY: structure.3.5
    fn scan_children_filters_hidden_unless_advanced() {
        let text = r#"{
  /* @option widget = "submodule"; label = "Nested"; */
  nested = {
    /* @option label = "Visible"; */
    visible = true;
    /* @option label = "Hidden"; hidden = true; */
    hidden = false;
  };
}"#;
        let record = crate::scan::scan_value(text)
            .into_iter()
            .find(|r| r.path() == "nested")
            .unwrap();

        let visible_only = scan_children(&record, false);
        assert_eq!(visible_only.len(), 1);
        assert_eq!(
            visible_only[0].segments.last().map(String::as_str),
            Some("visible")
        );

        let all = scan_children(&record, true);
        assert_eq!(all.len(), 2);
    }

    fn gtk_ready() -> bool {
        gtk::is_initialized() || gtk::init().is_ok()
    }

    fn scanned(text: &str, path: &str) -> Record {
        crate::scan::scan_value(text)
            .into_iter()
            .find(|record| record.path() == path)
            .expect("the fixture contains the record")
    }

    fn row_box(widget: &gtk::Widget) -> gtk::Box {
        widget
            .clone()
            .downcast::<gtk::Box>()
            .expect("the row is a box")
    }

    fn details_labels(widget: &gtk::Widget) -> (gtk::Label, gtk::Label) {
        let row = row_box(widget);
        let details = row
            .last_child()
            .expect("the row has a details widget")
            .downcast::<gtk::Box>()
            .expect("the details root is a box");
        let revealer = details
            .last_child()
            .expect("the details root has a revealer")
            .downcast::<gtk::Revealer>()
            .expect("the details root holds a revealer");
        let content = revealer
            .child()
            .expect("the revealer holds the detail labels")
            .downcast::<gtk::Box>()
            .expect("the detail labels sit in a box");
        let description = content
            .first_child()
            .expect("the details box has a description")
            .downcast::<gtk::Label>()
            .expect("the description is a label");
        let origin = content
            .last_child()
            .expect("the details box has an origin")
            .downcast::<gtk::Label>()
            .expect("the origin is a label");
        (description, origin)
    }

    fn flow_cells(flow: &gtk::FlowBox) -> Vec<gtk::Box> {
        let mut cells = Vec::new();
        let mut child = flow.first_child();
        while let Some(widget) = child {
            let flow_child = widget
                .downcast::<gtk::FlowBoxChild>()
                .expect("the flow box wraps each child");
            cells.push(
                flow_child
                    .child()
                    .expect("the flow box child holds a cell")
                    .downcast::<gtk::Box>()
                    .expect("the cell is a box"),
            );
            child = flow_child.next_sibling();
        }
        cells
    }

    // INVENTORY: structure.1.1
    // INVENTORY: structure.1.4
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn t_structure_1_1_each_submodule_level_shows_its_own_heading() {
        if !gtk_ready() {
            return;
        }
        let text = r#"{
  /* @option widget = "submodule"; label = "Audio"; */
  audio = {
    /* @option label = "Enable"; */
    enable = true;
    /* @option widget = "submodule"; label = "Nested"; */
    nested = { /* @option label = "Value"; */ value = 1; };
  };
}"#;
        let record = scanned(text, "audio");
        let editor = build_submodule(&record, None, &BuildContext::default());
        let Editor::Submodule { root, children } = &editor else {
            panic!("expected a submodule");
        };
        assert_eq!(children.len(), 2);
        let mut headings = Vec::new();
        let mut row = root.first_child();
        while let Some(widget) = row {
            headings.push(
                row_box(&widget)
                    .first_child()
                    .expect("the child row has a heading")
                    .downcast::<gtk::Label>()
                    .expect("the heading is a label")
                    .label()
                    .to_string(),
            );
            row = widget.next_sibling();
        }
        assert_eq!(headings, vec!["Enable".to_string(), "Nested".to_string()]);
        let Editor::Submodule {
            root: nested_root, ..
        } = &children[1].1
        else {
            panic!("the nested attribute set renders as another submodule");
        };
        let nested_heading = row_box(&nested_root.first_child().unwrap())
            .first_child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(nested_heading.label(), "Value");
    }

    // INVENTORY: structure.1.2
    // INVENTORY: structure.3.3
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn t_structure_1_2_each_level_shows_its_own_imported_from() {
        if !gtk_ready() {
            return;
        }
        let switch = Editor::Switch(gtk::Switch::new());
        for origin in ["modules.nixos.audio", "modules.homeManager.desktop"] {
            let record = Record {
                segments: vec!["nested".to_string()],
                origin: origin.to_string(),
                ..Record::default()
            };
            let row = build_child_row(&record, &switch, 1, false);
            let (_, origin_label) = details_labels(&row);
            assert_eq!(origin_label.text(), format!("imported from {origin}"));
            assert!(origin_label.is_visible());
        }
    }

    // INVENTORY: structure.1.3
    // INVENTORY: structure.3.4
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn t_structure_1_3_indentation_grows_12px_per_level_and_stops() {
        if !gtk_ready() {
            return;
        }
        let editor = Editor::Switch(gtk::Switch::new());
        for (depth, expected) in [(0, 0), (1, 12), (4, 48), (9, 48)] {
            let record = Record::default();
            let row = build_child_row(&record, &editor, depth, false);
            assert_eq!(row_box(&row).margin_start(), expected);
        }
    }

    // INVENTORY: structure.1.6
    // INVENTORY: structure.1.7
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn t_structure_1_6_a_details_row_appears_only_when_a() {
        if !gtk_ready() {
            return;
        }
        let empty = crate::widgets::InfoDetails::new(None, "", false);
        assert!(!empty.root.is_visible());
        let origin = crate::widgets::InfoDetails::new(None, "modules.nixos.audio", false);
        assert!(origin.root.is_visible());
        assert!(!origin.revealer.is_visible());
        let description = crate::widgets::InfoDetails::new(Some("Use it"), "", false);
        assert!(description.root.is_visible());
        assert!(!description.revealer.is_visible());
    }

    // INVENTORY: structure.2.1
    // INVENTORY: structure.2.2
    // INVENTORY: structure.2.4
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn t_structure_2_1_children_are_laid_out_in_a_homogeneous() {
        if !gtk_ready() {
            return;
        }
        let flow = flow_box(4);
        assert!(flow.is_homogeneous());
        assert_eq!(flow.selection_mode(), gtk::SelectionMode::None);
        assert_eq!(flow.max_children_per_line(), 4);
        assert_eq!(flow.column_spacing(), 12);
        assert_eq!(flow.row_spacing(), 6);
        assert_eq!(flow_box(0).max_children_per_line(), 1);

        let text = r#"{
  /* @option widget = "horizontal-submodule"; maxColumns = 2; */
  row = { a = 1; b = 2; };
}"#;
        let record = scanned(text, "row");
        assert_eq!(record.spec.max_columns, Some(2));
        let editor = build_horizontal_submodule(&record, None, &BuildContext::default());
        let Editor::HorizontalSubmodule { root, .. } = &editor else {
            panic!("expected a horizontal submodule");
        };
        let flow = root
            .first_child()
            .unwrap()
            .downcast::<gtk::FlowBox>()
            .unwrap();
        assert_eq!(flow.max_children_per_line(), 2);
        for cell in flow_cells(&flow) {
            assert!(cell.hexpands(), "every cell shares the row width");
        }

        let default_text = r#"{
  /* @option widget = "horizontal-submodule"; */
  row = { a = 1; };
}"#;
        let default_record = scanned(default_text, "row");
        let default_editor =
            build_horizontal_submodule(&default_record, None, &BuildContext::default());
        let Editor::HorizontalSubmodule { root, .. } = &default_editor else {
            panic!("expected a horizontal submodule");
        };
        let default_flow = root
            .first_child()
            .unwrap()
            .downcast::<gtk::FlowBox>()
            .unwrap();
        assert_eq!(default_flow.max_children_per_line(), 4);
    }

    // INVENTORY: structure.2.3
    // INVENTORY: structure.2.5
    // INVENTORY: structure.2.6
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn t_structure_2_3_children_keep_declaration_order_and_are_not() {
        if !gtk_ready() {
            return;
        }
        let text = r#"{
  /* @option widget = "horizontal-submodule"; maxColumns = 3; */
  row = {
    /* @option label = "Zed"; */
    z = 1;
    a = 2;
    /* @option description = "Second field"; */
    b = 3;
  };
}"#;
        let record = scanned(text, "row");
        let editor = build_horizontal_submodule(&record, None, &BuildContext::default());
        let Editor::HorizontalSubmodule { root, children } = &editor else {
            panic!("expected a horizontal submodule");
        };
        let names: Vec<&str> = children
            .iter()
            .map(|(child, _)| child.segments.last().map(String::as_str).unwrap())
            .collect();
        assert_eq!(names, vec!["z", "a", "b"]);
        let flow = root
            .first_child()
            .unwrap()
            .downcast::<gtk::FlowBox>()
            .unwrap();
        let headings: Vec<gtk::Label> = flow_cells(&flow)
            .iter()
            .map(|cell| {
                cell.first_child()
                    .unwrap()
                    .downcast::<gtk::Label>()
                    .unwrap()
            })
            .collect();
        assert_eq!(headings[0].label(), "Zed");
        assert_eq!(headings[1].label(), "a");
        assert_eq!(headings[2].label(), "b");
        assert_eq!(headings[0].tooltip_text(), None);
        assert_eq!(headings[1].tooltip_text(), None);
        assert_eq!(headings[2].tooltip_text().as_deref(), Some("Second field"));
    }

    // INVENTORY: structure.3.1
    // INVENTORY: structure.3.2
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn t_structure_3_1_the_heading_falls_back_from_option_label() {
        if !gtk_ready() {
            return;
        }
        let switch = Editor::Switch(gtk::Switch::new());
        let custom = Record {
            segments: vec!["some_field".to_string()],
            spec: crate::dsl::OptionSpec {
                label: Some("Readable".to_string()),
                description: Some("Explains the field".to_string()),
                ..crate::dsl::OptionSpec::default()
            },
            ..Record::default()
        };
        let row = build_child_row(&custom, &switch, 1, false);
        let heading = row_box(&row)
            .first_child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(heading.label(), "Readable");
        assert_eq!(
            heading.tooltip_text().as_deref(),
            Some("Explains the field")
        );

        let fallback = Record {
            segments: vec!["some_field".to_string()],
            ..Record::default()
        };
        let row = build_child_row(&fallback, &switch, 1, false);
        let heading = row_box(&row)
            .first_child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(heading.label(), "Some Field");
        assert_eq!(heading.tooltip_text(), None);
    }

    // INVENTORY: structure.3.6
    #[test]
    fn t_structure_3_6_a_fragment_record_s_spans_are_shifted() {
        let mut record = Record {
            byte_start: 10,
            byte_end: 20,
            comment_span: Some((1, 2)),
            file: "fragment.nix".to_string(),
            ..Record::default()
        };
        offset_record(&mut record, 100, "modules/audio.nix");
        assert_eq!(record.byte_start, 110);
        assert_eq!(record.byte_end, 120);
        assert_eq!(record.comment_span, Some((101, 102)));
        assert_eq!(record.file, "modules/audio.nix");
    }
}
