#[cfg(feature = "ojuny-widgets")]
use super::bar::{build_bar, build_dock};
use super::bar_presets::build_bar_presets;
use super::basic::{
    build_color, build_dropdown, build_entry, build_list, build_multiline, build_package_editor,
    build_raw, build_slider, build_spin, build_switch,
};
use super::context::BuildContext;
use super::context::ModuleKind;
use super::cursor_theme::build_cursor_theme;
use super::docker::build_docker;
use super::editor::Editor;
use super::facter::build_facter;
use super::file::build_file;
use super::font::build_font;
use super::grid::build_grid_configuration;
use super::icon_theme::build_icon_theme;
use super::keybinds::build_keybinds;
use super::layout::build_layout;
#[cfg(feature = "ojuny-widgets")]
use super::menu::build_menu;
use super::module_list::build_module_list;
use super::monitors::build_monitors;
use super::mounts::build_mounts;
use super::nix::unwrap_modifiers;
use super::secureboot::build_secureboot;
use super::security_status::build_security_status;
use super::server_modules::build_server_modules;
use super::style_choice::PackageBinding;
use super::submodule::{build_horizontal_submodule, build_submodule};
use super::table::build_table;
use super::theme::build_theme;
use super::users::build_users;
use super::wallpaper::build_wallpaper;
use crate::apply::ApplyRequest;
use crate::dsl::{OptionSpec, WidgetKind};
use crate::model::Record;
use crate::value;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
/// Build the appropriate control for a record. `type_str` is the nixd type when
/// it is known; the `@option widget` takes precedence, then the type, then the
/// shape of the current value.
pub fn build(record: &Record, type_str: Option<&str>, ctx: &BuildContext) -> Editor {
    let started = crate::timing::start();
    let editor = build_editor(record, type_str, ctx);
    crate::timing::report_slow(
        &format!("widget {}", full_path(record, ctx)),
        started,
        std::time::Duration::from_millis(20),
    );
    if record.spec.readonly {
        editor.root().set_sensitive(false);
    }
    connect_apply(record, &editor, ctx);
    editor
}

/// The record's path, prefixed with the path of the option that holds it, so
/// a nested option reports its full path.
pub(crate) fn full_path(record: &Record, ctx: &BuildContext) -> String {
    if ctx.path_prefix.is_empty() {
        record.path()
    } else {
        format!("{}.{}", ctx.path_prefix, record.path())
    }
}

/// Wire an option's apply command: every change runs the command with the
/// option's new value. The editor is cloned as a snapshot, which shares the
/// widgets, so the snapshot reads the value the user just entered.
fn connect_apply(record: &Record, editor: &Editor, ctx: &BuildContext) {
    let Some(command) = record.spec.apply_command.clone() else {
        return;
    };
    let Some(hook) = ctx.apply.clone() else {
        return;
    };
    if matches!(
        editor,
        Editor::Submodule { .. } | Editor::HorizontalSubmodule { .. }
    ) {
        return;
    }
    let snapshot = editor.clone();
    let path = full_path(record, ctx);
    let update: Rc<dyn Fn()> = Rc::new(move || {
        if snapshot.apply_error().is_some() {
            return;
        }
        hook(ApplyRequest {
            path: path.clone(),
            command: command.clone(),
            value: snapshot.apply_value(),
        });
    });
    editor.connect_changed(&update);
}

