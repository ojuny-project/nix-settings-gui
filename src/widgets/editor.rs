#[cfg(feature = "ojuny-widgets")]
use super::bar::{bar_nix, dock_nix};
use super::context::ChangeHook;
use super::docker::{docker_nix, docker_unchanged, DockerRow};
use super::grid::{grid_nix, grid_unchanged, GridLayoutState};
use super::keybinds::{connect_keybind_row, keybind_rows_unchanged, keybinds_nix, KeybindRow};
#[cfg(feature = "ojuny-widgets")]
use super::menu::{connect_menu_row, menu_rows_nix, menu_rows_unchanged, MenuRow};
use super::monitors::{connect_monitor_row, monitor_row_unchanged, monitors_nix, MonitorRow};
use super::mounts::{mounts_nix, mounts_unchanged, mounts_validation_error};
use super::nix::{
    canonical_list, canonical_module_list, entry_text, expr_literal, number_literal, package_items,
    package_literal, parse_string_literal, path_literal, quote, serialize_modules, string_literal,
    truthy, unwrap_modifiers,
};
use super::style_choice::StyleChoice;
use super::table::{connect_table_row, table_nix, TableRow};
#[cfg(feature = "ojuny-widgets")]
use super::tile_list::WidgetTileList;
#[cfg(feature = "ojuny-widgets")]
use super::tile_nix::tiles_unchanged;
use super::users::{self, UserRow};
use crate::edit::PendingEdit;
use crate::model::Record;
use crate::mounts::MountRow;
use crate::value;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
/// The editing control backing one option. Each variant knows how to render
/// its current state back to Nix and whether it still holds the original value.
#[derive(Clone)]
#[allow(private_interfaces)]
pub enum Editor {
    Switch(gtk::Switch),
    Dropdown {
        combo: gtk::DropDown,
        choices: Vec<String>,
    },
    PreviewDropdown {
        root: gtk::Box,
        combo: gtk::DropDown,
        choices: Vec<String>,
    },
    Spin {
        root: gtk::Box,
        spin: gtk::SpinButton,
    },
    Slider(gtk::Scale),
    Text(gtk::Entry),
    Multiline {
        view: gtk::TextView,
        root: gtk::ScrolledWindow,
    },
    Path(gtk::Entry),
    Package {
        root: gtk::Box,
        entry: gtk::Entry,
    },
    List {
        root: gtk::Box,
        entries: Rc<RefCell<Vec<gtk::Entry>>>,
        packages: bool,
        string_items: bool,
    },
    ModuleList {
        root: gtk::Box,
        entries: Rc<RefCell<Vec<gtk::Entry>>>,
        prefix: String,
    },
    Color(gtk::ColorDialogButton),
    Submodule {
        root: gtk::Box,
        children: Vec<(Record, Editor)>,
    },
    HorizontalSubmodule {
        root: gtk::Box,
        children: Vec<(Record, Editor)>,
    },
    Table {
        root: gtk::Box,
        rows: Rc<RefCell<Vec<TableRow>>>,
        list: bool,
        key_editable: bool,
        columns: Vec<String>,
        on_change: ChangeHook,
    },
    Theme {
        root: gtk::Box,
        current: Rc<RefCell<String>>,
        list: gtk::ListBox,
        entry: Option<gtk::Entry>,
    },
    StyleChoice {
        root: gtk::Box,
        choice: Rc<StyleChoice>,
    },
    Wallpaper {
        root: gtk::Box,
        ui: Rc<RefCell<super::wallpaper::WallpaperUi>>,
        on_change: ChangeHook,
    },
    File {
        root: gtk::Box,
        ui: Rc<RefCell<super::file::FileUi>>,
        on_change: ChangeHook,
    },
    Icon {
        root: gtk::Box,
        ui: Rc<RefCell<super::icon::IconUi>>,
        on_change: ChangeHook,
    },
    Keybinds {
        root: gtk::Box,
        rows: Rc<RefCell<Vec<KeybindRow>>>,
        on_change: ChangeHook,
        list: bool,
    },
    Monitors {
        root: gtk::Box,
        rows: Rc<RefCell<Vec<MonitorRow>>>,
        on_change: ChangeHook,
        error: Option<String>,
        original: String,
    },
    #[cfg(feature = "ojuny-widgets")]
    Menu {
        root: gtk::Box,
        rows: Rc<RefCell<Vec<MenuRow>>>,
        on_change: ChangeHook,
    },
    #[cfg(feature = "ojuny-widgets")]
    Plugins {
        list: crate::plugin_list::PluginList,
    },
    #[cfg(feature = "ojuny-widgets")]
    Bar {
        root: gtk::Box,
        left: WidgetTileList,
        right: WidgetTileList,
        center: WidgetTileList,
        left_present: bool,
        right_present: bool,
        center_present: bool,
        extras: Vec<(Record, Editor)>,
        on_change: ChangeHook,
    },
    #[cfg(feature = "ojuny-widgets")]
    Dock {
        root: gtk::Box,
        widgets: WidgetTileList,
        widgets_present: bool,
        extras: Vec<(Record, Editor)>,
        on_change: ChangeHook,
    },
    Grid {
        root: gtk::Box,
        state: Rc<GridLayoutState>,
    },
    Users {
        root: gtk::Box,
        rows: Rc<RefCell<Vec<UserRow>>>,
        on_change: ChangeHook,
        orig_count: usize,
        home_manager: bool,
        home: Option<users::HomeUsers>,
    },
    Facter {
        root: gtk::Box,
        combo: gtk::DropDown,
        choices: Vec<String>,
    },
    Docker {
        root: gtk::Box,
        rows: Rc<RefCell<Vec<DockerRow>>>,
        on_change: ChangeHook,
        orig_count: usize,
    },
    Mounts {
        root: gtk::Box,
        rows: Rc<RefCell<Vec<MountRow>>>,
        orig: Rc<RefCell<Vec<MountRow>>>,
        on_change: ChangeHook,
    },
    ServerModules {
        root: gtk::Box,
        state: Rc<RefCell<super::server_modules::ServerModulesState>>,
    },
    SecureBoot {
        root: gtk::Box,
        toggle: gtk::Switch,
        keys_present: Rc<Cell<Option<bool>>>,
    },
    SecurityStatus {
        root: gtk::Box,
        original: String,
    },
    #[cfg(feature = "ojuny-widgets")]
    SysmonConfig {
        ui: Rc<super::sysmon::SysmonUi>,
        original: String,
    },
    Raw {
        view: gtk::TextView,
        root: gtk::ScrolledWindow,
    },
}

