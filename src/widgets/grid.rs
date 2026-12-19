use super::context::{BuildContext, ChangeHook};
use super::editor::Editor;
use super::fields::dim_line_with_help;
use super::grid_catalog::{card_defaults, widget_description, widget_icon, GridSurface};
use super::grid_details::{
    grid_clear_all, grid_refresh_adder, grid_refresh_details, grid_reset_layout,
};
use super::grid_gestures::wire_grid_tile;
use super::grid_layout::{
    drop_repack, grid_tile_fields_nix, repack, CellRect, TileInput, GRID_DEFAULT_ORDER, GRID_GAP,
    GRID_ROW_UNIT,
};
use super::names::{field_caption, field_help, widget_display_name};
use super::nix::attr_key;
use super::submodule::{build_bespoke_child, build_child_row, scan_direct_children};
#[cfg(feature = "ojuny-widgets")]
use super::sysmon::build_sysmon_config;
use crate::model::Record;
use crate::scan;
use crate::value;
use gtk::glib;
use gtk::prelude::*;
use std::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;
/// One editable card setting and its editor.
#[derive(Clone)]
pub(crate) struct GridField {
    pub(crate) record: Record,
    pub(crate) editor: Editor,
    pub(crate) orig_value: String,
}

/// A tile on the fixed-width placement grid of a `grid-configuration` control.
#[derive(Clone)]
pub(crate) struct GridTile {
    pub(crate) id: String,
    pub(crate) added: bool,
    pub(crate) order: i64,
    pub(crate) orig_order: i64,
    pub(crate) cell: CellRect,
    pub(crate) orig: CellRect,
    pub(crate) enabled: Option<gtk::Switch>,
    pub(crate) orig_enabled: Option<bool>,
    pub(crate) fields: Vec<GridField>,
    pub(crate) orig_field_names: Vec<String>,
    /// Settings that live outside the card's own attrset (dashboard
    /// `dashOptions.<id>`), shown in the card's settings cog but written back
    /// to their original assignment.
    pub(crate) externals: Vec<GridField>,
    pub(crate) tile: gtk::ToggleButton,
    pub(crate) label: gtk::Label,
    pub(crate) page: i64,
    pub(crate) orig_page: i64,
    pub(crate) overlay: gtk::Overlay,
    pub(crate) right_strip: gtk::Box,
    pub(crate) bottom_strip: gtk::Box,
    pub(crate) corner_strip: gtk::Box,
    pub(crate) chrome: gtk::Box,
    pub(crate) remove_button: gtk::Button,
    pub(crate) size_badge: gtk::Label,
    pub(crate) members_row: gtk::Box,
    pub(crate) locked: bool,
}

/// The per-page shape of a grid control, derived from the record path.
#[derive(Clone)]
pub(crate) struct GridProfile {
    pub(crate) surface: GridSurface,
    pub(crate) columns: i64,
    pub(crate) max_rows: i64,
    pub(crate) has_enabled: bool,
    pub(crate) registry: Rc<[String]>,
}

fn registry(items: &[&str]) -> Rc<[String]> {
    items
        .iter()
        .map(|item| item.to_string())
        .collect::<Vec<_>>()
        .into()
}

#[cfg(feature = "ojuny-widgets")]
pub(crate) const CC_GRID_REGISTRY: &[&str] = &[
    "user",
    "battery",
    "settings",
    "lock",
    "power",
    "brightnessSlider",
    "volumeSlider",
    "inputVolumeSlider",
    "wifi",
    "bluetooth",
    "audioOutput",
    "audioInput",
    "builtin_vpn",
    "builtin_cups",
    "builtin_tailscale",
    "builtin_display_profiles",
    "diskUsage",
    "nightMode",
    "darkMode",
    "colorPicker",
    "doNotDisturb",
    "idleInhibitor",
    "runningApps",
    "quickTiles",
    "plugin_dankKDEConnect",
    "screenshot",
    "airplaneMode",
];
#[cfg(feature = "ojuny-widgets")]
pub(crate) const DASH_GRID_REGISTRY: &[&str] = &[
    "clock",
    "weather",
    "notifications",
    "calendar",
    "media",
    "sysmon",
    "cpu",
    "memory",
    "network",
    "disk",
    "battery",
    "user",
    "wellbeing",
];
#[cfg(feature = "ojuny-widgets")]
pub(crate) const WEATHER_GRID_REGISTRY: &[&str] = &[
    "conditions",
    "hourly",
    "sun",
    "moon",
    "humidity",
    "wind",
    "daily",
    "pressure",
    "precipitation",
    "visibility",
    "uv",
];

impl GridProfile {
    #[cfg(feature = "ojuny-widgets")]
    pub(crate) fn for_path(path: &str) -> Option<Self> {
        let path = crate::model::normalize_namespace(path);
        if path.contains("controlCenterWidgets") {
            Some(Self {
                surface: GridSurface::ControlCenter,
                columns: 8,
                max_rows: 64,
                has_enabled: true,
                registry: registry(CC_GRID_REGISTRY),
            })
        } else if path.contains("dashCards") {
            Some(Self {
                surface: GridSurface::Dashboard,
                columns: 6,
                max_rows: 64,
                has_enabled: false,
                registry: registry(DASH_GRID_REGISTRY),
            })
        } else if path.contains("weather.widgets") {
            Some(Self {
                surface: GridSurface::Weather,
                columns: 4,
                max_rows: 64,
                has_enabled: false,
                registry: registry(WEATHER_GRID_REGISTRY),
            })
        } else {
            None
        }
    }

    #[cfg(not(feature = "ojuny-widgets"))]
    pub(crate) fn for_path(_path: &str) -> Option<Self> {
        None
    }

    pub(crate) fn generic() -> Self {
        Self {
            surface: GridSurface::Generic,
            columns: 6,
            max_rows: 64,
            has_enabled: false,
            registry: registry(&[]),
        }
    }
}
/// Shared state of one grid control. The editor, the canvas, the details pane
/// and every gesture closure hold the same `Rc`, so tile indices are always
/// resolved against the live list rather than captured at build time.
#[derive(Clone)]
pub(crate) struct GridLayoutState {
    pub(crate) profile: GridProfile,
    pub(crate) tiles: Rc<RefCell<Vec<GridTile>>>,
    pub(crate) orig_ids: Vec<String>,
    pub(crate) selected: Rc<RefCell<Option<usize>>>,
    pub(crate) extras: Vec<(Record, Editor)>,
    pub(crate) on_change: ChangeHook,
    pub(crate) ctx: BuildContext,
    pub(crate) active_page: Rc<Cell<i64>>,
    pub(crate) page_label: gtk::Label,
    pub(crate) canvas: gtk::Grid,
    pub(crate) drop_preview: gtk::Box,
    pub(crate) details: gtk::Box,
    pub(crate) adder_slot: gtk::Box,
    pub(crate) size_caption: gtk::Label,
    pub(crate) status: gtk::Label,
    pub(crate) advanced: bool,
    pub(crate) drag_index: Rc<RefCell<Option<usize>>>,
    pub(crate) size_index: Rc<RefCell<Option<usize>>>,
    pub(crate) pinned: Rc<RefCell<Vec<CellRect>>>,
    pub(crate) steps: Rc<Cell<(f64, f64)>>,
    pub(crate) cancelled: Rc<Cell<bool>>,
    pub(crate) programmatic: Rc<Cell<bool>>,
    pub(crate) gesture_moved: Rc<Cell<bool>>,
}
/// Resolve the profile for a grid control: the path picks the surface, then
/// `gridColumns`, `gridRegistry` and `gridEnabled` override it.
pub(crate) fn grid_profile_for(record: &Record) -> GridProfile {
    let base = GridProfile::for_path(&record.path()).unwrap_or_else(GridProfile::generic);
    let registry = match record.spec.grid_registry.as_ref() {
        Some(ids) if !ids.is_empty() => ids.clone().into(),
        _ => base.registry.clone(),
    };
    GridProfile {
        columns: record
            .spec
            .grid_columns
            .map(|n| n.max(1))
            .unwrap_or(base.columns),
        has_enabled: base.has_enabled || record.spec.grid_enabled,
        registry,
        ..base
    }
}