/// Build the control for a record.
fn build_editor(record: &Record, type_str: Option<&str>, ctx: &BuildContext) -> Editor {
    let spec = &record.spec;
    let value_text = unwrap_modifiers(&record.value);
    let value_text = value_text.as_str();
    match choose_widget(record, type_str) {
        WidgetKind::Switch => Editor::Switch(build_switch(value_text)),
        WidgetKind::Dropdown | WidgetKind::Radio => {
            let choices = resolve_choices(spec, type_str);
            build_dropdown(&choices, value_text)
        }
        WidgetKind::Layout => {
            let choices = resolve_choices(spec, type_str);
            build_layout(value_text, &choices)
        }
        WidgetKind::BarPresets => {
            let choices = resolve_choices(spec, type_str);
            build_bar_presets(value_text, &choices)
        }
        WidgetKind::Spin => build_spin(spec, value_text),
        WidgetKind::Slider => Editor::Slider(build_slider(spec, value_text)),
        WidgetKind::Text => Editor::Text(build_entry(value_text, spec, false)),
        WidgetKind::Multiline => {
            let (view, root) = build_multiline(value_text, spec);
            Editor::Multiline { view, root }
        }
        WidgetKind::Path => Editor::Path(build_entry(value_text, spec, false)),
        WidgetKind::Package => build_package_editor(value_text, spec, ctx.search.as_ref()),
        WidgetKind::Packages => build_list(value_text, true, ctx.search.as_ref(), true),
        WidgetKind::List => build_list(
            value_text,
            false,
            None,
            spec.item_type.as_deref() == Some("string"),
        ),
        WidgetKind::NixosModules => {
            build_module_list(value_text, ModuleKind::Nixos, &ctx.nixos_modules, record)
        }
        WidgetKind::HmModules => {
            build_module_list(value_text, ModuleKind::Home, &ctx.hm_modules, record)
        }
        WidgetKind::Color => Editor::Color(build_color(value_text)),
        WidgetKind::Submodule => build_submodule(record, type_str, ctx),
        WidgetKind::HorizontalSubmodule => build_horizontal_submodule(record, type_str, ctx),
        WidgetKind::GridConfiguration => build_grid_configuration(record, ctx),
        WidgetKind::TableAttrset => build_table(record, ctx, false),
        WidgetKind::TableList => build_table(record, ctx, true),
        WidgetKind::Theme => build_theme(value_text),
        WidgetKind::Font => build_font(value_text, spec, package_binding(record, ctx)),
        WidgetKind::IconTheme => build_icon_theme(value_text, spec, package_binding(record, ctx)),
        WidgetKind::CursorTheme => {
            build_cursor_theme(value_text, spec, package_binding(record, ctx))
        }
        WidgetKind::Wallpaper => build_wallpaper(record, value_text, ctx),
        WidgetKind::File => build_file(record, value_text, ctx),
        WidgetKind::Keybinds => build_keybinds(record),
        WidgetKind::Monitors => build_monitors(record),
        #[cfg(feature = "ojuny-widgets")]
        WidgetKind::Menu => build_menu(record, ctx),
        #[cfg(feature = "ojuny-widgets")]
        WidgetKind::Plugins => crate::plugin_list::build(record, ctx),
        #[cfg(feature = "ojuny-widgets")]
        WidgetKind::Bar => build_bar(record, ctx),
        #[cfg(feature = "ojuny-widgets")]
        WidgetKind::Dock => build_dock(record, ctx),
        #[cfg(not(feature = "ojuny-widgets"))]
        WidgetKind::Menu | WidgetKind::Plugins | WidgetKind::Bar | WidgetKind::Dock => {
            let (view, root) = build_raw(value_text, spec);
            Editor::Raw { view, root }
        }
        WidgetKind::Users => build_users(record, ctx),
        WidgetKind::Facter => build_facter(record, type_str, ctx),
        WidgetKind::Docker => build_docker(record),
        WidgetKind::Mounts => build_mounts(record, ctx),
        WidgetKind::ServerModules => build_server_modules(record, ctx),
        WidgetKind::SecureBoot => build_secureboot(record, ctx),
        WidgetKind::SecurityStatus => build_security_status(record, ctx),
        WidgetKind::Raw => {
            let (view, root) = build_raw(value_text, spec);
            Editor::Raw { view, root }
        }
    }
}