impl Editor {
    pub fn root(&self) -> gtk::Widget {
        match self {
            Editor::Switch(w) => w.clone().upcast(),
            Editor::Dropdown { combo, .. } => combo.clone().upcast(),
            Editor::PreviewDropdown { root, .. } => root.clone().upcast(),
            Editor::Spin { root, .. } => root.clone().upcast(),
            Editor::Slider(w) => w.clone().upcast(),
            Editor::Text(w) => w.clone().upcast(),
            Editor::Multiline { root, .. } => root.clone().upcast(),
            Editor::Path(w) => w.clone().upcast(),
            Editor::Package { root, .. } => root.clone().upcast(),
            Editor::List { root, .. } => root.clone().upcast(),
            Editor::ModuleList { root, .. } => root.clone().upcast(),
            Editor::Color(w) => w.clone().upcast(),
            Editor::Submodule { root, .. } => root.clone().upcast(),
            Editor::HorizontalSubmodule { root, .. } => root.clone().upcast(),
            Editor::Table { root, .. } => root.clone().upcast(),
            Editor::Theme { root, .. } => root.clone().upcast(),
            Editor::StyleChoice { root, .. } => root.clone().upcast(),
            Editor::Wallpaper { root, .. } => root.clone().upcast(),
            Editor::File { root, .. } => root.clone().upcast(),
            Editor::Icon { root, .. } => root.clone().upcast(),
            Editor::Keybinds { root, .. } => root.clone().upcast(),
            Editor::Monitors { root, .. } => root.clone().upcast(),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Menu { root, .. } => root.clone().upcast(),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Plugins { list, .. } => list.root(),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Bar { root, .. } => root.clone().upcast(),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Dock { root, .. } => root.clone().upcast(),
            Editor::Grid { root, .. } => root.clone().upcast(),
            Editor::Users { root, .. } => root.clone().upcast(),
            Editor::Facter { root, .. } => root.clone().upcast(),
            Editor::Docker { root, .. } => root.clone().upcast(),
            Editor::Mounts { root, .. } => root.clone().upcast(),
            Editor::ServerModules { root, .. } => root.clone().upcast(),
            Editor::SecureBoot { root, .. } => root.clone().upcast(),
            Editor::SecurityStatus { root, .. } => root.clone().upcast(),
            #[cfg(feature = "ojuny-widgets")]
            Editor::SysmonConfig { ui, .. } => ui.root(),
            Editor::Raw { root, .. } => root.clone().upcast(),
        }
    }