pub(crate) fn build_grid_configuration(record: &Record, ctx: &BuildContext) -> Editor {
    install_grid_css();
    let profile = grid_profile_for(record);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_hexpand(true);
    let on_change: ChangeHook = Rc::new(RefCell::new(None));
    let canvas = gtk::Grid::new();
    canvas.add_css_class("grid-card-canvas");
    canvas.set_column_homogeneous(true);
    canvas.set_row_homogeneous(true);
    canvas.set_column_spacing(GRID_GAP as u32);
    canvas.set_row_spacing(GRID_GAP as u32);
    canvas.set_hexpand(true);
    let drop_preview = gtk::Box::new(gtk::Orientation::Vertical, 0);
    drop_preview.add_css_class("grid-drop-preview");
    drop_preview.set_can_target(false);
    drop_preview.set_visible(false);
    let page_label = gtk::Label::builder()
        .label("Page 1 of 1")
        .css_classes(["dim-label"])
        .build();
    let details = gtk::Box::new(gtk::Orientation::Vertical, 8);
    details.set_hexpand(true);
    let adder_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let size_caption = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build();
    let status = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["dim-label", "error"])
        .build();

    let extras_expander = gtk::Expander::new(Some("More settings"));
    extras_expander.set_expanded(false);
    let extras_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    extras_expander.set_child(Some(&extras_box));

    root.append(&canvas);

    let mut orig_ids = Vec::new();
    let mut extras = Vec::new();
    let mut built = Vec::new();
    for child in scan_direct_children(record, ctx.advanced) {
        if value::classify(&child.value) == value::ValueKind::AttrSet {
            let id = child.segments.last().cloned().unwrap_or_default();
            orig_ids.push(id.clone());
            built.push(make_grid_tile(&id, &child.value, profile.clone(), ctx));
        } else {
            extras.push(child);
        }
    }
    for tile in built
        .iter_mut()
        .filter(|tile| grid_tile_is_quick_tiles(tile))
    {
        grid_ensure_group_id(tile);
    }

    let extras: Vec<(Record, Editor)> = extras
        .into_iter()
        .map(|child| {
            let visible = !(child.spec.hidden && !ctx.advanced);
            let editor = build_bespoke_child(&child, ctx);
            if visible {
                extras_box.append(&build_child_row(&child, &editor, 1, ctx.expand_details));
            }
            (child, editor)
        })
        .collect();
    root.append(&adder_slot);
    root.append(&details);
    if extras_box.first_child().is_some() {
        root.append(&extras_expander);
    }

    let state = Rc::new(GridLayoutState {
        profile: profile.clone(),
        tiles: Rc::new(RefCell::new(built)),
        orig_ids,
        selected: Rc::new(RefCell::new(None)),
        extras,
        on_change: on_change.clone(),
        ctx: ctx.clone(),
        active_page: Rc::new(Cell::new(0)),
        page_label,
        canvas: canvas.clone(),
        drop_preview: drop_preview.clone(),
        details: details.clone(),
        adder_slot: adder_slot.clone(),
        size_caption: size_caption.clone(),
        status: status.clone(),
        advanced: ctx.advanced,
        drag_index: Rc::new(RefCell::new(None)),
        size_index: Rc::new(RefCell::new(None)),
        pinned: Rc::new(RefCell::new(Vec::new())),
        steps: Rc::new(Cell::new((1.0, 1.0))),
        cancelled: Rc::new(Cell::new(false)),
        programmatic: Rc::new(Cell::new(false)),
        gesture_moved: Rc::new(Cell::new(false)),
    });

    grid_repack(&state, None, false);

    {
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let reset = gtk::Button::with_label("Reset sizes");
        reset.set_tooltip_text(Some("Reset every card to its default size."));
        let clear = gtk::Button::with_label("Clear all");
        clear.add_css_class("destructive-action");
        let armed = Rc::new(Cell::new(false));
        {
            let state = state.clone();
            reset.connect_clicked(move |_| grid_reset_layout(&state));
        }
        {
            let state = state.clone();
            let armed = armed.clone();
            let clear_button = clear.clone();
            clear.connect_clicked(move |_| {
                if armed.get() {
                    grid_clear_all(&state);
                    armed.set(false);
                    clear_button.set_label("Clear all");
                    return;
                }
                armed.set(true);
                clear_button.set_label("Confirm clear");
            });
        }
        toolbar.append(&reset);
        toolbar.append(&clear);
        if profile.surface == GridSurface::ControlCenter {
            let prev = gtk::Button::with_label("Prev");
            let next = gtk::Button::with_label("Next");
            let add_page = gtk::Button::with_label("Add page");
            {
                let state = state.clone();
                prev.connect_clicked(move |_| grid_switch_page(&state, -1));
            }
            {
                let state = state.clone();
                next.connect_clicked(move |_| grid_switch_page(&state, 1));
            }
            {
                let state = state.clone();
                add_page.connect_clicked(move |_| grid_add_page(&state));
            }
            toolbar.append(&prev);
            toolbar.append(&state.page_label);
            toolbar.append(&next);
            toolbar.append(&add_page);
        }
        root.insert_child_after(&toolbar, Some(&canvas));
    }
    {
        let tiles = state.tiles.borrow();
        for tile in tiles.iter() {
            wire_grid_tile(&state, tile);
        }
    }
    {
        let keys = gtk::EventControllerKey::new();
        let state_keys = state.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                grid_cancel(&state_keys);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        root.add_controller(keys);
    }
    {
        let cancel = gtk::GestureClick::new();
        cancel.set_button(3);
        let state_cancel = state.clone();
        cancel.connect_pressed(move |_, _, _, _| grid_cancel(&state_cancel));
        root.add_controller(cancel);
    }

    grid_reattach(&state);
    grid_refresh_adder(&state);
    grid_refresh_details(&state);
    Editor::Grid { root, state }
}
impl GridLayoutState {
    pub(crate) fn notify(&self) {
        if let Some(callback) = self.on_change.borrow().as_ref() {
            callback();
        }
    }
}
/// The control-center widget that holds a row of grouped quick tiles.
pub(crate) const QUICK_TILES_ID: &str = "quickTiles";

fn grid_tile_field(tile: &GridTile, name: &str) -> Option<String> {
    tile.fields
        .iter()
        .find(|field| field.record.segments.last().map(String::as_str) == Some(name))
        .map(|field| field.editor.to_nix())
}

fn grid_tile_string(tile: &GridTile, name: &str) -> Option<String> {
    grid_tile_field(tile, name)
        .map(|value| super::nix::parse_string_literal(&value))
        .filter(|value| !value.is_empty())
}

pub(crate) fn grid_tile_group(tile: &GridTile) -> Option<String> {
    grid_tile_string(tile, "group")
}

pub(crate) fn grid_tile_instance_id(tile: &GridTile) -> Option<String> {
    grid_tile_string(tile, "instanceId")
}

pub(crate) fn grid_tile_is_quick_tiles(tile: &GridTile) -> bool {
    cfg!(feature = "ojuny-widgets") && tile.id == QUICK_TILES_ID
}

/// A group member is only hidden when its parent quick-tiles instance exists.
/// Orphaned members fall back to the canvas, matching dux-shell.
pub(crate) fn grid_tile_is_grouped(tiles: &[GridTile], index: usize) -> bool {
    let Some(group) = tiles.get(index).and_then(grid_tile_group) else {
        return false;
    };
    tiles
        .iter()
        .filter(|tile| grid_tile_is_quick_tiles(tile))
        .filter_map(grid_tile_instance_id)
        .any(|id| id == group)
}

pub(crate) fn grid_group_ids(tiles: &[GridTile]) -> Vec<String> {
    let mut ids: Vec<String> = tiles
        .iter()
        .filter(|tile| grid_tile_is_quick_tiles(tile))
        .filter_map(grid_tile_instance_id)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

pub(crate) fn grid_group_members(tiles: &[GridTile], group_id: &str) -> Vec<usize> {
    let mut members: Vec<usize> = tiles
        .iter()
        .enumerate()
        .filter(|(_, tile)| grid_tile_group(tile).as_deref() == Some(group_id))
        .filter(|(_, tile)| !tile.locked)
        .map(|(index, _)| index)
        .collect();
    members.sort_by_key(|&index| (tiles[index].order, index));
    members
}

pub(crate) fn grid_find_group_parent(tiles: &[GridTile], group_id: &str) -> Option<usize> {
    tiles.iter().position(|tile| {
        grid_tile_is_quick_tiles(tile) && grid_tile_instance_id(tile).as_deref() == Some(group_id)
    })
}

/// Drop group links whose quick-tiles parent no longer exists.
pub(crate) fn grid_prune_orphan_groups(state: &Rc<GridLayoutState>) {
    if !cfg!(feature = "ojuny-widgets") {
        return;
    }
    let ids = grid_group_ids(&state.tiles.borrow());
    let mut tiles = state.tiles.borrow_mut();
    for tile in tiles.iter_mut() {
        if grid_tile_group(tile).is_some_and(|group| !ids.contains(&group)) {
            grid_remove_field(tile, "group");
        }
    }
}

pub(crate) fn grid_id_can_group(id: &str) -> bool {
    if !cfg!(feature = "ojuny-widgets") {
        return false;
    }
    id != "user"
        && id != QUICK_TILES_ID
        && !matches!(
            id,
            "brightnessSlider" | "volumeSlider" | "inputVolumeSlider"
        )
}

pub(crate) fn grid_can_group(tile: &GridTile) -> bool {
    !tile.locked && grid_id_can_group(&tile.id)
}

fn text_editor(value: &str) -> Editor {
    let entry = gtk::Entry::new();
    entry.set_text(&super::nix::parse_string_literal(value));
    Editor::Text(entry)
}

pub(crate) fn grid_set_field(tile: &mut GridTile, name: &str, value: &str) {
    if let Some(field) = tile
        .fields
        .iter_mut()
        .find(|field| field.record.segments.last().map(String::as_str) == Some(name))
    {
        field.record.value = value.to_string();
        field.editor = text_editor(value);
        return;
    }
    tile.fields.push(GridField {
        record: Record {
            segments: vec![name.to_string()],
            value: value.to_string(),
            ..Record::default()
        },
        editor: text_editor(value),
        orig_value: String::new(),
    });
}

pub(crate) fn grid_remove_field(tile: &mut GridTile, name: &str) {
    tile.fields
        .retain(|field| field.record.segments.last().map(String::as_str) != Some(name));
}

pub(crate) fn grid_new_instance_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("quickTiles{nanos:x}")
}