fn package_binding(record: &Record, ctx: &BuildContext) -> Option<PackageBinding> {
    let path = record.spec.package_option.as_deref()?.trim();
    let package = ctx.records.get(path)?;
    Some(PackageBinding {
        record: package.clone(),
        value: Rc::new(RefCell::new(
            unwrap_modifiers(&package.value).trim().to_string(),
        )),
    })
}

/// Whether a record is annotated as a single package or a package list.
#[allow(dead_code)]
pub fn is_package(record: &Record) -> bool {
    matches!(
        record.spec.widget,
        Some(WidgetKind::Package) | Some(WidgetKind::Packages)
    )
}

pub(crate) fn choose_widget(record: &Record, type_str: Option<&str>) -> WidgetKind {
    let spec = &record.spec;
    let value_text = &record.value;
    if let Some(widget) = spec.widget {
        if widget == WidgetKind::Spin && spec.min.is_some() && spec.max.is_some() && spec.horizontal
        {
            return WidgetKind::Slider;
        }
        if matches!(widget, WidgetKind::List | WidgetKind::Packages)
            && value::list_items(value_text).is_none()
        {
            return WidgetKind::Raw;
        }
        return widget;
    }
    if let Some(widget) = import_widget_kind(record) {
        return widget;
    }
    if let Some(widget) = type_str.and_then(widget_from_type) {
        return widget;
    }
    widget_from_kind(value::classify(value_text))
}

/// A top-level `imports` list becomes a dedicated module-import control: NixOS
/// modules for a `modules.nixos.*` origin, home-manager modules for
/// `modules.homeManager.*`.
pub(crate) fn import_widget_kind(record: &Record) -> Option<WidgetKind> {
    if record.segments.len() != 1 || record.segments[0] != "imports" {
        return None;
    }
    if record.origin.starts_with("modules.nixos.") {
        Some(WidgetKind::NixosModules)
    } else if record.origin.starts_with("modules.homeManager.") {
        Some(WidgetKind::HmModules)
    } else {
        None
    }
}

pub(crate) fn widget_from_type(type_str: &str) -> Option<WidgetKind> {
    let t = type_str.to_lowercase();
    if t.contains("one of") {
        Some(WidgetKind::Dropdown)
    } else if t.contains("list") && t.contains("package") {
        Some(WidgetKind::Packages)
    } else if t.contains("list") {
        Some(WidgetKind::List)
    } else if t.contains("package") {
        Some(WidgetKind::Package)
    } else if t.contains("path") {
        Some(WidgetKind::Path)
    } else if t.contains("bool") {
        Some(WidgetKind::Switch)
    } else if t.contains("float") || t.contains("number") || t.contains("int") {
        Some(WidgetKind::Spin)
    } else if t.contains("submodule") || t.contains("attribute set") || t.contains("attrs") {
        Some(WidgetKind::Submodule)
    } else if t.contains("string") {
        Some(WidgetKind::Text)
    } else {
        None
    }
}

pub(crate) fn widget_from_kind(kind: value::ValueKind) -> WidgetKind {
    match kind {
        value::ValueKind::Bool => WidgetKind::Switch,
        value::ValueKind::Int | value::ValueKind::Float => WidgetKind::Spin,
        value::ValueKind::String => WidgetKind::Text,
        value::ValueKind::List => WidgetKind::List,
        value::ValueKind::AttrSet => WidgetKind::Submodule,
        _ => WidgetKind::Raw,
    }
}

pub(crate) fn resolve_choices(spec: &OptionSpec, type_str: Option<&str>) -> Vec<String> {
    if let Some(choices) = &spec.choices {
        return choices.clone();
    }
    type_str.and_then(enum_choices).unwrap_or_default()
}