    /// Render the editor's current state back to Nix source.
    pub fn to_nix(&self) -> String {
        match self {
            Editor::Switch(w) => if w.is_active() { "true" } else { "false" }.to_string(),
            Editor::Dropdown { combo, choices } => choices
                .get(combo.selected() as usize)
                .cloned()
                .unwrap_or_else(|| quote("")),
            Editor::PreviewDropdown {
                combo, choices, ..
            } => choices
                .get(combo.selected() as usize)
                .cloned()
                .unwrap_or_else(|| quote("")),
            Editor::Spin { spin, .. } => number_literal(spin.value(), spin.digits()),
            Editor::Slider(w) => number_literal(w.value(), w.digits() as u32),
            Editor::Text(w) => string_literal(&w.text()),
            Editor::Multiline { view, .. } => {
                let buffer = view.buffer();
                string_literal(&buffer.text(&buffer.start_iter(), &buffer.end_iter(), false))
            }
            Editor::Path(w) => path_literal(&w.text()),
            Editor::Package { entry, .. } => package_literal(&entry.text()),
            Editor::List {
                entries,
                packages,
                string_items,
                ..
            } => {
                let raw: Vec<String> = entries
                    .borrow()
                    .iter()
                    .map(|e| e.text().to_string())
                    .collect();
                if *packages {
                    package_items(&raw)
                } else {
                    serialize_list_items(&raw, *string_items)
                }
            }
            Editor::ModuleList {
                entries, prefix, ..
            } => {
                let names: Vec<String> = entries
                    .borrow()
                    .iter()
                    .map(|e| e.text().trim().to_string())
                    .filter(|n| !n.is_empty())
                    .collect();
                serialize_modules(&names, prefix)
            }
            Editor::Color(w) => {
                let rgba = w.rgba();
                format!(
                    "\"#{:02x}{:02x}{:02x}\"",
                    (rgba.red() * 255.0).round() as u8,
                    (rgba.green() * 255.0).round() as u8,
                    (rgba.blue() * 255.0).round() as u8
                )
            }
            Editor::Submodule { .. } => "{ }".to_string(),
            Editor::HorizontalSubmodule { .. } => "{ }".to_string(),
            Editor::Table { .. } => table_nix(self),
            Editor::Theme { current, .. } => super::theme::theme_nix_value(&current.borrow()),
            Editor::StyleChoice { choice, .. } => quote(choice.current.borrow().as_str()),
            Editor::Wallpaper { ui, .. } => ui.borrow().nix_value(),
            Editor::File { ui, .. } => ui.borrow().nix_value(),
            Editor::Icon { ui, .. } => ui.borrow().nix_value(),
            Editor::Keybinds { rows, list, .. } => keybinds_nix(&rows.borrow(), *list),
            Editor::Monitors {
                rows,
                error,
                original,
                ..
            } => {
                if error.is_some() {
                    original.clone()
                } else {
                    monitors_nix(&rows.borrow())
                }
            }
            #[cfg(feature = "ojuny-widgets")]
            Editor::Menu { rows, .. } => menu_rows_nix(&rows.borrow()),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Plugins { list, .. } => list.to_nix(),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Bar {
                left,
                right,
                center,
                left_present,
                right_present,
                center_present,
                extras,
                ..
            } => bar_nix(
                left,
                right,
                center,
                *left_present,
                *right_present,
                *center_present,
                extras,
            ),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Dock {
                widgets,
                widgets_present,
                extras,
                ..
            } => dock_nix(widgets, *widgets_present, extras),
            Editor::Grid { state, .. } => grid_nix(state),
            Editor::Users { .. } => users::users_nix(self),
            Editor::Facter { combo, choices, .. } => choices
                .get(combo.selected() as usize)
                .cloned()
                .unwrap_or_else(|| quote("auto")),
            Editor::Docker { .. } => docker_nix(self),
            Editor::Mounts { .. } => mounts_nix(self),
            Editor::ServerModules { state, .. } => {
                super::server_modules::server_modules_value(&state.borrow())
            }
            Editor::SecureBoot { toggle, .. } => {
                if toggle.is_active() { "true" } else { "false" }.to_string()
            }
            Editor::SecurityStatus { original, .. } => original.clone(),
            #[cfg(feature = "ojuny-widgets")]
            Editor::SysmonConfig { ui, .. } => ui.to_nix(),
            Editor::Raw { view, .. } => {
                let buffer = view.buffer();
                buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                    .to_string()
            }
        }
    }

