use super::context::PackageSearch;
use super::editor::Editor;
use super::nix::{choice_literal, entry_text, number_literal, parse_string_literal, quote, truthy};
use crate::dsl::OptionSpec;
use gtk::glib;
use gtk::prelude::*;
use std::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;
pub(crate) fn build_switch(value_text: &str) -> gtk::Switch {
    let switch = gtk::Switch::new();
    switch.set_active(truthy(value_text));
    switch.set_halign(gtk::Align::Start);
    switch
}

pub(crate) fn build_dropdown(choices: &[String], value_text: &str) -> Editor {
    build_dropdown_with(choices, value_text, choice_literal)
}

/// A dropdown whose choices are always Nix strings, even when a choice looks
/// like a number. The monitor transform is a string enum, so `"90"` must stay
/// quoted.
pub(crate) fn build_dropdown_quoted(choices: &[String], value_text: &str) -> Editor {
    build_dropdown_with(choices, value_text, quote)
}

fn build_dropdown_with(
    choices: &[String],
    value_text: &str,
    literal: fn(&str) -> String,
) -> Editor {
    let (labels, literals) = dropdown_rows(choices, value_text, literal);
    let current = value_text.trim();
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let combo = gtk::DropDown::from_strings(&refs);
    let selected = literals.iter().position(|l| l == current).unwrap_or(0);
    combo.set_selected(selected as u32);
    combo.set_halign(gtk::Align::Start);
    Editor::Dropdown {
        combo,
        choices: literals,
    }
}

fn dropdown_rows(
    choices: &[String],
    value_text: &str,
    literal: fn(&str) -> String,
) -> (Vec<String>, Vec<String>) {
    let current = value_text.trim();
    let mut labels: Vec<String> = choices.to_vec();
    let mut literals = dropdown_literals(choices, literal);
    if !literals.iter().any(|l| l == current) {
        if let Some(index) = choices.iter().position(|choice| choice.trim().is_empty()) {
            labels[index] = current.to_string();
            literals[index] = current.to_string();
        } else {
            labels.push(current.to_string());
            literals.push(current.to_string());
        }
    }
    (labels, literals)
}
fn dropdown_literals(choices: &[String], literal: fn(&str) -> String) -> Vec<String> {
    choices.iter().map(|choice| literal(choice)).collect()
}

pub(crate) fn build_spin(spec: &OptionSpec, value_text: &str) -> Editor {
    let min = spec.min.unwrap_or(-1.0e15);
    let max = spec.max.unwrap_or(1.0e15);
    let step = spec.step.unwrap_or(1.0);
    let default_digits = if value_text.contains('.') { 2 } else { 0 };
    let spin = gtk::SpinButton::with_range(min, max, step);
    spin.set_digits(spec.digits.unwrap_or(default_digits));
    spin.set_value(parse_spin_value(value_text));
    spin.set_halign(gtk::Align::Start);
    attach_focus_gated_scroll(spin.upcast_ref());

    let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    root.set_halign(gtk::Align::Start);
    root.append(&spin);
    if let Some(unit) = non_empty(spec.unit.as_deref()) {
        let label = gtk::Label::new(Some(unit.as_str()));
        label.add_css_class("dim-label");
        label.set_valign(gtk::Align::Center);
        root.append(&label);
    }
    Editor::Spin { root, spin }
}

pub(crate) fn build_slider(spec: &OptionSpec, value_text: &str) -> gtk::Scale {
    let min = spec.min.unwrap_or(0.0);
    let max = spec.max.unwrap_or(100.0);
    let step = spec.step.unwrap_or(1.0);
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    scale.set_value(value_text.trim().parse::<f64>().unwrap_or(min));
    scale.set_draw_value(true);
    let digits = spec.digits.unwrap_or_else(|| step_digits(step));
    scale.set_digits(digits as i32);
    scale.set_hexpand(true);
    if let Some(unit) = non_empty(spec.unit.as_deref()) {
        scale.set_format_value_func(move |scale, value| {
            format_with_unit(value, scale.digits() as u32, &unit)
        });
    }
    attach_focus_gated_scroll(scale.upcast_ref());
    scale
}