/// Ensure a quick-tiles parent has the group id its members reference.
pub(crate) fn grid_ensure_group_id(tile: &mut GridTile) -> String {
    if let Some(id) = grid_tile_instance_id(tile) {
        return id;
    }
    let id = grid_new_instance_id();
    let value = super::nix::quote(&id);
    grid_set_field(tile, "instanceId", &value);
    if let Some(field) = tile
        .fields
        .iter_mut()
        .find(|field| field.record.segments.last().map(String::as_str) == Some("instanceId"))
    {
        field.orig_value = value;
    }
    id
}

pub(crate) fn grid_index_of(
    state: &Rc<GridLayoutState>,
    button: &gtk::ToggleButton,
) -> Option<usize> {
    state
        .tiles
        .borrow()
        .iter()
        .position(|tile| tile.tile == *button)
}

pub(crate) fn grid_index_of_id(state: &Rc<GridLayoutState>, id: &str) -> Option<usize> {
    state.tiles.borrow().iter().position(|tile| tile.id == id)
}

/// One-time stylesheet that makes the invisible resize strips visible.
pub(crate) fn install_grid_css() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let css = "
            .grid-resize {
                background-color: alpha(@window_fg_color, 0.25);
                border-radius: 3px;
            }
            .grid-card {
                background-color: alpha(@window_fg_color, 0.05);
                border: 1px solid alpha(@window_fg_color, 0.10);
                border-radius: 14px;
                padding: 8px;
            }
            .grid-card:hover { background-color: alpha(@window_fg_color, 0.09); }
            .grid-card:checked {
                border: 2px solid @accent_bg_color;
                background-color: alpha(@accent_bg_color, 0.12);
            }
            .grid-card-size {
                background-color: alpha(@window_fg_color, 0.85);
                color: @window_bg_color;
                border-radius: 8px;
                padding: 2px 7px;
                font-size: 11px;
                font-weight: 700;
            }
            .grid-card-canvas {
                background-color: alpha(@window_fg_color, 0.03);
                border-radius: 18px;
                padding: 8px;
            }
            .grid-drop-preview {
                background-color: alpha(@accent_bg_color, 0.15);
                border: 2px solid alpha(@accent_bg_color, 0.8);
                border-radius: 14px;
            }
        ";
        let provider = gtk::CssProvider::new();
        provider.load_from_data(css);
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });
}

/// The right, bottom and corner resize handles overlaid on a tile.
pub(crate) fn grid_resize_strips() -> (gtk::Box, gtk::Box, gtk::Box) {
    let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
    right.add_css_class("grid-resize");
    right.set_size_request(6, -1);
    right.set_halign(gtk::Align::End);
    right.set_valign(gtk::Align::Fill);
    let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bottom.add_css_class("grid-resize");
    bottom.set_size_request(-1, 6);
    bottom.set_halign(gtk::Align::Fill);
    bottom.set_valign(gtk::Align::End);
    let corner = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    corner.add_css_class("grid-resize");
    corner.set_size_request(12, 12);
    corner.set_halign(gtk::Align::End);
    corner.set_valign(gtk::Align::End);
    (right, bottom, corner)
}

pub(crate) fn grid_update_tile_visual(tile: &GridTile) {
    let active = tile
        .enabled
        .as_ref()
        .map(|switch| switch.is_active())
        .unwrap_or(true);
    let name = widget_display_name(&tile.id);
    if tile.enabled.is_some() && !active {
        tile.label.set_text(&format!("{name} (off)"));
        tile.tile.set_opacity(0.4);
    } else {
        tile.label.set_text(&name);
        tile.tile.set_opacity(1.0);
    }
}

fn field_default(surface: GridSurface, id: &str, name: &str) -> Option<&'static str> {
    match name {
        "small" => Some("false"),
        _ => card_defaults(surface, id)
            .into_iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value),
    }
}

fn build_grid_popout(fields: &[GridField]) -> gtk::Popover {
    let popover = gtk::Popover::new();
    popover.set_position(gtk::PositionType::Right);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_size_request(360, -1);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    if fields.is_empty() {
        let empty = gtk::Label::builder()
            .xalign(0.0)
            .label("No extra settings.")
            .css_classes(["dim-label"])
            .build();
        content.append(&empty);
    } else {
        for field in fields {
            let name = field.record.segments.last().cloned().unwrap_or_default();
            content.append(&dim_line_with_help(
                &field_caption(&name),
                field_help(&name),
                &field.editor.root(),
            ));
        }
    }
    let scroll = gtk::ScrolledWindow::builder()
        .min_content_height(120)
        .max_content_height(420)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&content)
        .build();
    popover.set_child(Some(&scroll));
    popover
}

/// Build one on-canvas tile: parse the grid fields out of its value, keep every
/// other field as a child editor, and wrap the surface in an overlay that
/// carries the resize strips.
#[allow(dead_code)]
pub(crate) fn is_dashboard_card_id(id: &str) -> bool {
    #[cfg(feature = "ojuny-widgets")]
    {
        DASH_GRID_REGISTRY.contains(&id)
    }
    #[cfg(not(feature = "ojuny-widgets"))]
    {
        let _ = id;
        false
    }
}

/// The dashboard card settings that live under `dashOptions.<id>` rather than
/// inside the `dashCards.<id>` placement entry. They are shown in the card's
/// settings cog and written back to their own assignments.
fn dashboard_option_fields(id: &str, existing: &[GridField], ctx: &BuildContext) -> Vec<GridField> {
    if ctx.records.is_empty() {
        return Vec::new();
    }
    let mut fields: Vec<GridField> = Vec::new();
    for (path, record) in ctx.records.iter() {
        let Some(position) = path.find("dashOptions.") else {
            continue;
        };
        let rest = &path[position + "dashOptions.".len()..];
        let mut parts = rest.split('.');
        let (Some(card), Some(key), None) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if card != id || key == "widgets" {
            continue;
        }
        let already_present = existing
            .iter()
            .chain(fields.iter())
            .any(|field| field.record.segments.last().map(String::as_str) == Some(key));
        if already_present {
            continue;
        }
        fields.push(GridField {
            record: record.clone(),
            editor: build_bespoke_child(record, ctx),
            orig_value: record.value.clone(),
        });
    }
    fields.sort_by(|left, right| {
        left.record
            .segments
            .last()
            .cmp(&right.record.segments.last())
    });
    fields
}

fn apply_catalog_choices(record: &mut Record) {
    #[cfg(feature = "ojuny-widgets")]
    {
        let name = record
            .segments
            .last()
            .map(String::as_str)
            .unwrap_or_default();
        if record.spec.widget.is_none() {
            if let Some(choices) = super::dms_catalog::field_choices(name) {
                record.spec.widget = Some(crate::dsl::WidgetKind::Dropdown);
                record.spec.choices = Some(choices);
            }
        }
    }
    #[cfg(not(feature = "ojuny-widgets"))]
    {
        let _ = record;
    }
}

fn grid_child_editor(
    direct_sysmon: bool,
    child: &Record,
    name: &str,
    ctx: &BuildContext,
) -> Editor {
    #[cfg(feature = "ojuny-widgets")]
    if direct_sysmon && name == "config" {
        return build_sysmon_config(child);
    }
    let _ = (direct_sysmon, name);
    build_bespoke_child(child, ctx)
}