    /// The value a live-apply command should receive. Most controls use their
    /// Nix literal; the wallpaper picker resolves files to direct paths.
    pub fn apply_value(&self) -> String {
        match self {
            Editor::Wallpaper { ui, .. } => ui.borrow().apply_literal(),
            _ => self.to_nix(),
        }
    }

    /// Why a live apply must not run for this editor, if it cannot. A preset
    /// with no resolved path has no value to send.
    pub fn apply_error(&self) -> Option<String> {
        match self {
            Editor::Wallpaper { ui, .. } => ui.borrow().apply_error(),
            _ => None,
        }
    }

    /// Whether the editor still holds the original value, ignoring formatting
    /// differences, so an untouched control never triggers a rewrite.
    pub fn unchanged(&self, original: &str) -> bool {
        let original = unwrap_modifiers(original);
        let original = original.as_str();
        match self {
            Editor::StyleChoice { choice, .. } => choice.unchanged(original),
            Editor::Switch(w) => w.is_active() == truthy(original),
            Editor::Spin { spin, .. } => match original.trim().parse::<f64>() {
                Ok(v) => (spin.value() - v).abs() < 1e-9,
                Err(_) => self.to_nix().trim() == original.trim(),
            },
            Editor::Slider(w) => match original.trim().parse::<f64>() {
                Ok(v) => (w.value() - v).abs() < 1e-9,
                Err(_) => self.to_nix().trim() == original.trim(),
            },
            Editor::Text(w) => w.text() == entry_text(original),
            Editor::Path(w) => w.text() == entry_text(original),
            Editor::Multiline { view, .. } => {
                let buffer = view.buffer();
                let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                text.as_str() == parse_string_literal(original)
            }
            Editor::List { packages, .. } => match canonical_list(original, *packages) {
                Some(canonical) => self.to_nix().trim() == canonical.trim(),
                None => self.to_nix().trim() == original.trim(),
            },
            Editor::ModuleList { prefix, .. } => match canonical_module_list(original, prefix) {
                Some(canonical) => self.to_nix().trim() == canonical.trim(),
                None => self.to_nix().trim() == original.trim(),
            },
            Editor::Package { entry, .. } => {
                package_literal(&entry.text()) == package_literal(&entry_text(original))
            }
            Editor::Submodule { children, .. } => children
                .iter()
                .all(|(record, editor)| editor.unchanged(&record.value)),
            Editor::HorizontalSubmodule { children, .. } => children
                .iter()
                .all(|(record, editor)| editor.unchanged(&record.value)),
            Editor::Table {
                rows,
                list,
                key_editable,
                ..
            } => rows.borrow().iter().all(|row| {
                (*list || row.key_entry.text() == row.orig_key)
                    && row.cells.iter().all(|cell| {
                        cell.editor.unchanged(&cell.orig_value)
                            && (!*key_editable || cell.key.text() == cell.orig_key)
                    })
            }),
            Editor::Keybinds { rows, .. } => keybind_rows_unchanged(&rows.borrow()),
            Editor::Monitors { rows, error, .. } => {
                error.is_some() || rows.borrow().iter().all(monitor_row_unchanged)
            }
            #[cfg(feature = "ojuny-widgets")]
            Editor::Menu { rows, .. } => menu_rows_unchanged(rows),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Plugins { list, .. } => list.unchanged(),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Bar {
                left,
                right,
                center,
                extras,
                ..
            } => {
                tiles_unchanged(left)
                    && tiles_unchanged(right)
                    && tiles_unchanged(center)
                    && extras
                        .iter()
                        .all(|(record, editor)| editor.unchanged(&record.value))
            }
            #[cfg(feature = "ojuny-widgets")]
            Editor::Dock {
                widgets, extras, ..
            } => {
                tiles_unchanged(widgets)
                    && extras
                        .iter()
                        .all(|(record, editor)| editor.unchanged(&record.value))
            }
            Editor::Users {
                rows,
                orig_count,
                home_manager,
                home,
                ..
            } => users::users_unchanged(rows, *orig_count, *home_manager, home.as_ref()),
            Editor::Docker {
                rows, orig_count, ..
            } => docker_unchanged(rows, *orig_count),
            Editor::Mounts { rows, orig, .. } => mounts_unchanged(rows, orig),
            Editor::ServerModules { state, .. } => {
                let state = state.borrow();
                super::server_modules::server_modules_value(&state) == state.config.baseline
            }
            Editor::SecureBoot { toggle, .. } => toggle.is_active() == truthy(original),
            Editor::SecurityStatus { .. } => true,
            #[cfg(feature = "ojuny-widgets")]
            Editor::SysmonConfig { ui, original, .. } => ui.unchanged(original),
            Editor::Grid { state, .. } => {
                grid_unchanged(state)
                    && state.tiles.borrow().iter().all(|tile| {
                        tile.externals
                            .iter()
                            .all(|field| field.editor.unchanged(&field.record.value))
                    })
            }
            _ => self.to_nix().trim() == original.trim(),
        }
    }