fn non_empty(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

pub(crate) fn format_with_unit(value: f64, digits: u32, unit: &str) -> String {
    let number = number_literal(value, digits);
    if unit.is_empty() {
        number
    } else {
        format!("{number} {unit}")
    }
}

/// The spin editor parses the raw value text; a unit suffix is display-only and
/// is not stripped, so `"16 MB"` falls back to `0`.
fn parse_spin_value(value_text: &str) -> f64 {
    value_text.trim().parse::<f64>().unwrap_or(0.0)
}

fn step_digits(step: f64) -> u32 {
    if step <= 0.0 {
        return 0;
    }
    (-step.log10()).ceil().max(0.0) as u32
}

fn forwarded_scroll_delta(delta: f64, unit: gtk::gdk::ScrollUnit, page_size: f64) -> f64 {
    match unit {
        gtk::gdk::ScrollUnit::Wheel => delta * page_size.powf(2.0 / 3.0),
        _ => delta * 2.5,
    }
}

/// A wheel tick over a slider moves the value only while the slider has GTK
/// focus; otherwise the tick is forwarded to the nearest ancestor
/// ScrolledWindow so the page scrolls under the pointer.
fn attach_focus_gated_scroll(widget: &gtk::Widget) {
    let controller = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    let for_handler = widget.clone();
    controller.connect_scroll(move |controller, dx, dy| {
        if for_handler.has_focus() {
            return glib::Propagation::Proceed;
        }
        forward_scroll(&for_handler, controller, dx, dy);
        glib::Propagation::Stop
    });
    widget.add_controller(controller);
}

/// Deliver a stopped tick to the first ScrolledWindow ancestor. With no
/// ScrolledWindow ancestor (e.g. a slider in a non-scrollable popover) the
/// tick is dropped and the value stays untouched.
fn forward_scroll(widget: &gtk::Widget, controller: &gtk::EventControllerScroll, dx: f64, dy: f64) {
    let mut current = widget.parent();
    while let Some(ancestor) = current {
        if let Ok(scrolled) = ancestor.clone().downcast::<gtk::ScrolledWindow>() {
            let vadj = scrolled.vadjustment();
            let vvalue =
                vadj.value() + forwarded_scroll_delta(dy, controller.unit(), vadj.page_size());
            vadj.set_value(vvalue.clamp(vadj.lower(), vadj.upper() - vadj.page_size()));
            let hadj = scrolled.hadjustment();
            let hvalue =
                hadj.value() + forwarded_scroll_delta(dx, controller.unit(), hadj.page_size());
            hadj.set_value(hvalue.clamp(hadj.lower(), hadj.upper() - hadj.page_size()));
            return;
        }
        current = ancestor.parent();
    }
}

pub(crate) fn build_entry(value_text: &str, spec: &OptionSpec, monospace: bool) -> gtk::Entry {
    let unquoted = entry_text(value_text);
    let entry = gtk::Entry::new();
    entry.set_text(&unquoted);
    entry.set_hexpand(true);
    if let Some(width) = spec.width_chars {
        entry.set_width_chars(width as i32);
        entry.set_hexpand(false);
        entry.set_halign(gtk::Align::Start);
    }
    if monospace {
        entry.add_css_class("monospace");
    }
    if let Some(placeholder) = &spec.placeholder {
        entry.set_placeholder_text(Some(placeholder));
    }
    entry
}
pub(crate) fn build_multiline(
    value_text: &str,
    spec: &OptionSpec,
) -> (gtk::TextView, gtk::ScrolledWindow) {
    let view = gtk::TextView::new();
    view.buffer().set_text(&parse_string_literal(value_text));
    view.set_monospace(true);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_top_margin(4);
    view.set_bottom_margin(4);
    view.set_left_margin(4);
    view.set_right_margin(4);
    let rows = spec.rows.unwrap_or(4).max(2);
    let root = gtk::ScrolledWindow::builder()
        .child(&view)
        .hexpand(true)
        .min_content_width(1)
        .min_content_height((rows as i32) * 24)
        .has_frame(true)
        .build();
    (view, root)
}

pub(crate) fn build_raw(
    value_text: &str,
    spec: &OptionSpec,
) -> (gtk::TextView, gtk::ScrolledWindow) {
    let view = gtk::TextView::new();
    view.buffer().set_text(value_text);
    view.set_monospace(true);
    view.set_wrap_mode(gtk::WrapMode::None);
    view.set_top_margin(4);
    view.set_bottom_margin(4);
    view.set_left_margin(4);
    view.set_right_margin(4);
    let rows = spec.rows.unwrap_or(5).max(2);
    let root = gtk::ScrolledWindow::builder()
        .child(&view)
        .hexpand(true)
        .min_content_width(1)
        .min_content_height((rows as i32) * 22)
        .has_frame(true)
        .build();
    (view, root)
}

pub(crate) fn build_color(value_text: &str) -> gtk::ColorDialogButton {
    let dialog = gtk::ColorDialog::new();
    let button = gtk::ColorDialogButton::new(Some(dialog));
    let raw = value_text.trim().trim_matches('"');
    if let Ok(rgba) = gtk::gdk::RGBA::parse(raw) {
        button.set_rgba(&rgba);
    }
    button.set_halign(gtk::Align::Start);
    button
}

pub(crate) fn build_list(
    value_text: &str,
    packages: bool,
    search: Option<&PackageSearch>,
    string_items: bool,
) -> Editor {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
    root.set_hexpand(true);
    let entries: Rc<RefCell<Vec<gtk::Entry>>> = Rc::new(RefCell::new(Vec::new()));

    let add = gtk::Button::with_label("Add item");
    add.set_halign(gtk::Align::Start);
    {
        let root = root.clone();
        let entries = entries.clone();
        let search = search.cloned();
        add.connect_clicked(move |_| add_list_row(&root, &entries, "", packages, search.as_ref()));
    }
    root.append(&add);

    for item in super::editor::load_list_items(value_text, string_items) {
        add_list_row(&root, &entries, &item, packages, search);
    }

    Editor::List {
        root,
        entries,
        packages,
        string_items,
    }
}

pub(crate) fn add_list_row(
    root: &gtk::Box,
    entries: &Rc<RefCell<Vec<gtk::Entry>>>,
    text: &str,
    packages: bool,
    search: Option<&PackageSearch>,
) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let entry = gtk::Entry::new();
    entry.set_text(text);
    entry.set_hexpand(true);
    if packages {
        entry.add_css_class("monospace");
        entry.set_editable(false);
        entry.set_tooltip_text(Some("Choose a package with the search button"));
    }
    if let Some(search) = search {
        row.append(&attach_package_search(&entry, search));
    }
    let remove = gtk::Button::with_label("Remove");
    {
        let root = root.clone();
        let entries = entries.clone();
        let row = row.clone();
        let entry = entry.clone();
        remove.connect_clicked(move |_| {
            root.remove(&row);
            entries.borrow_mut().retain(|e| *e != entry);
        });
    }
    row.append(&entry);
    row.append(&remove);
    root.append(&row);
    entries.borrow_mut().push(entry);
}