pub(crate) fn make_grid_tile(
    id: &str,
    value_text: &str,
    profile: GridProfile,
    ctx: &BuildContext,
) -> GridTile {
    let mut cell = CellRect {
        col: 0,
        row: 0,
        w: 1,
        h: 1,
    };
    let mut order = GRID_DEFAULT_ORDER;
    let mut enabled_value = true;
    let mut page = 0;
    let locked = cfg!(feature = "ojuny-widgets")
        && profile.surface == GridSurface::ControlCenter
        && id == "edit";
    let mut fields: Vec<GridField> = Vec::new();
    let mut present = Vec::new();
    let direct_sysmon = cfg!(feature = "ojuny-widgets")
        && profile.surface == GridSurface::Dashboard
        && id == "sysmon";
    let children = if direct_sysmon {
        scan::scan_value_direct(value_text)
    } else {
        scan::scan_value(value_text)
    };
    for mut child in children {
        let name = child.segments.last().cloned().unwrap_or_default();
        let text = child.value.trim().to_string();
        match name.as_str() {
            "col" => cell.col = text.parse().unwrap_or(0),
            "row" => cell.row = text.parse().unwrap_or(0),
            "w" => cell.w = text.parse().unwrap_or(1),
            "h" => cell.h = text.parse().unwrap_or(1),
            "page" => page = text.parse().unwrap_or(0),
            "_order" => order = text.parse().unwrap_or(GRID_DEFAULT_ORDER),
            "enabled" if profile.has_enabled => enabled_value = text == "true",
            "footer" | "footerEnd" | "footerW" | "footerFill"
                if cfg!(feature = "ojuny-widgets") => {}
            "tiles" if cfg!(feature = "ojuny-widgets") && id == QUICK_TILES_ID => {}
            _ => {
                present.push(name.clone());
                apply_catalog_choices(&mut child);
                let editor = grid_child_editor(direct_sysmon, &child, &name, ctx);
                fields.push(GridField {
                    orig_value: child.value.clone(),
                    record: child,
                    editor,
                });
            }
        }
    }
    for (name, literal) in card_defaults(profile.surface, id) {
        if present.iter().any(|field| field.eq_ignore_ascii_case(name)) {
            continue;
        }
        let mut record = Record {
            segments: vec![name.to_string()],
            value: literal.to_string(),
            ..Record::default()
        };
        apply_catalog_choices(&mut record);
        let editor = build_bespoke_child(&record, ctx);
        fields.push(GridField {
            record,
            editor,
            orig_value: literal.to_string(),
        });
    }
    let externals = if cfg!(feature = "ojuny-widgets") && profile.surface == GridSurface::Dashboard
    {
        dashboard_option_fields(id, &fields, ctx)
    } else {
        Vec::new()
    };
    cell.w = cell.w.clamp(1, profile.columns.max(1));
    cell.h = cell.h.max(1);
    cell.col = cell.col.clamp(0, (profile.columns - cell.w).max(0));
    cell.row = cell.row.max(0);

    let orig_enabled_value = enabled_value;
    if locked {
        enabled_value = false;
    }
    let enabled = profile.has_enabled.then(|| {
        let switch = gtk::Switch::new();
        switch.set_active(enabled_value);
        switch.set_valign(gtk::Align::Center);
        switch
    });

    let label = gtk::Label::builder()
        .xalign(0.5)
        .wrap(true)
        .label(widget_display_name(id))
        .css_classes(["heading"])
        .build();
    let subtitle = gtk::Label::builder()
        .xalign(0.5)
        .wrap(true)
        .label(widget_description(id))
        .css_classes(["dim-label", "caption"])
        .build();
    let icon = gtk::Image::from_icon_name(widget_icon(id));
    icon.set_pixel_size(28);
    let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
    card.set_valign(gtk::Align::Center);
    card.set_halign(gtk::Align::Center);
    card.append(&icon);
    card.append(&label);
    card.append(&subtitle);
    let members_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    members_row.set_halign(gtk::Align::Center);
    members_row.set_visible(false);
    if id == QUICK_TILES_ID {
        card.append(&members_row);
    }
    let button = gtk::ToggleButton::new();
    button.add_css_class("grid-card");
    button.set_hexpand(true);
    button.set_vexpand(true);
    button.set_child(Some(&card));

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&button));
    let (right_strip, bottom_strip, corner_strip) = grid_resize_strips();
    overlay.add_overlay(&bottom_strip);
    overlay.add_overlay(&right_strip);
    overlay.add_overlay(&corner_strip);
    right_strip.set_visible(false);
    bottom_strip.set_visible(false);
    corner_strip.set_visible(false);

    let chrome = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    chrome.add_css_class("grid-card-chrome");
    chrome.set_halign(gtk::Align::End);
    chrome.set_valign(gtk::Align::Start);
    chrome.set_margin_top(6);
    chrome.set_margin_end(6);
    let options_button = gtk::Button::from_icon_name("emblem-system-symbolic");
    options_button.add_css_class("flat");
    options_button.set_tooltip_text(Some("Widget settings"));
    let remove_button = gtk::Button::from_icon_name("user-trash-symbolic");
    remove_button.add_css_class("flat");
    remove_button.set_tooltip_text(Some("Remove card"));
    chrome.append(&options_button);
    chrome.append(&remove_button);
    chrome.set_visible(false);
    overlay.add_overlay(&chrome);
    let mut cog_fields = fields.clone();
    cog_fields.extend(externals.iter().cloned());
    let popout = build_grid_popout(&cog_fields);
    popout.set_parent(&options_button);
    let for_options = popout;
    options_button.connect_clicked(move |_| for_options.popup());

    let size_badge = gtk::Label::new(None);
    size_badge.add_css_class("grid-card-size");
    size_badge.set_halign(gtk::Align::Start);
    size_badge.set_valign(gtk::Align::Start);
    size_badge.set_margin_top(6);
    size_badge.set_margin_start(6);
    size_badge.set_visible(false);
    overlay.add_overlay(&size_badge);

    let orig_field_names = fields
        .iter()
        .filter_map(|field| field.record.segments.last().cloned())
        .collect();

    let tile = GridTile {
        id: id.to_string(),
        added: false,
        order,
        orig_order: order,
        cell,
        orig: cell,
        enabled,
        orig_enabled: profile.has_enabled.then_some(orig_enabled_value),
        fields,
        orig_field_names,
        externals,
        tile: button,
        label,
        page,
        orig_page: page,
        overlay,
        right_strip,
        bottom_strip,
        corner_strip,
        chrome,
        remove_button,
        size_badge,
        members_row,
        locked,
    };
    grid_update_tile_visual(&tile);
    tile
}
pub(crate) fn grid_select(state: &Rc<GridLayoutState>, index: usize) {
    if *state.selected.borrow() == Some(index) {
        return;
    }
    state.programmatic.set(true);
    {
        let tiles = state.tiles.borrow();
        for (i, tile) in tiles.iter().enumerate() {
            tile.tile.set_active(i == index);
        }
    }
    state.programmatic.set(false);
    *state.selected.borrow_mut() = Some(index);
    grid_refresh_details(state);
}

pub(crate) fn grid_restore_pinned(state: &Rc<GridLayoutState>) {
    let pinned = state.pinned.borrow().clone();
    let mut tiles = state.tiles.borrow_mut();
    for (tile, cell) in tiles.iter_mut().zip(pinned.iter()) {
        tile.cell = *cell;
    }
}

pub(crate) fn grid_cancel(state: &Rc<GridLayoutState>) {
    if state.drag_index.borrow().is_none() && state.size_index.borrow().is_none() {
        return;
    }
    state.cancelled.set(true);
    grid_restore_pinned(state);
    grid_repack(state, None, false);
    grid_set_status(state, "");
    grid_hide_drop_preview(state);
}

/// Repaint the canvas after a gesture ends. Reparenting tiles inside the
/// gesture's own signal handler unmaps a widget GTK still considers mapped, so
/// the commit runs from an idle callback instead.
pub(crate) fn grid_schedule_refresh(state: &Rc<GridLayoutState>) {
    let state = state.clone();
    glib::idle_add_local_once(move || {
        grid_reattach(&state);
        grid_update_size_caption(&state);
        grid_refresh_details(&state);
        state.notify();
    });
}

/// Recompute the committed cells of every visible, non-grouped tile. `interacting` is
/// forced first in the placement order. Returns false when the layout would
/// exceed `max_rows`, in which case no cell is changed.
type RepackInputs = (Vec<usize>, Vec<usize>, Vec<TileInput>);