    /// A blocking validation error, if this control may not be saved as is.
    pub fn validation_error(&self) -> Option<String> {
        match self {
            Editor::Users {
                rows, home_manager, ..
            } => users::users_validation_error(rows, *home_manager),
            Editor::SecureBoot {
                toggle,
                keys_present,
                ..
            } => {
                if toggle.is_active() && keys_present.get() == Some(false) {
                    Some(
                        "No Secure Boot keys exist yet. Open Set up Secure Boot and create keys before enabling Lanzaboote."
                            .to_string(),
                    )
                } else {
                    None
                }
            }
            Editor::Mounts { rows, .. } => mounts_validation_error(rows),
            _ => None,
        }
    }

    /// The selected index of a dropdown editor as a number, 0 for other kinds.
    pub fn current_choice(&self) -> f64 {
        match self {
            Editor::Dropdown { combo, .. } | Editor::PreviewDropdown { combo, .. } => {
                combo.selected() as f64
            }
            _ => 0.0,
        }
    }

    /// The edits this control would make, empty when it is unchanged. A
    /// submodule emits one edit per nested control.
    pub fn edits(&self, record: &Record) -> Vec<PendingEdit> {
        if let Editor::SecurityStatus { .. } = self {
            return Vec::new();
        }
        if let Editor::Users { .. } = self {
            return users::users_edits(self, record);
        }
        if let Editor::StyleChoice { choice, .. } = self {
            return choice.edits(record);
        }
        if let Editor::Submodule { children, .. } = self {
            let mut out = Vec::new();
            for (child, editor) in children {
                out.extend(editor.edits(child));
            }
            return out;
        }
        if let Editor::HorizontalSubmodule { children, .. } = self {
            let mut out = Vec::new();
            for (child, editor) in children {
                out.extend(editor.edits(child));
            }
            return out;
        }
        if let Editor::Grid { state, .. } = self {
            let mut out = Vec::new();
            if !grid_unchanged(state) {
                out.push(PendingEdit {
                    file: record.file.clone(),
                    start: record.byte_start,
                    end: record.byte_end,
                    value: grid_nix(state),
                });
            }
            for tile in state.tiles.borrow().iter() {
                for field in &tile.externals {
                    out.extend(field.editor.edits(&field.record));
                }
            }
            return out;
        }
        if self.unchanged(&record.value) {
            Vec::new()
        } else {
            vec![PendingEdit {
                file: record.file.clone(),
                start: record.byte_start,
                end: record.byte_end,
                value: self.to_nix(),
            }]
        }
    }