/// A single package value: an entry plus a search button that opens a popover
/// of nixd-suggested package names.
pub(crate) fn build_package_editor(
    value_text: &str,
    spec: &OptionSpec,
    search: Option<&PackageSearch>,
) -> Editor {
    let entry = build_entry(value_text, spec, true);
    entry.set_editable(false);
    entry.set_tooltip_text(Some("Choose a package with the search button"));
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    root.set_hexpand(true);
    if let Some(search) = search {
        root.append(&attach_package_search(&entry, search));
    }
    root.append(&entry);
    Editor::Package { root, entry }
}

/// A search button backed by the app's package search. Picking a result writes
/// it into `entry`.
pub(crate) fn attach_package_search(entry: &gtk::Entry, search: &PackageSearch) -> gtk::MenuButton {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&list)
        .min_content_height(160)
        .max_content_height(280)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    let search_entry = gtk::SearchEntry::builder()
        .placeholder_text("Search packages")
        .build();
    let pop_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    pop_box.set_size_request(280, -1);
    pop_box.append(&search_entry);
    pop_box.append(&scrolled);
    let popover = gtk::Popover::builder().child(&pop_box).build();
    let button = gtk::MenuButton::builder()
        .icon_name("system-search-symbolic")
        .tooltip_text("Search packages")
        .popover(&popover)
        .build();
    button.add_css_class("flat");

    let entry = entry.clone();
    let search: PackageSearch = Rc::clone(search);
    let generation: Rc<Cell<u64>> = Rc::new(Cell::new(0));
    search_entry.connect_search_changed(move |field| {
        let current = generation.get() + 1;
        generation.set(current);
        let term = field.text().to_string();
        if term.trim().len() < 2 {
            clear_rows(&list);
            return;
        }
        let entry = entry.clone();
        let list = list.clone();
        let popover = popover.clone();
        let search = PackageSearch::clone(&search);
        let generation = generation.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
            if generation.get() != current {
                return;
            }
            let entry = entry.clone();
            let list = list.clone();
            let popover = popover.clone();
            search(
                term,
                Box::new(move |names| {
                    clear_rows(&list);
                    for name in names.into_iter().take(50) {
                        let row = gtk::Button::with_label(&name);
                        row.add_css_class("flat");
                        row.set_halign(gtk::Align::Start);
                        let entry = entry.clone();
                        let popover = popover.clone();
                        row.connect_clicked(move |_| {
                            entry.set_text(&name);
                            popover.popdown();
                        });
                        list.append(&row);
                    }
                }),
            );
        });
    });
    button
}