fn grid_repack_inputs(
    state: &Rc<GridLayoutState>,
    interacting: Option<usize>,
    pinned: bool,
) -> RepackInputs {
    let tiles = state.tiles.borrow();
    let active_page = state.active_page.get();
    let pinned_cells = pinned.then(|| state.pinned.borrow().clone());
    let indices: Vec<usize> = (0..tiles.len())
        .filter(|&i| tiles[i].page == active_page && !tiles[i].locked && !grid_tile_is_grouped(&tiles, i))
        .collect();
    let mut order = indices.clone();
    order.sort_by_key(|&i| (tiles[i].order, i));
    if let Some(k) = interacting {
        if indices.contains(&k) {
            order.retain(|&i| i != k);
            order.insert(0, k);
        }
    }
    let inputs: Vec<TileInput> = indices
        .iter()
        .map(|&i| {
            let cell = if Some(i) == interacting {
                tiles[i].cell
            } else {
                pinned_cells
                    .as_ref()
                    .and_then(|cells| cells.get(i).copied())
                    .unwrap_or(tiles[i].cell)
            };
            TileInput {
                cell: Some(cell),
                w: cell.w,
                h: cell.h,
            }
        })
        .collect();
    let order_local: Vec<usize> = order
        .iter()
        .map(|i| indices.iter().position(|x| x == i).unwrap_or(0))
        .collect();
    (indices, order_local, inputs)
}

pub(crate) fn grid_apply_cells(state: &Rc<GridLayoutState>, indices: &[usize], cells: &[CellRect]) {
    let mut tiles = state.tiles.borrow_mut();
    for (position, &index) in indices.iter().enumerate() {
        tiles[index].cell = cells[position];
    }
}

pub(crate) fn grid_switch_page(state: &Rc<GridLayoutState>, delta: i64) {
    let current = state.active_page.get();
    let max = state.tiles.borrow().iter().map(|tile| tile.page).max().unwrap_or(0);
    let next = (current + delta).clamp(0, max);
    if next == current {
        return;
    }
    state.active_page.set(next);
    *state.selected.borrow_mut() = None;
    grid_repack(state, None, false);
    grid_reattach(state);
    grid_refresh_details(state);
}

pub(crate) fn grid_add_page(state: &Rc<GridLayoutState>) {
    let max = state.tiles.borrow().iter().map(|tile| tile.page).max().unwrap_or(0);
    state.active_page.set(max + 1);
    *state.selected.borrow_mut() = None;
    grid_reattach(state);
    grid_refresh_details(state);
}

pub(crate) fn grid_repack(
    state: &Rc<GridLayoutState>,
    interacting: Option<usize>,
    gravity: bool,
) -> bool {
    let (indices, order, inputs) = grid_repack_inputs(state, interacting, false);
    let Some(cells) = repack(
        &inputs,
        &order,
        state.profile.columns,
        state.profile.max_rows,
        gravity,
    ) else {
        return false;
    };
    grid_apply_cells(state, &indices, &cells);
    true
}

/// Repack the preview of an interaction from the cells pinned at its start.
pub(crate) fn grid_repack_preview(state: &Rc<GridLayoutState>, interacting: usize) -> bool {
    let (indices, order, inputs) = grid_repack_inputs(state, Some(interacting), true);
    let Some(cells) = repack(
        &inputs,
        &order,
        state.profile.columns,
        state.profile.max_rows,
        true,
    ) else {
        return false;
    };
    grid_apply_cells(state, &indices, &cells);
    true
}

/// Repack with a dragged tile kept at its drop target while the others make
/// room, matching DMS `dropInto` instead of letting gravity teleport it.
pub(crate) fn grid_repack_drop(state: &Rc<GridLayoutState>, index: usize) -> bool {
    let Some(origin) = state.pinned.borrow().get(index).copied() else {
        return grid_repack(state, Some(index), true);
    };
    let (indices, order, inputs) = grid_repack_inputs(state, Some(index), true);
    let Some(dragged) = indices.iter().position(|&i| i == index) else {
        return grid_repack(state, Some(index), true);
    };
    let Some(cells) = drop_repack(
        &inputs,
        &order,
        state.profile.columns,
        state.profile.max_rows,
        dragged,
        origin,
    ) else {
        return false;
    };
    grid_apply_cells(state, &indices, &cells);
    true
}

pub(crate) fn grid_show_drop_preview(state: &Rc<GridLayoutState>, cell: CellRect) {
    if state.drop_preview.parent().is_some() {
        state.canvas.remove(&state.drop_preview);
    }
    state.drop_preview.set_visible(true);
    state.canvas.attach(
        &state.drop_preview,
        cell.col as i32,
        cell.row as i32,
        cell.w as i32,
        cell.h as i32,
    );
}

pub(crate) fn grid_hide_drop_preview(state: &Rc<GridLayoutState>) {
    if state.drop_preview.parent().is_some() {
        state.canvas.remove(&state.drop_preview);
    }
    state.drop_preview.set_visible(false);
}

/// Move a tile into an existing quick-tiles group. The parent keeps its
/// placement; the member keeps its width and height but loses `col`/`row`.
pub(crate) fn grid_group_tile(state: &Rc<GridLayoutState>, index: usize, group_id: &str) -> bool {
    let Some(parent) = grid_find_group_parent(&state.tiles.borrow(), group_id) else {
        return false;
    };
    if parent == index {
        return false;
    }
    {
        let mut tiles = state.tiles.borrow_mut();
        let Some(tile) = tiles.get(index) else {
            return false;
        };
        if !grid_can_group(tile) {
            return false;
        }
        let group_value = super::nix::quote(group_id);
        grid_set_field(&mut tiles[index], "group", &group_value);
    }
    grid_repack(state, None, true);
    grid_reattach(state);
    grid_refresh_details(state);
    state.notify();
    true
}

/// Return a grouped tile to the canvas, giving it the next free cell.
pub(crate) fn grid_ungroup_tile(state: &Rc<GridLayoutState>, index: usize) -> bool {
    let cell = {
        let tiles = state.tiles.borrow();
        let Some(tile) = tiles.get(index) else {
            return false;
        };
        if !grid_tile_is_grouped(&tiles, index) {
            return false;
        }
        let taken: Vec<CellRect> = tiles
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .filter(|(other, _)| !tiles[*other].locked && !grid_tile_is_grouped(&tiles, *other))
            .map(|(_, tile)| tile.cell)
            .collect();
        super::grid_layout::grid_first_fit(&taken, state.profile.columns, tile.cell.w, tile.cell.h)
    };
    {
        let mut tiles = state.tiles.borrow_mut();
        let next = tiles
            .iter()
            .enumerate()
            .filter(|(index, tile)| !tile.locked && !grid_tile_is_grouped(&tiles, *index))
            .map(|(_, tile)| tile.order)
            .max()
            .unwrap_or(0)
            + 10;
        if let Some(tile) = tiles.get_mut(index) {
            grid_remove_field(tile, "group");
            tile.cell = cell;
            tile.order = next;
        }
    }
    grid_repack(state, None, false);
    grid_reattach(state);
    grid_refresh_details(state);
    state.notify();
    true
}

/// Reorder a member inside its quick-tiles row by swapping placement order.
pub(crate) fn grid_move_member(state: &Rc<GridLayoutState>, index: usize, delta: i32) {
    let tiles = state.tiles.borrow();
    let Some(group) = tiles.get(index).and_then(grid_tile_group) else {
        return;
    };
    let members = grid_group_members(&tiles, &group);
    let Some(position) = members.iter().position(|&member| member == index) else {
        return;
    };
    let target_position = position as i32 + delta;
    if target_position < 0 || target_position >= members.len() as i32 {
        return;
    }
    let target = members[target_position as usize];
    let current_order = tiles[index].order;
    let target_order = tiles[target].order;
    drop(tiles);
    {
        let mut tiles = state.tiles.borrow_mut();
        tiles[index].order = if current_order == target_order {
            target_order + delta.signum() as i64
        } else {
            target_order
        };
        tiles[target].order = current_order;
    }
    grid_reattach(state);
    grid_refresh_details(state);
    state.notify();
}

pub(crate) fn grid_reattach(state: &Rc<GridLayoutState>) {
    grid_hide_drop_preview(state);
    while let Some(child) = state.canvas.first_child() {
        state.canvas.remove(&child);
    }
    let mut rows = 1i64;
    let mut visible = 0;
    let active_page = state.active_page.get();
    {
        let tiles = state.tiles.borrow();
        let page_count = tiles.iter().map(|tile| tile.page).max().unwrap_or(0).max(active_page) + 1;
        state.page_label.set_text(&format!("Page {} of {}", active_page + 1, page_count));
        for (index, tile) in tiles.iter().enumerate() {
            if tile.page != active_page || tile.locked || grid_tile_is_grouped(&tiles, index) {
                continue;
            }
            visible += 1;
            tile.tile.set_hexpand(true);
            tile.tile.set_vexpand(true);
            tile.overlay.set_hexpand(true);
            tile.overlay.set_vexpand(true);
            state.canvas.attach(
                &tile.overlay,
                tile.cell.col as i32,
                tile.cell.row as i32,
                tile.cell.w as i32,
                tile.cell.h as i32,
            );
            rows = rows.max(tile.cell.row + tile.cell.h);
        }
    }
    if visible == 0 {
        let empty = gtk::Label::builder()
            .label("No cards yet. Use Add widget to start.")
            .css_classes(["dim-label"])
            .margin_top(24)
            .margin_bottom(24)
            .build();
        state
            .canvas
            .attach(&empty, 0, 0, state.profile.columns as i32, 2);
    }
    state
        .canvas
        .set_size_request(-1, rows as i32 * GRID_ROW_UNIT);
    grid_render_groups(state);
}