    /// Connect `update` to the change signal of every widget owned by the
    /// editor, recursing into submodule children.
    pub fn connect_changed(&self, update: &Rc<dyn Fn()>) {
        match self {
            Editor::Switch(widget) => {
                let update = update.clone();
                widget.connect_active_notify(move |_| update());
            }
            Editor::Dropdown { combo, .. } | Editor::PreviewDropdown { combo, .. } => {
                let update = update.clone();
                combo.connect_selected_notify(move |_| update());
            }
            Editor::Spin { spin, .. } => {
                let update = update.clone();
                spin.connect_value_changed(move |_| update());
            }
            Editor::Slider(widget) => {
                let update = update.clone();
                widget.connect_value_changed(move |_| update());
            }
            Editor::Text(widget) | Editor::Path(widget) => {
                let update = update.clone();
                widget.connect_changed(move |_| update());
            }
            Editor::Package { entry, .. } => {
                let update = update.clone();
                entry.connect_changed(move |_| update());
            }
            Editor::Multiline { view, .. } | Editor::Raw { view, .. } => {
                let update = update.clone();
                view.buffer().connect_changed(move |_| update());
            }
            Editor::List { entries, .. } | Editor::ModuleList { entries, .. } => {
                for entry in entries.borrow().iter() {
                    let update = update.clone();
                    entry.connect_changed(move |_| update());
                }
            }
            Editor::Color(widget) => {
                let update = update.clone();
                widget.connect_rgba_notify(move |_| update());
            }
            Editor::Submodule { children, .. } | Editor::HorizontalSubmodule { children, .. } => {
                for (_, editor) in children {
                    editor.connect_changed(update);
                }
            }
            Editor::Table {
                rows, on_change, ..
            } => {
                *on_change.borrow_mut() = Some(update.clone());
                for row in rows.borrow().iter() {
                    connect_table_row(row, update);
                }
            }
            Editor::StyleChoice { choice, .. } => {
                *choice.on_change.borrow_mut() = Some(update.clone());
            }
            Editor::Theme { list, entry, .. } => {
                if let Some(entry) = entry {
                    let update = update.clone();
                    entry.connect_changed(move |_| update());
                }
                let update = update.clone();
                list.connect_row_selected(move |_, _| update());
            }
            Editor::Wallpaper { on_change, .. } => {
                *on_change.borrow_mut() = Some(update.clone());
            }
            Editor::File { on_change, .. } => {
                *on_change.borrow_mut() = Some(update.clone());
            }
            Editor::Icon { on_change, .. } => {
                *on_change.borrow_mut() = Some(update.clone());
            }
            Editor::Keybinds {
                rows, on_change, ..
            } => {
                *on_change.borrow_mut() = Some(update.clone());
                for row in rows.borrow().iter() {
                    connect_keybind_row(row, update);
                }
            }
            Editor::Monitors {
                rows, on_change, ..
            } => {
                *on_change.borrow_mut() = Some(update.clone());
                for row in rows.borrow().iter() {
                    connect_monitor_row(row, update);
                }
            }
            #[cfg(feature = "ojuny-widgets")]
            Editor::Menu {
                rows, on_change, ..
            } => {
                *on_change.borrow_mut() = Some(update.clone());
                for row in rows.borrow().iter() {
                    connect_menu_row(row, update);
                }
            }
            #[cfg(feature = "ojuny-widgets")]
            Editor::Plugins { list, .. } => list.connect_changed(update),
            #[cfg(feature = "ojuny-widgets")]
            Editor::Bar {
                extras, on_change, ..
            } => {
                *on_change.borrow_mut() = Some(update.clone());
                for (_, editor) in extras {
                    editor.connect_changed(update);
                }
            }
            #[cfg(feature = "ojuny-widgets")]
            Editor::Dock {
                extras, on_change, ..
            } => {
                *on_change.borrow_mut() = Some(update.clone());
                for (_, editor) in extras {
                    editor.connect_changed(update);
                }
            }
            Editor::Users { on_change, .. } => {
                *on_change.borrow_mut() = Some(update.clone());
            }
            Editor::Facter { combo, .. } => {
                let update = update.clone();
                combo.connect_selected_notify(move |_| update());
            }
            Editor::Docker { on_change, .. } => {
                *on_change.borrow_mut() = Some(update.clone());
            }
            Editor::Mounts { on_change, .. } => {
                *on_change.borrow_mut() = Some(update.clone());
            }
            Editor::ServerModules { state, .. } => {
                *state.borrow().on_change.borrow_mut() = Some(update.clone());
            }
            Editor::SecureBoot { toggle, .. } => {
                let update = update.clone();
                toggle.connect_active_notify(move |_| update());
            }
            Editor::SecurityStatus { .. } => {}
            #[cfg(feature = "ojuny-widgets")]
            Editor::SysmonConfig { ui, .. } => ui.set_on_change(update.clone()),
            Editor::Grid { state, .. } => {
                *state.on_change.borrow_mut() = Some(update.clone());
                for (_, editor) in &state.extras {
                    editor.connect_changed(update);
                }
                let tiles = state.tiles.borrow();
                for tile in tiles.iter() {
                    for field in &tile.fields {
                        field.editor.connect_changed(update);
                    }
                }
            }
        }
    }
}