/// Pull the quoted members out of a `one of "a", "b"` type clause.
pub(crate) fn enum_choices(type_str: &str) -> Option<Vec<String>> {
    let lower = type_str.to_lowercase();
    let index = lower.find("one of")?;
    let mut out = Vec::new();
    let mut chars = type_str[index..].chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut item = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                item.push(c);
            }
            out.push(item);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_a_package_option_from_the_page_records() {
        let mut package = Record::default();
        package.value = "pkgs.dejavu_fonts".to_string();
        let mut record = Record::default();
        record.spec.package_option = Some("stylix.fonts.monospace.package".to_string());
        let mut ctx = BuildContext::default();
        ctx.records = Rc::new(std::collections::HashMap::from([(
            "stylix.fonts.monospace.package".to_string(),
            package,
        )]));
        let binding = package_binding(&record, &ctx).unwrap();
        assert_eq!(binding.value.borrow().as_str(), "pkgs.dejavu_fonts");
    }

    #[test]
    // INVENTORY: dispatch.6.2
    fn parses_enum_choices_from_type() {
        assert_eq!(
            enum_choices("one of \"a\", \"b\", \"c\""),
            Some(vec!["a".into(), "b".into(), "c".into()])
        );
        assert_eq!(enum_choices("list of string"), None);
    }
    #[test]
    // INVENTORY: dispatch.5.3
    // INVENTORY: dispatch.5.4
    // INVENTORY: dispatch.5.5
    // INVENTORY: dispatch.5.6
    // INVENTORY: dispatch.5.10
    fn type_mapping_covers_common_kinds() {
        assert_eq!(widget_from_type("boolean"), Some(WidgetKind::Switch));
        assert_eq!(
            widget_from_type("list of package"),
            Some(WidgetKind::Packages)
        );
        assert_eq!(widget_from_type("path"), Some(WidgetKind::Path));
        assert_eq!(widget_from_type("list of string"), Some(WidgetKind::List));
        assert_eq!(widget_from_type("freeform"), None);
    }
    #[test]
    // INVENTORY: dispatch.1.3
    // INVENTORY: dispatch.3.1
    // INVENTORY: dispatch.3.3
    fn list_over_non_list_value_falls_back_to_raw() {
        let mut record = Record {
            value: "builtins.attrValues self.modules.homeManager".to_string(),
            segments: vec!["home-manager".to_string(), "sharedModules".to_string()],
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::List);
        assert_eq!(choose_widget(&record, None), WidgetKind::Raw);

        record.value = "[ git vim ]".to_string();
        assert_eq!(choose_widget(&record, None), WidgetKind::List);
    }
    #[test]
    // INVENTORY: dispatch.2.1
    // INVENTORY: dispatch.2.2
    fn bounded_spin_promotes_to_slider_only_when_horizontal() {
        let mut record = Record {
            value: "16".to_string(),
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::Spin);
        record.spec.min = Some(16.0);
        record.spec.max = Some(96.0);
        assert_eq!(choose_widget(&record, None), WidgetKind::Spin);

        record.spec.horizontal = true;
        assert_eq!(choose_widget(&record, None), WidgetKind::Slider);
    }
    #[test]
    // INVENTORY: dispatch.1.4
    // INVENTORY: dispatch.4.1
    // INVENTORY: dispatch.4.2
    // INVENTORY: dispatch.4.3
    // INVENTORY: dispatch.4.4
    fn maps_imports_to_module_widgets() {
        let mut record = Record {
            segments: vec!["imports".to_string()],
            origin: "modules.nixos.audio".to_string(),
            ..Record::default()
        };
        assert_eq!(import_widget_kind(&record), Some(WidgetKind::NixosModules));

        record.origin = "modules.homeManager.desktop".to_string();
        assert_eq!(import_widget_kind(&record), Some(WidgetKind::HmModules));

        record.origin = String::new();
        assert_eq!(import_widget_kind(&record), None);

        record.origin = "modules.nixos.audio".to_string();
        record.segments = vec!["services".to_string(), "imports".to_string()];
        assert_eq!(import_widget_kind(&record), None);
    }
    #[test]
    fn parses_bespoke_widget_names() {
        assert_eq!(WidgetKind::parse("keybinds"), Some(WidgetKind::Keybinds));
        assert_eq!(WidgetKind::parse("monitors"), Some(WidgetKind::Monitors));
        assert_eq!(WidgetKind::parse("layout"), Some(WidgetKind::Layout));
        assert_eq!(
            WidgetKind::parse("bar-presets"),
            Some(WidgetKind::BarPresets)
        );
        assert_eq!(WidgetKind::parse("theme"), Some(WidgetKind::Theme));
        assert_eq!(WidgetKind::parse("wallpaper"), Some(WidgetKind::Wallpaper));
        assert_eq!(WidgetKind::parse("file"), Some(WidgetKind::File));
        assert_eq!(WidgetKind::parse("menu"), Some(WidgetKind::Menu));
        assert_eq!(WidgetKind::parse("plugins"), Some(WidgetKind::Plugins));
        assert_eq!(WidgetKind::parse("bar"), Some(WidgetKind::Bar));
        assert_eq!(WidgetKind::parse("dock"), Some(WidgetKind::Dock));
        assert_eq!(WidgetKind::parse("facter"), Some(WidgetKind::Facter));
        assert_eq!(WidgetKind::parse("docker"), Some(WidgetKind::Docker));
        assert_eq!(WidgetKind::parse("mounts"), Some(WidgetKind::Mounts));
        assert_eq!(WidgetKind::parse("font"), Some(WidgetKind::Font));
        assert_eq!(WidgetKind::parse("icon-theme"), Some(WidgetKind::IconTheme));
        assert_eq!(
            WidgetKind::parse("cursor-theme"),
            Some(WidgetKind::CursorTheme)
        );
        assert_eq!(
            WidgetKind::parse("secureboot"),
            Some(WidgetKind::SecureBoot)
        );
        assert_eq!(
            WidgetKind::parse("secure-boot"),
            Some(WidgetKind::SecureBoot)
        );
        assert_eq!(
            WidgetKind::parse("server-modules"),
            Some(WidgetKind::ServerModules)
        );
        assert_eq!(
            WidgetKind::parse("security-status"),
            Some(WidgetKind::SecurityStatus)
        );
        assert_eq!(
            WidgetKind::parse("securitystatus"),
            Some(WidgetKind::SecurityStatus)
        );
        assert_eq!(WidgetKind::parse("nope"), None);
    }

    #[test]
    fn security_status_annotation_selects_the_security_status_widget() {
        let mut record = Record {
            value: "\"\"".to_string(),
            segments: vec![
                "ojuny".to_string(),
                "security".to_string(),
                "status".to_string(),
            ],
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::SecurityStatus);
        assert_eq!(
            choose_widget(&record, Some("string")),
            WidgetKind::SecurityStatus
        );
    }

    // INVENTORY: dispatch.1.1
    #[test]
    fn t_dispatch_1_1_an_explicit_option_widget_wins_over_the() {
        let mut record = Record {
            value: "[ 1 2 ]".to_string(),
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::Switch);
        assert_eq!(
            choose_widget(&record, Some("list of string")),
            WidgetKind::Switch
        );
    }

    // INVENTORY: dispatch.1.5
    #[test]
    fn t_dispatch_1_5_a_nixd_type_is_used_when_no() {
        let record = Record {
            value: "true".to_string(),
            ..Record::default()
        };
        assert_eq!(
            choose_widget(&record, Some("list of string")),
            WidgetKind::List
        );
    }

    // INVENTORY: dispatch.1.6
    #[test]
    fn t_dispatch_1_6_the_value_shape_is_used_when_neither() {
        let list = Record {
            value: "[ a b ]".to_string(),
            ..Record::default()
        };
        assert_eq!(choose_widget(&list, None), WidgetKind::List);
        let boolean = Record {
            value: "true".to_string(),
            ..Record::default()
        };
        assert_eq!(choose_widget(&boolean, None), WidgetKind::Switch);
    }

    // INVENTORY: dispatch.2.3
    #[test]
    fn t_dispatch_2_3_a_spin_with_only_a_minimum_or() {
        let mut record = Record {
            value: "1".to_string(),
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::Spin);
        record.spec.horizontal = true;
        record.spec.min = Some(1.0);
        assert_eq!(choose_widget(&record, None), WidgetKind::Spin);
        record.spec.min = None;
        record.spec.max = Some(10.0);
        assert_eq!(choose_widget(&record, None), WidgetKind::Spin);
    }

    // INVENTORY: dispatch.3.2
    #[test]
    fn t_dispatch_3_2_a_packages_widget_over_a_non_list() {
        let mut record = Record {
            value: "\"x\"".to_string(),
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::Packages);
        assert_eq!(choose_widget(&record, None), WidgetKind::Raw);
    }

    fn gtk_ready() -> bool {
        gtk::is_initialized() || gtk::init().is_ok()
    }

    // INVENTORY: dispatch.5.1
    #[test]
    fn t_dispatch_5_1_a_type_containing_one_of_maps_to() {
        assert_eq!(
            widget_from_type("one of \"a\", \"b\""),
            Some(WidgetKind::Dropdown)
        );
    }

    // INVENTORY: dispatch.5.2
    #[test]
    fn t_dispatch_5_2_a_type_with_list_and_package_maps() {
        assert_eq!(
            widget_from_type("list of package"),
            Some(WidgetKind::Packages)
        );
    }

    // INVENTORY: dispatch.5.7
    #[test]
    fn t_dispatch_5_7_a_type_with_float_number_or_int() {
        assert_eq!(widget_from_type("float"), Some(WidgetKind::Spin));
        assert_eq!(widget_from_type("number"), Some(WidgetKind::Spin));
        assert_eq!(widget_from_type("int"), Some(WidgetKind::Spin));
    }

    // INVENTORY: dispatch.5.8
    #[test]
    fn t_dispatch_5_8_a_type_with_submodule_attribute_set_or() {
        for kind in ["submodule", "attribute set", "attrs"] {
            assert_eq!(widget_from_type(kind), Some(WidgetKind::Submodule));
        }
    }

    // INVENTORY: dispatch.5.9
    #[test]
    fn t_dispatch_5_9_a_type_with_string_maps_to_text() {
        assert_eq!(widget_from_type("string"), Some(WidgetKind::Text));
    }

    // INVENTORY: dispatch.5.11
    #[test]
    fn t_dispatch_5_11_a_nullor_type_without_a_dedicated_branch() {
        assert_eq!(widget_from_type("null or int"), Some(WidgetKind::Spin));
        assert_eq!(widget_from_type("null or string"), Some(WidgetKind::Text));
    }

    // INVENTORY: dispatch.6.1
    #[test]
    fn t_dispatch_6_1_explicit_choices_are_used_first() {
        let spec = OptionSpec {
            choices: Some(vec!["explicit".into(), "value".into()]),
            ..OptionSpec::default()
        };
        assert_eq!(
            resolve_choices(&spec, Some("one of \"a\", \"b\"")),
            vec!["explicit".to_string(), "value".to_string()]
        );
    }

    // INVENTORY: dispatch.6.3
    #[test]
    fn t_dispatch_6_3_with_neither_source_the_choice_list_is() {
        assert!(resolve_choices(&OptionSpec::default(), None).is_empty());
        assert!(resolve_choices(&OptionSpec::default(), Some("list of string")).is_empty());
    }

    // INVENTORY: dispatch.6.4
    #[test]
    fn t_dispatch_6_4_members_are_read_in_source_order_from() {
        assert_eq!(
            enum_choices("one of \"third\", \"first\", \"second\""),
            Some(vec!["third".into(), "first".into(), "second".into()])
        );
    }

    // INVENTORY: dispatch.6.5
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_dispatch_6_5_a_dropdown_keeps_the_current_value_as() {
        if !gtk_ready() {
            return;
        }
        let editor = build_dropdown(&["a".into(), "b".into()], "\"c\"");
        let Editor::Dropdown { combo, choices } = &editor else {
            panic!("expected a dropdown");
        };
        assert_eq!(choices.last().map(String::as_str), Some("\"c\""));
        assert_eq!(combo.selected(), 2);
        assert_eq!(editor.to_nix(), "\"c\"");
    }

    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn layout_and_bar_preset_widgets_keep_dropdown_serialization() {
        if !gtk_ready() {
            return;
        }
        let layout_choices = vec!["tile".to_string(), "dwindle".to_string()];
        let layout = build_layout("\"dwindle\"", &layout_choices);
        assert!(matches!(layout, Editor::PreviewDropdown { .. }));
        assert_eq!(layout.to_nix(), "\"dwindle\"");
        assert!(layout.unchanged("\"dwindle\""));

        let preset_choices = vec!["default".to_string(), "custom".to_string()];
        let preset = build_bar_presets("\"custom\"", &preset_choices);
        assert!(matches!(preset, Editor::PreviewDropdown { .. }));
        assert_eq!(preset.to_nix(), "\"custom\"");
        assert!(preset.unchanged("\"custom\""));
    }

    // INVENTORY: dispatch.6.6
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_dispatch_6_6_a_quoted_dropdown_keeps_numeric_choices_quoted() {
        if !gtk_ready() {
            return;
        }
        let editor =
            crate::widgets::basic::build_dropdown_quoted(&["normal".into(), "90".into()], "\"90\"");
        assert_eq!(editor.to_nix(), "\"90\"");
    }

    // INVENTORY: dispatch.1.7
    // INVENTORY: dispatch.7.1
    // INVENTORY: dispatch.7.3
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_dispatch_7_1_a_readonly_switch_renders_disabled() {
        if !gtk_ready() {
            return;
        }
        let mut record = Record {
            value: "true".to_string(),
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::Switch);
        record.spec.readonly = true;
        let editor = build(&record, None, &BuildContext::default());
        assert!(!editor.root().is_sensitive());
        assert!(editor.to_nix() == "true");
    }

    // INVENTORY: dispatch.7.2
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_dispatch_7_2_a_readonly_text_entry_renders_disabled() {
        if !gtk_ready() {
            return;
        }
        let mut record = Record {
            value: "\"value\"".to_string(),
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::Text);
        record.spec.readonly = true;
        let editor = build(&record, None, &BuildContext::default());
        assert!(!editor.root().is_sensitive());
        assert_eq!(editor.to_nix(), "\"value\"");
        let Editor::Text(entry) = &editor else {
            panic!("expected a text entry");
        };
        assert_eq!(entry.text(), "value");
    }

    // INVENTORY: dispatch.3.4
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_dispatch_3_4_the_raw_fallback_shows_the_value_text() {
        if !gtk_ready() {
            return;
        }
        let mut record = Record {
            value: "\"x\"".to_string(),
            ..Record::default()
        };
        record.spec.widget = Some(WidgetKind::List);
        let editor = build(&record, None, &BuildContext::default());
        let Editor::Raw { view, .. } = &editor else {
            panic!("expected the raw editor");
        };
        let buffer = view.buffer();
        assert_eq!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
            "\"x\""
        );
    }

    // INVENTORY: dispatch.8.1
    // INVENTORY: dispatch.8.3
    // INVENTORY: dispatch.8.4
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_dispatch_8_1_a_change_runs_the_apply_command_with() {
        if !gtk_ready() {
            return;
        }
        let requests = Rc::new(RefCell::new(Vec::new()));
        let captured = requests.clone();
        let ctx = BuildContext {
            apply: Some(Rc::new(move |request| captured.borrow_mut().push(request))),
            path_prefix: "services.foo".to_string(),
            ..BuildContext::default()
        };
        let record = Record {
            value: "false".to_string(),
            segments: vec!["enable".to_string()],
            spec: OptionSpec {
                apply_command: Some("systemctl restart foo".to_string()),
                ..OptionSpec::default()
            },
            ..Record::default()
        };
        let switch = gtk::Switch::new();
        let editor = Editor::Switch(switch.clone());
        connect_apply(&record, &editor, &ctx);
        switch.set_active(true);
        let requests = requests.borrow();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "services.foo.enable");
        assert_eq!(requests[0].command, "systemctl restart foo");
        assert_eq!(requests[0].value, "true");
    }

    // INVENTORY: dispatch.8.5
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_dispatch_8_5_a_record_without_an_apply_command_wires() {
        if !gtk_ready() {
            return;
        }
        let requests = Rc::new(RefCell::new(Vec::new()));
        let captured = requests.clone();
        let ctx = BuildContext {
            apply: Some(Rc::new(move |request| captured.borrow_mut().push(request))),
            ..BuildContext::default()
        };
        let record = Record {
            value: "false".to_string(),
            ..Record::default()
        };
        let switch = gtk::Switch::new();
        connect_apply(&record, &Editor::Switch(switch.clone()), &ctx);
        switch.set_active(true);
        assert!(requests.borrow().is_empty());
    }

    // INVENTORY: dispatch.8.2
    #[gtk::test]
    #[ignore = "needs a display; run with --ignored --test-threads=1"]
    fn t_dispatch_8_2_a_submodule_control_does_not_wire_an() {
        if !gtk_ready() {
            return;
        }
        let requests = Rc::new(RefCell::new(Vec::new()));
        let captured = requests.clone();
        let ctx = BuildContext {
            apply: Some(Rc::new(move |request| captured.borrow_mut().push(request))),
            ..BuildContext::default()
        };
        let record = Record {
            value: "{ }".to_string(),
            segments: vec!["sub".to_string()],
            spec: OptionSpec {
                apply_command: Some("systemctl restart foo".to_string()),
                ..OptionSpec::default()
            },
            ..Record::default()
        };
        let child_switch = gtk::Switch::new();
        let child_record = Record {
            value: "false".to_string(),
            segments: vec!["enable".to_string()],
            ..Record::default()
        };
        let submodule = Editor::Submodule {
            root: gtk::Box::new(gtk::Orientation::Vertical, 6),
            children: vec![(child_record, Editor::Switch(child_switch.clone()))],
        };
        connect_apply(&record, &submodule, &ctx);
        child_switch.set_active(true);
        assert!(requests.borrow().is_empty());

        let horizontal_switch = gtk::Switch::new();
        let horizontal = Editor::HorizontalSubmodule {
            root: gtk::Box::new(gtk::Orientation::Vertical, 6),
            children: vec![(Record::default(), Editor::Switch(horizontal_switch.clone()))],
        };
        connect_apply(&record, &horizontal, &ctx);
        horizontal_switch.set_active(true);
        assert!(requests.borrow().is_empty());
    }

    // INVENTORY: dispatch.1.8
    #[test]
    fn t_dispatch_1_8_a_widget_build_over_20_ms_is() {
        let mut lines = Vec::new();
        let threshold = std::time::Duration::from_millis(20);
        crate::timing::report_slow_to(
            "widget services.foo.enable",
            std::time::Duration::from_millis(25),
            threshold,
            &mut |line| lines.push(line.to_string()),
        );
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("widget services.foo.enable"), "{lines:?}");
        assert!(lines[0].starts_with("[nsg-timing]"), "{lines:?}");

        crate::timing::report_slow_to(
            "widget fast",
            std::time::Duration::from_millis(10),
            threshold,
            &mut |line| lines.push(line.to_string()),
        );
        assert_eq!(lines.len(), 1, "a build under 20 ms must stay quiet");
    }
}