/// Draw the small tile chips inside every quick-tiles card.
fn grid_render_groups(state: &Rc<GridLayoutState>) {
    let groups: Vec<(usize, String, Vec<GridTile>)> = {
        let tiles = state.tiles.borrow();
        tiles
            .iter()
            .enumerate()
            .filter(|(_, tile)| grid_tile_is_quick_tiles(tile))
            .filter_map(|(index, tile)| {
                let group_id = grid_tile_instance_id(tile)?;
                let members = grid_group_members(&tiles, &group_id)
                    .into_iter()
                    .filter_map(|member| tiles.get(member).cloned())
                    .collect();
                Some((index, group_id, members))
            })
            .collect()
    };
    for (parent, _group_id, members) in groups {
        let row = state.tiles.borrow()[parent].members_row.clone();
        while let Some(child) = row.first_child() {
            row.remove(&child);
        }
        if members.is_empty() {
            let hint = gtk::Label::builder()
                .label("No quick tiles")
                .css_classes(["dim-label", "caption"])
                .build();
            row.append(&hint);
            row.set_visible(true);
            continue;
        }
        for member in members {
            let chip = gtk::Button::new();
            chip.add_css_class("flat");
            chip.set_tooltip_text(Some(&widget_display_name(&member.id)));
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 3);
            let icon = gtk::Image::from_icon_name(widget_icon(&member.id));
            icon.set_pixel_size(16);
            let label = gtk::Label::builder()
                .label(widget_display_name(&member.id))
                .css_classes(["caption"])
                .build();
            line.append(&icon);
            line.append(&label);
            chip.set_child(Some(&line));
            {
                let st = state.clone();
                let id = member.id.clone();
                chip.connect_clicked(move |_| {
                    if let Some(index) = grid_index_of_id(&st, &id) {
                        grid_select(&st, index);
                    }
                });
            }
            {
                let drag = gtk::GestureDrag::new();
                chip.add_controller(drag.clone());
                let st = state.clone();
                let id = member.id.clone();
                let moved = Rc::new(Cell::new(false));
                let moved_begin = moved.clone();
                drag.connect_drag_begin(move |_, _, _| moved_begin.set(false));
                let moved_update = moved.clone();
                drag.connect_drag_update(move |_, dx, dy| {
                    if dx.abs() + dy.abs() > 24.0 {
                        moved_update.set(true);
                    }
                });
                drag.connect_drag_end(move |_, _, _| {
                    if !moved.get() {
                        return;
                    }
                    if let Some(index) = grid_index_of_id(&st, &id) {
                        grid_ungroup_tile(&st, index);
                    }
                });
            }
            row.append(&chip);
        }
        row.set_visible(true);
    }
}

pub(crate) fn grid_update_size_caption(state: &Rc<GridLayoutState>) {
    let text = state
        .selected
        .borrow()
        .and_then(|index| {
            state
                .tiles
                .borrow()
                .get(index)
                .map(|tile| format!("Size: {} x {}", tile.cell.w, tile.cell.h))
        })
        .unwrap_or_default();
    state.size_caption.set_text(&text);
    if let Some(tile) = state
        .selected
        .borrow()
        .and_then(|index| state.tiles.borrow().get(index).cloned())
    {
        if tile.size_badge.is_visible() {
            tile.size_badge
                .set_text(&format!("{} x {}", tile.cell.w, tile.cell.h));
        }
    }
}

pub(crate) fn grid_set_status(state: &Rc<GridLayoutState>, message: &str) {
    state.status.set_text(message);
}

pub(crate) fn grid_update_strips(state: &Rc<GridLayoutState>) {
    let selected = *state.selected.borrow();
    let tiles = state.tiles.borrow();
    for (index, tile) in tiles.iter().enumerate() {
        let selected = selected == Some(index);
        let hidden = tile.locked || grid_tile_is_grouped(&tiles, index);
        tile.right_strip.set_visible(selected && !hidden);
        tile.bottom_strip.set_visible(selected && !hidden);
        tile.corner_strip.set_visible(selected && !hidden);
        tile.chrome.set_visible(selected && !hidden);
        tile.size_badge.set_visible(selected && !hidden);
        if selected && !hidden {
            tile.size_badge
                .set_text(&format!("{} x {}", tile.cell.w, tile.cell.h));
        }
    }
}
pub(crate) fn grid_tile_nix(tile: &GridTile, profile: GridProfile, positioned: bool) -> String {
    let tile_surface = profile.surface;
    let mut fields: Vec<(String, String)> = tile
        .fields
        .iter()
        .filter_map(|field| {
            let value = field.editor.to_nix();
            let name = field.record.segments.last().cloned().unwrap_or_default();
            if field_default(tile_surface, &tile.id, &name)
                .is_some_and(|default| default.trim() == value.trim())
            {
                return None;
            }
            Some((name, value))
        })
        .collect();
    if tile.page > 0 {
        fields.push(("page".to_string(), tile.page.to_string()));
    }
    let enabled = if tile.locked {
        Some(false)
    } else if profile.has_enabled {
        Some(
            tile.enabled
                .as_ref()
                .map(|switch| switch.is_active())
                .unwrap_or(true),
        )
    } else {
        None
    };
    grid_tile_fields_nix(
        &tile.id, tile.order, tile.cell, positioned, enabled, &fields,
    )
}

pub(crate) fn grid_unchanged(state: &GridLayoutState) -> bool {
    let tiles = state.tiles.borrow();
    tiles.len() == state.orig_ids.len()
        && tiles.iter().zip(state.orig_ids.iter()).all(|(tile, id)| {
            tile.id == *id
                && !tile.added
                && tile.order == tile.orig_order
                && tile.cell == tile.orig
                && tile.page == tile.orig_page
                && tile.enabled.as_ref().map(|switch| switch.is_active()) == tile.orig_enabled
                && tile
                    .fields
                    .iter()
                    .all(|field| field.editor.unchanged(&field.orig_value))
                && tile.fields.len() == tile.orig_field_names.len()
                && tile.fields.iter().all(|field| {
                    field
                        .record
                        .segments
                        .last()
                        .is_some_and(|name| tile.orig_field_names.contains(name))
                })
        })
        && state
            .extras
            .iter()
            .all(|(record, editor)| editor.unchanged(&record.value))
}