/// Decode one row of a list control before it reaches the entry. `string_items`
/// rows are written back with `string_literal`, so their source quotes must be
/// removed on load or every save would add another layer.
pub(crate) fn load_list_items(stored: &str, string_items: bool) -> Vec<String> {
    value::list_items(stored)
        .unwrap_or_default()
        .into_iter()
        .map(|item| {
            if string_items {
                parse_string_literal(&item)
            } else {
                item
            }
        })
        .collect()
}

pub(crate) fn serialize_list_items(raw: &[String], string_items: bool) -> String {
    let items: Vec<String> = raw
        .iter()
        .map(|text| {
            if string_items {
                string_literal(text)
            } else {
                expr_literal(text)
            }
        })
        .filter(|text| !text.is_empty() && text != "\"\"")
        .collect();
    value::serialize_list(&items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_items_are_quoted_and_expression_items_are_not() {
        let prose = vec!["Welcome to Ojuny".to_string()];
        assert_eq!(
            serialize_list_items(&prose, true),
            "[ \"Welcome to Ojuny\" ]"
        );
        assert_eq!(serialize_list_items(&prose, false), "[ Welcome to Ojuny ]");
    }

    #[test]
    fn string_items_round_trip_without_doubling() {
        let stored = "[ \"Tip one\" \"Tip two\" ]";
        let loaded = load_list_items(stored, true);
        assert_eq!(loaded, vec!["Tip one", "Tip two"]);
        assert_eq!(
            serialize_list_items(&loaded, true),
            "[ \"Tip one\" \"Tip two\" ]"
        );
        let again = load_list_items(&serialize_list_items(&loaded, true), true);
        assert_eq!(again, loaded);
    }

    #[test]
    fn expression_items_are_not_stripped() {
        let stored = "[ pkgs.git \"Tip one\" ]";
        assert_eq!(
            load_list_items(stored, false),
            vec!["pkgs.git", "\"Tip one\""]
        );
    }
}