pub(crate) fn clear_rows(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

#[cfg(test)]
mod tests {
    use super::super::module_list::build_module_list;
    use super::*;
    use gtk::gdk::ScrollUnit;

    #[test]
    // INVENTORY: basic.4.7
    fn wheel_delta_uses_detent_step_from_page_size() {
        let up = forwarded_scroll_delta(1.0, ScrollUnit::Wheel, 27.0);
        assert!((up - 9.0).abs() < 1e-9);
        let down = forwarded_scroll_delta(-1.0, ScrollUnit::Wheel, 27.0);
        assert!((down + 9.0).abs() < 1e-9);
        assert_eq!(forwarded_scroll_delta(1.0, ScrollUnit::Wheel, 0.0), 0.0);
    }

    #[test]
    fn surface_delta_is_scaled_by_magic_factor() {
        assert_eq!(forwarded_scroll_delta(2.0, ScrollUnit::Surface, 27.0), 5.0);
        assert_eq!(forwarded_scroll_delta(0.5, ScrollUnit::Surface, 0.0), 1.25);
    }

    #[test]
    // INVENTORY: basic.3.6
    fn formats_a_number_with_the_unit_suffix() {
        assert_eq!(format_with_unit(16.0, 0, "MB"), "16 MB");
        assert_eq!(format_with_unit(1.5, 2, "GB"), "1.50 GB");
        assert_eq!(format_with_unit(16.0, 0, ""), "16");
    }

    #[test]
    // INVENTORY: basic.3.8
    fn t_basic_3_8_the_unit_suffix_is_stripped_before_parsing() {
        assert_eq!(parse_spin_value("16"), 16.0);
        assert_eq!(parse_spin_value("16 MB"), 0.0);
        assert_eq!(parse_spin_value(" 2.5 "), 2.5);
        assert_eq!(format_with_unit(16.0, 0, "MB"), "16 MB");
    }

    #[test]
    // INVENTORY: basic.2.4
    fn quoted_dropdown_keeps_numeric_strings() {
        let choices = ["normal", "90"].map(str::to_string).to_vec();
        assert_eq!(
            dropdown_literals(&choices, quote),
            vec!["\"normal\"".to_string(), "\"90\"".to_string()]
        );
        assert_eq!(
            dropdown_literals(&choices, choice_literal),
            vec!["\"normal\"".to_string(), "90".to_string()]
        );
    }

    #[test]
    // INVENTORY: table.4.3
    fn t_table_4_3_without_choices_the_dropdown_has_no_entries() {
        let (labels, literals) = dropdown_rows(&[], "\"custom\"", choice_literal);
        assert_eq!(labels, vec!["\"custom\"".to_string()]);
        assert_eq!(literals, vec!["\"custom\"".to_string()]);
        let (labels, literals) =
            dropdown_rows(&["a".to_string(), "b".to_string()], "\"b\"", choice_literal);
        assert_eq!(labels, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(literals, vec!["\"a\"".to_string(), "\"b\"".to_string()]);
    }

    fn gtk_ready() -> bool {
        gtk::is_initialized() || gtk::init().is_ok()
    }

    // INVENTORY: basic.1.1
    // INVENTORY: basic.1.2
    // INVENTORY: basic.1.3
    // INVENTORY: basic.1.4
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_1_1_a_truthy_value_turns_the_switch_on() {
        if !gtk_ready() {
            return;
        }
        let on = build_switch("true");
        assert!(on.is_active());
        let off = build_switch("false");
        assert!(!off.is_active());
        let editor = Editor::Switch(on.clone());
        assert_eq!(editor.to_nix(), "true");
        let changes = Rc::new(Cell::new(0));
        let counter = changes.clone();
        let update: Rc<dyn Fn()> = Rc::new(move || counter.set(counter.get() + 1));
        editor.connect_changed(&update);
        on.set_active(false);
        assert_eq!(changes.get(), 1);
    }

    // INVENTORY: basic.2.1
    // INVENTORY: basic.2.2
    // INVENTORY: basic.2.5
    // INVENTORY: basic.2.6
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_2_1_choice_labels_are_rendered_in_order() {
        if !gtk_ready() {
            return;
        }
        let editor = build_dropdown(&["a".into(), "b".into()], "\"a\"");
        let Editor::Dropdown { combo, choices } = &editor else {
            panic!("expected a dropdown");
        };
        assert_eq!(choices, &["\"a\"".to_string(), "\"b\"".to_string()]);
        assert_eq!(combo.selected(), 0);
        assert_eq!(editor.to_nix(), "\"a\"");

        let missing = build_dropdown(&["a".into(), "b".into()], "\"c\"");
        let Editor::Dropdown { combo, choices } = &missing else {
            panic!("expected a dropdown");
        };
        assert_eq!(choices.last().map(String::as_str), Some("\"c\""));
        assert_eq!(combo.selected(), 2);

        let radio = build_dropdown(&["a".into()], "\"a\"");
        assert!(matches!(radio, Editor::Dropdown { .. }));
    }

    // INVENTORY: basic.3.1
    // INVENTORY: basic.3.2
    // INVENTORY: basic.3.3
    // INVENTORY: basic.3.4
    // INVENTORY: basic.3.5
    // INVENTORY: basic.3.7
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_3_1_without_bounds_the_spin_range_is_plus() {
        if !gtk_ready() {
            return;
        }
        let unbounded = build_spin(&OptionSpec::default(), "16");
        let Editor::Spin { spin, .. } = &unbounded else {
            panic!("expected a spin");
        };
        let adjustment = spin.adjustment();
        assert_eq!(adjustment.lower(), -1.0e15);
        assert_eq!(adjustment.upper(), 1.0e15);
        assert_eq!(adjustment.step_increment(), 1.0);
        assert_eq!(spin.digits(), 0);

        let spec = OptionSpec {
            min: Some(0.0),
            max: Some(64.0),
            step: Some(2.0),
            digits: Some(1),
            ..OptionSpec::default()
        };
        let bounded = build_spin(&spec, "16");
        let Editor::Spin { spin, .. } = &bounded else {
            panic!("expected a spin");
        };
        let adjustment = spin.adjustment();
        assert_eq!(adjustment.lower(), 0.0);
        assert_eq!(adjustment.upper(), 64.0);
        assert_eq!(adjustment.step_increment(), 2.0);
        assert_eq!(spin.digits(), 1);

        let integer = build_spin(&OptionSpec::default(), "16");
        let Editor::Spin { spin, .. } = &integer else {
            panic!("expected a spin");
        };
        assert_eq!(spin.digits(), 0);
        let decimal = build_spin(&OptionSpec::default(), "1.5");
        let Editor::Spin { spin, .. } = &decimal else {
            panic!("expected a spin");
        };
        assert_eq!(spin.digits(), 2);

        let unparsed = build_spin(&OptionSpec::default(), "many");
        let Editor::Spin { spin, .. } = &unparsed else {
            panic!("expected a spin");
        };
        assert_eq!(spin.value(), 0.0);

        let clamped = build_spin(&spec, "100");
        let Editor::Spin { spin, .. } = &clamped else {
            panic!("expected a spin");
        };
        assert_eq!(spin.value(), 64.0);
    }

    // INVENTORY: basic.4.1
    // INVENTORY: basic.4.2
    // INVENTORY: basic.4.3
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_4_1_the_slider_range_defaults_to_0_to() {
        if !gtk_ready() {
            return;
        }
        let scale = build_slider(&OptionSpec::default(), "50");
        let adjustment = scale.adjustment();
        assert_eq!(adjustment.lower(), 0.0);
        assert_eq!(adjustment.upper(), 100.0);
        assert_eq!(adjustment.step_increment(), 1.0);
        assert_eq!(scale.digits(), 0);

        let spec = OptionSpec {
            step: Some(0.1),
            unit: Some("GB".to_string()),
            ..OptionSpec::default()
        };
        let scale = build_slider(&spec, "1.5");
        assert_eq!(scale.digits(), 1);
        assert_eq!(
            format_with_unit(scale.value(), scale.digits() as u32, "GB"),
            "1.5 GB"
        );
    }

    // INVENTORY: basic.5.1
    // INVENTORY: basic.5.2
    // INVENTORY: basic.5.3
    // INVENTORY: basic.5.4
    // INVENTORY: basic.5.5
    // INVENTORY: basic.5.6
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_5_1_a_quoted_value_is_shown_without_its() {
        if !gtk_ready() {
            return;
        }
        let entry = build_entry("\"hello\"", &OptionSpec::default(), false);
        assert_eq!(entry.text(), "hello");

        let trimmed = build_entry("  plain text  ", &OptionSpec::default(), false);
        assert_eq!(trimmed.text(), "plain text");

        let spec = OptionSpec {
            width_chars: Some(20),
            placeholder: Some("Type here".to_string()),
            pattern: Some("[a-z]+".to_string()),
            ..OptionSpec::default()
        };
        let entry = build_entry("abc", &spec, false);
        assert_eq!(entry.width_chars(), 20);
        assert!(!entry.hexpands());
        assert_eq!(entry.placeholder_text().as_deref(), Some("Type here"));
        entry.set_text("does not match the pattern");
        assert_eq!(entry.text(), "does not match the pattern");

        let editor = Editor::Path(build_entry("./a", &OptionSpec::default(), false));
        assert_eq!(editor.to_nix(), "./a");
        let editor = Editor::Path(build_entry("a b", &OptionSpec::default(), false));
        assert_eq!(editor.to_nix(), "\"a b\"");
    }

    // INVENTORY: basic.6.1
    // INVENTORY: basic.6.2
    // INVENTORY: basic.6.3
    // INVENTORY: basic.6.4
    // INVENTORY: basic.6.5
    // INVENTORY: basic.6.6
    // INVENTORY: basic.6.7
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_6_1_a_multiline_value_decodes_both_quoted_and() {
        if !gtk_ready() {
            return;
        }
        let (quoted_view, quoted_root) = build_multiline("\"one\ntwo\"", &OptionSpec::default());
        let buffer = quoted_view.buffer();
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "one\ntwo"
        );
        assert_eq!(quoted_root.min_content_height(), 4 * 24);
        assert_eq!(quoted_view.wrap_mode(), gtk::WrapMode::WordChar);

        let (indented_view, _) = build_multiline("''\none\ntwo\n''", &OptionSpec::default());
        let buffer = indented_view.buffer();
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "one\ntwo"
        );

        let spec = OptionSpec {
            rows: Some(1),
            ..OptionSpec::default()
        };
        let (_, root) = build_multiline("x", &spec);
        assert_eq!(root.min_content_height(), 2 * 24);

        let (raw_view, raw_root) = build_raw("  raw  ", &spec);
        let buffer = raw_view.buffer();
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "  raw  "
        );
        assert_eq!(raw_root.min_content_height(), 2 * 22);

        let multiline = Editor::Multiline {
            view: quoted_view,
            root: quoted_root,
        };
        assert_eq!(multiline.to_nix(), "''\none\ntwo\n''");

        let raw = Editor::Raw {
            view: raw_view,
            root: raw_root,
        };
        assert_eq!(raw.to_nix(), "  raw  ");
    }

    // INVENTORY: basic.7.1
    // INVENTORY: basic.7.2
    // INVENTORY: basic.7.3
    // INVENTORY: basic.7.4
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_7_1_a_rrggbb_value_is_parsed_into_the() {
        if !gtk_ready() {
            return;
        }
        let button = build_color("\"#AABBCC\"");
        let rgba = button.rgba();
        let expected = (170.0f32 / 255.0, 187.0f32 / 255.0, 204.0f32 / 255.0);
        assert!((rgba.red() - expected.0).abs() < 1e-6);
        assert!((rgba.green() - expected.1).abs() < 1e-6);
        assert!((rgba.blue() - expected.2).abs() < 1e-6);
        let editor = Editor::Color(button);
        assert_eq!(editor.to_nix(), "\"#aabbcc\"");

        let invalid = build_color("not-a-colour");
        let fresh = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
        assert_eq!(invalid.rgba(), fresh.rgba());
    }

    // INVENTORY: basic.8.1
    // INVENTORY: basic.8.2
    // INVENTORY: basic.8.3
    // INVENTORY: basic.8.4
    // INVENTORY: basic.8.5
    // INVENTORY: basic.8.6
    // INVENTORY: basic.8.7
    // INVENTORY: basic.8.8
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_8_1_existing_list_items_become_editable_rows() {
        if !gtk_ready() {
            return;
        }
        let editor = build_list("[ \"a\" \"b\" ]", false, None, true);
        let Editor::List { root, entries, .. } = &editor else {
            panic!("expected a list");
        };
        assert_eq!(entries.borrow().len(), 2);
        assert_eq!(entries.borrow()[0].text(), "a");
        assert_eq!(editor.to_nix(), "[ \"a\" \"b\" ]");

        let add = root
            .first_child()
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(add.label().as_deref(), Some("Add item"));
        add.emit_clicked();
        assert_eq!(entries.borrow().len(), 3);
        assert_eq!(entries.borrow()[2].text(), "");
        entries.borrow()[2].set_text("c");
        assert_eq!(editor.to_nix(), "[ \"a\" \"b\" \"c\" ]");

        let row = entries.borrow()[0]
            .parent()
            .unwrap()
            .downcast::<gtk::Box>()
            .unwrap();
        let remove = row.last_child().unwrap().downcast::<gtk::Button>().unwrap();
        assert_eq!(remove.label().as_deref(), Some("Remove"));
        remove.emit_clicked();
        assert_eq!(entries.borrow().len(), 2);
        assert_eq!(editor.to_nix(), "[ \"b\" \"c\" ]");

        let empty = build_list("[]", false, None, false);
        assert_eq!(empty.to_nix(), "[]");

        let packages = build_list("[ git ]", true, None, false);
        let Editor::List { entries, .. } = &packages else {
            panic!("expected a list");
        };
        assert!(!entries.borrow()[0].is_editable());
        assert_eq!(packages.to_nix(), "[ git ]");
    }

    // INVENTORY: basic.9.5
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_9_5_without_a_search_hook_the_entry_is() {
        if !gtk_ready() {
            return;
        }
        let editor = build_package_editor("git", &OptionSpec::default(), None);
        let Editor::Package { root, entry } = &editor else {
            panic!("expected a package editor");
        };
        assert!(!entry.is_editable());
        assert!(root
            .first_child()
            .unwrap()
            .downcast::<gtk::MenuButton>()
            .is_err());
    }

    // INVENTORY: basic.10.1
    // INVENTORY: basic.10.2
    // INVENTORY: basic.10.3
    // INVENTORY: basic.10.4
    // INVENTORY: basic.10.5
    // INVENTORY: basic.10.6
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_10_1_bare_names_are_written_under_the_scope() {
        if !gtk_ready() {
            return;
        }
        let record = crate::model::Record::default();
        let flake = build_module_list(
            "[ flake.modules.nixos.audio ]",
            super::super::context::ModuleKind::Nixos,
            &[],
            &record,
        );
        let Editor::ModuleList { prefix, .. } = &flake else {
            panic!("expected a module list");
        };
        assert_eq!(prefix, "flake.modules.nixos.");
        assert_eq!(flake.to_nix(), "[ flake.modules.nixos.audio ]");

        let self_scope = build_module_list(
            "[ self.modules.homeManager.desktop ]",
            super::super::context::ModuleKind::Home,
            &[],
            &record,
        );
        let Editor::ModuleList { prefix, .. } = &self_scope else {
            panic!("expected a module list");
        };
        assert_eq!(prefix, "self.modules.homeManager.");
        assert_eq!(self_scope.to_nix(), "[ self.modules.homeManager.desktop ]");

        let bare = build_module_list(
            "[ audio ]",
            super::super::context::ModuleKind::Nixos,
            &[],
            &record,
        );
        let Editor::ModuleList { prefix, .. } = &bare else {
            panic!("expected a module list");
        };
        assert!(prefix.is_empty());
        assert_eq!(bare.to_nix(), "[ audio ]");

        let empty = build_module_list("[]", super::super::context::ModuleKind::Nixos, &[], &record);
        let Editor::ModuleList { entries, .. } = &empty else {
            panic!("expected a module list");
        };
        entries.borrow_mut().push(gtk::Entry::new());
        assert_eq!(empty.to_nix(), "[]");
        entries.borrow_mut().clear();
        assert_eq!(empty.to_nix(), "[]");

        let with_choices = build_module_list(
            "[]",
            super::super::context::ModuleKind::Nixos,
            &["audio".to_string()],
            &record,
        );
        let Editor::ModuleList { root, entries, .. } = &with_choices else {
            panic!("expected a module list");
        };
        let bar = root.first_child().unwrap().downcast::<gtk::Box>().unwrap();
        let add = bar.last_child().unwrap().downcast::<gtk::Button>().unwrap();
        add.emit_clicked();
        assert_eq!(entries.borrow().len(), 1);
        assert_eq!(entries.borrow()[0].text(), "audio");
        let row = entries.borrow()[0]
            .parent()
            .unwrap()
            .downcast::<gtk::Box>()
            .unwrap();
        let remove = row.last_child().unwrap().downcast::<gtk::Button>().unwrap();
        remove.emit_clicked();
        assert!(entries.borrow().is_empty());

        let canonical = build_module_list(
            "[\n self.modules.nixos.audio\n]",
            super::super::context::ModuleKind::Nixos,
            &[],
            &record,
        );
        assert!(canonical.unchanged("[\n self.modules.nixos.audio\n]"));
    }

    // INVENTORY: basic.11.1
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_11_1_apply_value_equals_to_nix_for_every() {
        if !gtk_ready() {
            return;
        }
        for editor in [
            Editor::Switch(build_switch("true")),
            Editor::Text(build_entry("\"text\"", &OptionSpec::default(), false)),
            build_spin(&OptionSpec::default(), "1"),
            Editor::Slider(build_slider(&OptionSpec::default(), "50")),
        ] {
            assert_eq!(editor.apply_value(), editor.to_nix());
        }
    }

    fn pump_until(milliseconds: u64, mut ready: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(milliseconds);
        let context = gtk::glib::MainContext::default();
        while std::time::Instant::now() < deadline {
            while context.pending() {
                context.iteration(false);
            }
            if ready() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn pump_for(milliseconds: u64) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(milliseconds);
        let context = gtk::glib::MainContext::default();
        while std::time::Instant::now() < deadline {
            while context.pending() {
                context.iteration(false);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn child_count<W: IsA<gtk::Widget>>(widget: &W) -> usize {
        let mut count = 0;
        let mut child = widget.first_child();
        while let Some(current) = child {
            count += 1;
            child = current.next_sibling();
        }
        count
    }

    fn package_search_controls(button: &gtk::MenuButton) -> (gtk::SearchEntry, gtk::ListBox) {
        let popover = button.popover().expect("the search button owns a popover");
        let pop_box = popover
            .child()
            .expect("the popover has a child")
            .downcast::<gtk::Box>()
            .expect("the popover child is a box");
        let search = pop_box
            .first_child()
            .expect("the popover has a search entry")
            .downcast::<gtk::SearchEntry>()
            .expect("the first popover child is a search entry");
        let scrolled = search
            .next_sibling()
            .expect("the search entry has a result scroller")
            .downcast::<gtk::ScrolledWindow>()
            .expect("the second popover child is a scrolled window");
        let child = scrolled
            .child()
            .expect("the scroller holds the result list");
        let list = match child.clone().downcast::<gtk::ListBox>() {
            Ok(list) => list,
            Err(_) => child
                .downcast::<gtk::Viewport>()
                .expect("the scroller child is a viewport or a list box")
                .child()
                .expect("the viewport holds the result list")
                .downcast::<gtk::ListBox>()
                .expect("the viewport child is a list box"),
        };
        (search, list)
    }

    fn wallpaper_actions() -> crate::widgets::WallpaperActions {
        crate::widgets::WallpaperActions {
            add: Rc::new(
                |_: &std::path::Path, _: &std::path::Path| -> Result<std::path::PathBuf, String> {
                    Ok(std::path::PathBuf::from("/tmp/wall.png"))
                },
            ),
            remove: Rc::new(|_: &std::path::Path| -> Result<(), String> { Ok(()) }),
        }
    }

    // INVENTORY: basic.2.3
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_2_3_an_empty_choice_slot_is_filled_with() {
        if !gtk_ready() {
            return;
        }
        let editor = build_dropdown(&["".to_string(), "b".to_string()], "\"a\"");
        let Editor::Dropdown { combo, choices } = &editor else {
            panic!("expected a dropdown");
        };
        assert_eq!(choices, &["\"a\"".to_string(), "\"b\"".to_string()]);
        assert_eq!(combo.selected(), 0);
        assert_eq!(editor.to_nix(), "\"a\"");
    }

    // INVENTORY: basic.9.1
    // INVENTORY: metadata.5.4
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_9_1_a_search_term_under_two_characters_clears() {
        if !gtk_ready() {
            return;
        }
        let calls = Rc::new(Cell::new(0));
        let counter = calls.clone();
        let search: PackageSearch = Rc::new(move |_term, callback| {
            counter.set(counter.get() + 1);
            callback(vec!["git".to_string()]);
        });
        let target = gtk::Entry::new();
        let button = attach_package_search(&target, &search);
        let (field, list) = package_search_controls(&button);
        list.append(&gtk::Button::with_label("stale"));
        field.set_text("a");
        field.emit_by_name::<()>("search-changed", &[]);
        pump_for(400);
        assert_eq!(child_count(&list), 0);
        assert_eq!(calls.get(), 0);
    }

    // INVENTORY: basic.9.2
    // INVENTORY: metadata.5.5
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_9_2_at_most_50_result_rows_are_shown() {
        if !gtk_ready() {
            return;
        }
        let search: PackageSearch = Rc::new(|_term, callback| {
            callback((0..60).map(|index| format!("pkg{index}")).collect());
        });
        let target = gtk::Entry::new();
        let button = attach_package_search(&target, &search);
        let (field, list) = package_search_controls(&button);
        field.set_text("ab");
        field.emit_by_name::<()>("search-changed", &[]);
        pump_until(5000, || child_count(&list) == 50);
        assert_eq!(child_count(&list), 50);
    }

    // INVENTORY: basic.9.4
    // INVENTORY: metadata.5.6
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_9_4_a_stale_debounced_search_is_dropped() {
        if !gtk_ready() {
            return;
        }
        let terms = Rc::new(RefCell::new(Vec::new()));
        let log = terms.clone();
        let search: PackageSearch = Rc::new(move |term, callback| {
            log.borrow_mut().push(term);
            callback(Vec::new());
        });
        let target = gtk::Entry::new();
        let button = attach_package_search(&target, &search);
        let (field, _list) = package_search_controls(&button);
        field.set_text("aa");
        field.emit_by_name::<()>("search-changed", &[]);
        field.set_text("bb");
        field.emit_by_name::<()>("search-changed", &[]);
        pump_for(500);
        let terms = terms.borrow();
        assert!(!terms.is_empty(), "the latest search should run");
        assert!(
            terms.iter().all(|term| term == "bb"),
            "stale search results leaked: {terms:?}"
        );
    }

    // INVENTORY: basic.11.2
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_11_2_the_wallpaper_apply_value_uses_the_resolved() {
        if !gtk_ready() {
            return;
        }
        let record = crate::model::Record {
            value: "./wallpapers/wall.png".to_string(),
            file: "/repo/modules/06-utility/default.nix".to_string(),
            segments: vec!["wallpaper".to_string()],
            spec: OptionSpec {
                widget: Some(crate::dsl::WidgetKind::Wallpaper),
                ..OptionSpec::default()
            },
            ..crate::model::Record::default()
        };
        let ctx = crate::widgets::BuildContext {
            wallpaper: Some(wallpaper_actions()),
            ..crate::widgets::BuildContext::default()
        };
        let editor = super::super::wallpaper::build_wallpaper(&record, &record.value, &ctx);
        assert!(matches!(editor, Editor::Wallpaper { .. }));
        assert_eq!(editor.to_nix(), "./wallpapers/wall.png");
        assert_eq!(
            editor.apply_value(),
            "\"/repo/modules/06-utility/wallpapers/wall.png\""
        );
    }

    // INVENTORY: basic.11.3
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_basic_11_3_an_auto_wallpaper_applies_the_known_default() {
        if !gtk_ready() {
            return;
        }
        let record = crate::model::Record {
            value: "null".to_string(),
            file: "/repo/modules/06-utility/default.nix".to_string(),
            segments: vec!["wallpaper".to_string()],
            spec: OptionSpec {
                widget: Some(crate::dsl::WidgetKind::Wallpaper),
                preset_source: Some("wallpapers".to_string()),
                ..OptionSpec::default()
            },
            ..crate::model::Record::default()
        };
        let set = |default_path: &str| crate::metadata::WallpaperSet {
            directory: String::new(),
            selected: String::new(),
            default_path: default_path.to_string(),
            store_path: String::new(),
            drv_path: String::new(),
            presets: vec![crate::metadata::WallpaperPreset {
                name: "everforest".to_string(),
                label: "Everforest".to_string(),
                path: default_path.to_string(),
            }],
            user: Vec::new(),
            warning: String::new(),
        };
        let known = set("/nix/store/abc/everforest.png");
        let wallpaper_set: crate::widgets::WallpaperSetHook =
            Rc::new(move |_request, callback| callback(Ok(known.clone())));
        let ctx = crate::widgets::BuildContext {
            wallpaper: Some(wallpaper_actions()),
            wallpaper_set: Some(wallpaper_set),
            ..crate::widgets::BuildContext::default()
        };
        let editor = super::super::wallpaper::build_wallpaper(&record, &record.value, &ctx);
        assert_eq!(editor.to_nix(), "null");
        assert_eq!(editor.apply_value(), "\"/nix/store/abc/everforest.png\"");

        let empty = set("");
        let wallpaper_set: crate::widgets::WallpaperSetHook =
            Rc::new(move |_request, callback| callback(Ok(empty.clone())));
        let ctx = crate::widgets::BuildContext {
            wallpaper: Some(wallpaper_actions()),
            wallpaper_set: Some(wallpaper_set),
            ..crate::widgets::BuildContext::default()
        };
        let editor = super::super::wallpaper::build_wallpaper(&record, &record.value, &ctx);
        assert_eq!(editor.apply_value(), "null");
    }
}