pub(crate) fn grid_nix(state: &GridLayoutState) -> String {
    let mut parts: Vec<String> = {
        let tiles = state.tiles.borrow();
        tiles
            .iter()
            .enumerate()
            .map(|(index, tile)| {
                grid_tile_nix(
                    tile,
                    state.profile.clone(),
                    !grid_tile_is_grouped(&tiles, index),
                )
            })
            .collect()
    };
    for (record, editor) in &state.extras {
        let name = record.segments.last().cloned().unwrap_or_default();
        parts.push(format!("{} = {};", attr_key(&name), editor.to_nix()));
    }
    format!("{{ {} }}", parts.join(" "))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::OptionSpec;
    use crate::widgets::grid_catalog::card_size;
    use crate::widgets::grid_details::{
        grid_add_tile, grid_delete, grid_resize_step, grid_scaffold_value,
    };

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn grid_builds_cards_and_keeps_geometry_out_of_extras() {
        if gtk::init().is_err() {
            eprintln!("skipping grid runtime check: no display");
            return;
        }
        let record = Record {
            segments: vec!["controlCenterWidgets".into()],
            value: "{ user = { enabled = true; _order = 10; col = 0; row = 0; w = 4; h = 1; }; battery = { enabled = true; _order = 20; col = 4; row = 0; w = 1; h = 1; small = true; }; columns = 8; }".into(),
            ..Record::default()
        };
        let editor = build_grid_configuration(&record, &BuildContext::default());
        let Editor::Grid { state, .. } = editor else {
            panic!("grid control expected");
        };
        let tiles = state.tiles.borrow();
        assert_eq!(tiles.len(), 2);
        assert_eq!(tiles[0].id, "user");
        assert_eq!(tiles[1].id, "battery");
        assert_eq!(tiles[0].fields.len(), 6);
        assert_eq!(tiles[1].fields.len(), 3);
        assert_eq!(tiles[1].fields[0].record.segments, vec!["small"]);
        assert_eq!(state.extras.len(), 1);
        assert_eq!(state.extras[0].0.segments, vec!["columns"]);
        drop(tiles);
        let nix = grid_nix(&state);
        assert!(!nix.contains("batteryStyle"));
        assert!(!nix.contains("background"));
        assert!(nix.contains("small = true"));
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn grid_reattach_mapped_tiles_does_not_abort() {
        if gtk::init().is_err() {
            eprintln!("skipping grid runtime check: no display");
            return;
        }
        let record = Record {
            segments: vec!["controlCenterWidgets".into()],
            value: "{ user = { enabled = true; _order = 10; col = 0; row = 0; w = 4; h = 1; }; battery = { enabled = true; _order = 20; col = 4; row = 0; w = 1; h = 1; }; wifi = { enabled = true; _order = 30; col = 2; row = 1; w = 4; h = 1; }; }".into(),
            ..Record::default()
        };
        let editor = build_grid_configuration(&record, &BuildContext::default());
        let Editor::Grid { root, state } = editor else {
            panic!("grid control expected");
        };
        let window = gtk::Window::new();
        window.set_default_size(900, 700);
        window.set_child(Some(&root));
        window.present();
        pump_main_loop(5);
        let gesture = {
            let tiles = state.tiles.borrow();
            let controllers = tiles[0].tile.observe_controllers();
            let mut found = None;
            for index in 0..controllers.n_items() {
                let Some(object) = controllers.item(index) else {
                    continue;
                };
                if let Ok(gesture) = object.downcast::<gtk::GestureDrag>() {
                    found = Some(gesture);
                    break;
                }
            }
            found.expect("move gesture")
        };
        gesture.emit_by_name::<()>("drag-begin", &[&0.0f64, &0.0f64]);
        pump_main_loop(5);
        for step in 0..24 {
            gesture.emit_by_name::<()>("drag-update", &[&(step as f64), &(step as f64)]);
            pump_main_loop(2);
        }
        gesture.emit_by_name::<()>("drag-end", &[&24.0f64, &24.0f64]);
        pump_main_loop(5);
        window.destroy();
    }

    fn pump_main_loop(iterations: usize) {
        let context = glib::MainContext::default();
        for _ in 0..iterations {
            while context.pending() {
                context.iteration(false);
            }
        }
    }

    #[cfg(feature = "ojuny-widgets")]
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn sysmon_card_builds_a_group_editor_and_writes_nested_config() {
        if gtk::init().is_err() {
            eprintln!("skipping sysmon grid runtime check: no display");
            return;
        }
        let record = Record {
            segments: vec!["dashCards".into()],
            value: "{ sysmon = { _order = 60; col = 3; row = 1; w = 3; h = 3; config = { metrics = [ { device = \"cpu\"; graph = true; on = true; vals = [ \"usage\" \"temp\" ]; } ]; layout = \"bars\"; showHeader = false; barOrientation = \"horizontal\"; barNames = true; barStyle = \"tiles\"; }; }; }".into(),
            ..Record::default()
        };
        let editor = build_grid_configuration(&record, &BuildContext::default());
        let Editor::Grid { state, .. } = editor else {
            panic!("grid control expected");
        };
        {
            let tiles = state.tiles.borrow();
            assert_eq!(tiles.len(), 1);
            assert_eq!(tiles[0].id, "sysmon");
            assert_eq!(tiles[0].fields.len(), 1);
            assert_eq!(tiles[0].fields[0].record.segments, vec!["config"]);
            assert!(matches!(
                tiles[0].fields[0].editor,
                Editor::SysmonConfig { .. }
            ));
        }
        let nix = grid_nix(&state);
        assert!(nix.contains("config = { metrics = ["));
        assert!(nix.contains("barStyle = \"tiles\";"));
        assert!(rnix::Root::parse(&nix).errors().is_empty());
    }

    #[cfg(feature = "ojuny-widgets")]
    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn tone_cards_and_weather_widgets_get_the_four_tone_choices() {
        if gtk::init().is_err() {
            eprintln!("skipping tone runtime check: no display");
            return;
        }
        let dashboard = Record {
            segments: vec!["dashCards".into()],
            value: "{ clock = { _order = 10; col = 2; row = 0; w = 1; h = 1; }; }".into(),
            ..Record::default()
        };
        let editor = build_grid_configuration(&dashboard, &BuildContext::default());
        let Editor::Grid { state, .. } = editor else {
            panic!("grid control expected");
        };
        let tone_choices = {
            let tiles = state.tiles.borrow();
            let field = tiles[0]
                .fields
                .iter()
                .find(|field| field.record.segments.last().map(String::as_str) == Some("tone"))
                .expect("clock tone field");
            let Editor::Dropdown { choices, .. } = &field.editor else {
                panic!("tone dropdown expected");
            };
            choices.clone()
        };
        assert_eq!(
            tone_choices,
            vec![
                "\"\"".to_string(),
                "\"primary\"".to_string(),
                "\"secondary\"".to_string(),
                "\"tertiary\"".to_string()
            ]
        );

        let weather = Record {
            segments: vec!["dashOptions".into(), "weather".into(), "widgets".into()],
            value: "{ humidity = { _order = 10; col = 2; row = 4; w = 1; h = 2; graphics = true; tone = \"\"; }; }".into(),
            ..Record::default()
        };
        let editor = build_grid_configuration(&weather, &BuildContext::default());
        let Editor::Grid { state, .. } = editor else {
            panic!("grid control expected");
        };
        let tiles = state.tiles.borrow();
        let field = tiles[0]
            .fields
            .iter()
            .find(|field| field.record.segments.last().map(String::as_str) == Some("tone"))
            .expect("humidity tone field");
        let Editor::Dropdown { choices, .. } = &field.editor else {
            panic!("tone dropdown expected");
        };
        assert_eq!(choices.len(), 4);
    }

    #[test]
    // INVENTORY: grid.3.2
    fn generic_profile_has_no_catalog_entries() {
        let profile = GridProfile::generic();
        assert!(profile.registry.is_empty());
        assert_eq!(profile.columns, 6);
        assert!(!profile.has_enabled);
    }

    #[cfg(feature = "ojuny-widgets")]
    #[test]
    // INVENTORY: grid.3.1
    fn grid_profiles_resolve_by_path() {
        let cc = GridProfile::for_path("programs.ojuny.dux.controlCenterWidgets").unwrap();
        assert_eq!((cc.columns, cc.has_enabled), (8, true));
        let dash = GridProfile::for_path("desktop.ojuny.dux.dashCards").unwrap();
        assert_eq!((dash.columns, dash.has_enabled), (6, false));
        let weather = GridProfile::for_path("programs.ojuny.dux.weather.widgets").unwrap();
        assert_eq!((weather.columns, weather.has_enabled), (4, false));
        assert!(GridProfile::for_path("a.b").is_none());
    }

    #[cfg(feature = "ojuny-widgets")]
    #[test]
    fn grid_profiles_accept_the_legacy_dms_namespace() {
        assert_eq!(
            GridProfile::for_path("programs.ojuny.dms.controlCenterWidgets")
                .unwrap()
                .columns,
            8
        );
        assert_eq!(
            GridProfile::for_path("desktop.ojuny.dms.dashCards")
                .unwrap()
                .columns,
            6
        );
    }

    fn profile_record(value: &str, spec: OptionSpec) -> Record {
        Record {
            segments: vec!["grid".to_string()],
            value: value.to_string(),
            spec,
            ..Record::default()
        }
    }

    #[test]
    // INVENTORY: grid.3.3
    fn gridcolumns_overrides_the_profile_column_count() {
        let record = profile_record(
            "{ }",
            OptionSpec {
                grid_columns: Some(3),
                ..OptionSpec::default()
            },
        );
        let profile = grid_profile_for(&record);
        assert_eq!(profile.columns, 3);
        let base = grid_profile_for(&profile_record("{ }", OptionSpec::default()));
        assert_eq!(base.columns, 6);
    }

    #[test]
    // INVENTORY: grid.3.4
    fn gridregistry_overrides_the_picker_ids() {
        let record = profile_record(
            "{ }",
            OptionSpec {
                grid_registry: Some(vec!["clock".to_string(), "media".to_string()]),
                ..OptionSpec::default()
            },
        );
        let profile = grid_profile_for(&record);
        assert_eq!(
            &*profile.registry,
            &["clock".to_string(), "media".to_string()]
        );
        assert!(
            grid_profile_for(&profile_record("{ }", OptionSpec::default()))
                .registry
                .is_empty()
        );
    }

    #[test]
    // INVENTORY: grid.3.5
    fn gridenabled_adds_an_enabled_field() {
        let record = profile_record(
            "{ }",
            OptionSpec {
                grid_enabled: true,
                ..OptionSpec::default()
            },
        );
        let profile = grid_profile_for(&record);
        assert!(profile.has_enabled);
        let value = grid_scaffold_value(
            profile,
            "clock",
            10,
            CellRect {
                col: 0,
                row: 0,
                w: 1,
                h: 1,
            },
        );
        assert!(value.contains("enabled = true;"), "{value}");
        assert!(!grid_profile_for(&profile_record("{ }", OptionSpec::default())).has_enabled);
    }

    #[test]
    // INVENTORY: grid.3.6
    fn an_unknown_card_id_defaults_to_1x1() {
        let spec = card_size(GridSurface::Generic, "mystery");
        assert_eq!((spec.w, spec.h), (1, 1));
        let value = grid_scaffold_value(
            GridProfile::generic(),
            "mystery",
            10,
            CellRect {
                col: 0,
                row: 0,
                w: 1,
                h: 1,
            },
        );
        assert!(value.contains("_order = 10;"), "{value}");
        assert!(value.contains("col = 0; row = 0; w = 1; h = 1;"), "{value}");
    }

    #[test]
    // INVENTORY: grid.3.8
    fn gridcolumns_clamps_at_1() {
        let record = profile_record(
            "{ }",
            OptionSpec {
                grid_columns: Some(0),
                ..OptionSpec::default()
            },
        );
        assert_eq!(grid_profile_for(&record).columns, 1);
        let negative = profile_record(
            "{ }",
            OptionSpec {
                grid_columns: Some(-4),
                ..OptionSpec::default()
            },
        );
        assert_eq!(grid_profile_for(&negative).columns, 1);
    }

    #[cfg(feature = "ojuny-widgets")]
    #[test]
    fn control_center_registry_has_new_tiles() {
        let profile = GridProfile::for_path("programs.ojuny.dux.controlCenterWidgets").unwrap();
        for id in ["screenshot", "airplaneMode", "audioOutput", "audioInput"] {
            assert!(profile.registry.iter().any(|entry| entry == id), "missing {id}");
        }
    }

    #[cfg(feature = "ojuny-widgets")]
    #[test]
    // INVENTORY: grid.4.8
    fn only_relatable_ids_can_group() {
        assert!(grid_id_can_group("clock"));
        assert!(grid_id_can_group("nightMode"));
        assert!(!grid_id_can_group("user"));
        assert!(!grid_id_can_group(QUICK_TILES_ID));
        assert!(!grid_id_can_group("brightnessSlider"));
        assert!(!grid_id_can_group("volumeSlider"));
        assert!(!grid_id_can_group("inputVolumeSlider"));
    }

    fn grid_record(path: &str, value: &str) -> Record {
        Record {
            segments: path.split('.').map(str::to_string).collect(),
            value: value.to_string(),
            ..Record::default()
        }
    }

    fn grid_state(record: &Record) -> Rc<GridLayoutState> {
        let editor = build_grid_configuration(record, &BuildContext::default());
        let Editor::Grid { state, .. } = editor else {
            panic!("grid editor expected");
        };
        state
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    fn control_center_pages_preserve_and_emit_page_field() {
        if gtk::init().is_err() {
            eprintln!("skipping grid runtime check: no display");
            return;
        }
        let record = grid_record(
            "controlCenterWidgets",
            "{ user = { enabled = true; _order = 10; col = 0; row = 0; w = 1; h = 1; }; screenshot = { enabled = true; _order = 20; page = 1; col = 0; row = 0; w = 2; h = 1; }; }",
        );
        let state = grid_state(&record);
        assert_eq!(state.tiles.borrow()[1].page, 1);
        let nix = grid_nix(&state);
        assert!(nix.contains("page = 1;"), "{nix}");
        grid_switch_page(&state, 1);
        assert_eq!(state.active_page.get(), 1);
        grid_add_page(&state);
        assert_eq!(state.active_page.get(), 2);
        grid_add_tile(&state, "airplaneMode");
        assert_eq!(state.tiles.borrow().last().unwrap().page, 2);
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: grid.1.1
    // INVENTORY: grid.1.2
    // INVENTORY: grid.1.3
    fn cards_are_added_through_the_picker_once() {
        if gtk::init().is_err() {
            eprintln!("skipping grid runtime check: no display");
            return;
        }
        let record = grid_record(
            "controlCenterWidgets",
            "{ user = { enabled = true; _order = 10; col = 0; row = 0; w = 1; h = 1; }; }",
        );
        let state = grid_state(&record);
        assert_eq!(state.tiles.borrow().len(), 1);
        grid_add_tile(&state, "settings");
        assert_eq!(state.tiles.borrow().len(), 2);
        assert_eq!(*state.selected.borrow(), Some(1));
        assert!(state.details.first_child().is_some());
        grid_add_tile(&state, "settings");
        assert_eq!(state.tiles.borrow().len(), 2);
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: grid.1.4
    fn resize_step_stays_within_the_column_count() {
        if gtk::init().is_err() {
            eprintln!("skipping grid runtime check: no display");
            return;
        }
        let record = grid_record(
            "dashCards",
            "{ clock = { _order = 10; col = 2; row = 0; w = 2; h = 2; }; }",
        );
        let state = grid_state(&record);
        *state.selected.borrow_mut() = Some(0);
        grid_resize_step(&state, 10, 0);
        assert!(state.tiles.borrow()[0].cell.w <= state.profile.columns);
        grid_resize_step(&state, -100, 0);
        assert_eq!(state.tiles.borrow()[0].cell.w, 1);
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: grid.1.5
    // INVENTORY: grid.1.6
    // INVENTORY: grid.1.7
    fn delete_clear_and_reset_change_the_canvas() {
        if gtk::init().is_err() {
            eprintln!("skipping grid runtime check: no display");
            return;
        }
        let record = grid_record(
            "dashCards",
            "{ clock = { _order = 10; col = 0; row = 0; w = 2; h = 2; }; media = { _order = 20; col = 2; row = 0; w = 2; h = 1; }; }",
        );
        let state = grid_state(&record);
        *state.selected.borrow_mut() = Some(0);
        grid_delete(&state);
        assert_eq!(state.tiles.borrow().len(), 1);
        assert_eq!(state.tiles.borrow()[0].id, "media");

        let state = grid_state(&record);
        grid_clear_all(&state);
        assert!(state.tiles.borrow().is_empty());

        let state = grid_state(&record);
        state.tiles.borrow_mut()[0].cell.w = 1;
        grid_reset_layout(&state);
        let size = card_size(state.profile.surface, "clock");
        assert_eq!(state.tiles.borrow()[0].cell.w, size.w);
        assert_eq!(state.tiles.borrow()[0].cell.h, size.h);
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: grid.2.9
    fn a_group_member_is_hidden_only_while_its_parent_exists() {
        if gtk::init().is_err() {
            eprintln!("skipping grid runtime check: no display");
            return;
        }
        let record = grid_record(
            "controlCenterWidgets",
            "{ quickTiles = { instanceId = \"quickTiles-1\"; enabled = true; _order = 10; col = 0; row = 0; w = 2; h = 1; }; nightMode = { enabled = true; _order = 20; group = \"quickTiles-1\"; w = 2; h = 1; }; }",
        );
        let state = grid_state(&record);
        let member = state
            .tiles
            .borrow()
            .iter()
            .position(|tile| tile.id == "nightMode")
            .expect("member");
        assert!(grid_tile_is_grouped(&state.tiles.borrow(), member));
        state
            .tiles
            .borrow_mut()
            .retain(|tile| !grid_tile_is_quick_tiles(tile));
        grid_prune_orphan_groups(&state);
        assert!(grid_tile_group(&state.tiles.borrow()[0]).is_none());
        assert!(!grid_tile_is_grouped(&state.tiles.borrow(), 0));
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: grid.4.7
    fn group_members_are_ordered_by_order_then_index() {
        if gtk::init().is_err() {
            eprintln!("skipping grid runtime check: no display");
            return;
        }
        let record = grid_record(
            "controlCenterWidgets",
            "{ quickTiles = { instanceId = \"quickTiles-1\"; enabled = true; _order = 10; col = 0; row = 0; w = 2; h = 1; }; nightMode = { enabled = true; _order = 30; group = \"quickTiles-1\"; w = 1; h = 1; }; darkMode = { enabled = true; _order = 20; group = \"quickTiles-1\"; w = 1; h = 1; }; idleInhibitor = { enabled = true; _order = 20; group = \"quickTiles-1\"; w = 1; h = 1; }; }",
        );
        let state = grid_state(&record);
        let members = grid_group_members(&state.tiles.borrow(), "quickTiles-1");
        let ids: Vec<String> = members
            .iter()
            .map(|index| state.tiles.borrow()[*index].id.clone())
            .collect();
        assert_eq!(
            ids,
            vec![
                "darkMode".to_string(),
                "idleInhibitor".to_string(),
                "nightMode".to_string()
            ]
        );
    }
}
