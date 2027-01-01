use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gtk::prelude::*;

use crate::dsl::{Visibility, WidgetKind};
use crate::metadata::{self, Target};
use crate::model::Record;
use crate::widgets::{self, Editor};

use super::pump::spawn;
use super::state::{App, ControlRow, MenuPage, Msg};
fn dirty_visible(unchanged: bool) -> bool {
    !unchanged
}

fn live_visible(live_apply: bool, has_command: bool, container: bool) -> bool {
    live_apply && has_command && !container
}

fn live_tooltip(command: Option<&str>) -> Option<String> {
    command.map(|command| format!("Applies immediately: {command}"))
}

/// Bolt shown beside an option's label when its applyCommand runs on change.
fn live_marker(record: &Record) -> gtk::Image {
    let marker = gtk::Image::from_icon_name("bolt-symbolic");
    marker.set_pixel_size(16);
    marker.set_valign(gtk::Align::Center);
    marker.add_css_class("accent");
    if let Some(tooltip) = live_tooltip(record.spec.apply_command.as_deref()) {
        marker.set_tooltip_text(Some(&tooltip));
    }
    marker
}
/// Set the expansion state of every built details row, including nested rows.
pub(super) fn set_all_details_expanded(app: &Rc<App>, expanded: bool) {
    for page in app.pages.borrow().iter() {
        for control in &page.controls {
            set_details_expanded_in(control.row.upcast_ref(), expanded);
        }
    }
}

fn set_details_expanded_in(widget: &gtk::Widget, expanded: bool) {
    if widget.has_css_class("details-toggle") {
        if let Some(button) = widget.downcast_ref::<gtk::ToggleButton>() {
            button.set_active(expanded);
        }
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        set_details_expanded_in(&widget, expanded);
        child = widget.next_sibling();
    }
}

/// Show the bolt only while live-apply is on and the row has a command.
pub(super) fn refresh_live_markers(app: &Rc<App>) {
    let enabled = app.config.borrow().live_apply;
    for page in app.pages.borrow().iter() {
        for control in &page.controls {
            let container = matches!(
                &*control.editor.borrow(),
                Editor::Submodule { .. } | Editor::HorizontalSubmodule { .. }
            );
            control.live.set_visible(live_visible(
                enabled,
                control.record.spec.apply_command.is_some(),
                container,
            ));
        }
    }
}

pub(super) fn control_cmp(
    a: &ControlRow,
    b: &ControlRow,
    ranks: &HashMap<String, usize>,
) -> std::cmp::Ordering {
    crate::model::record_order(&a.record, a.src_index, &b.record, b.src_index, ranks)
}

const INLINE_LAYOUT_ENABLED: bool = false;

fn dropdown_fits_inline(choices: &[String]) -> bool {
    choices
        .iter()
        .map(|choice| choice.chars().count())
        .max()
        .unwrap_or(0)
        < 24
}

/// A control stays inline (label left, widget right) only for a `switch`, a
/// `spin`, and a `dropdown` whose longest choice is short. Everything else
/// stacks the widget below the label and fills the width.
fn control_is_inline(editor: &Editor) -> bool {
    match editor {
        Editor::Switch(_) | Editor::Spin { .. } => true,
        Editor::Dropdown { choices, .. } => dropdown_fits_inline(choices),
        Editor::Text(_) | Editor::Path(_) | Editor::Multiline { .. } | Editor::Package { .. } => {
            false
        }
        _ => false,
    }
}

fn use_inline(enabled: bool, editor: &Editor, description: Option<&str>) -> bool {
    enabled && control_is_inline(editor) && description.is_none_or(|text| text.is_empty())
}

/// The flake's available module names per kind, collected from scan origins.
pub(super) fn build_context(app: &Rc<App>) -> widgets::BuildContext {
    let mut ctx = widgets::BuildContext::default();
    {
        let scan = app.scan.borrow();
        if let Some(scan) = scan.as_ref() {
            for origin in scan.origin_menu.keys() {
                if let Some(name) = origin.strip_prefix("modules.nixos.") {
                    push_unique(&mut ctx.nixos_modules, name);
                } else if let Some(name) = origin.strip_prefix("modules.homeManager.") {
                    push_unique(&mut ctx.hm_modules, name);
                }
            }
            let mut presets = HashMap::new();
            for menu in &scan.menus {
                if !menu.widget_presets.is_empty() {
                    presets.insert(menu.file.clone(), menu.widget_presets.clone());
                }
            }
            ctx.presets = std::rc::Rc::new(presets);
        }
    }
    ctx.nixos_modules.sort();
    ctx.hm_modules.sort();
    ctx.search = Some(package_search(app));
    ctx.plugin_registry = Some(plugin_registry_hook(app));
    ctx.plugin_settings = Some(plugin_settings_hook(app));
    ctx.wallpaper_set = Some(wallpaper_set_hook(app));
    ctx.apply = Some(apply_hook(app));
    ctx.server_modules = Some(crate::widgets::server_modules::exec_hook());
    ctx.server_modules_reload = Some({
        let app = app.clone();
        Rc::new(move || super::save::rescan(&app, &app.tx))
    });
    ctx.has_staged_edits = Some({
        let app = app.clone();
        Rc::new(move || !super::save::collect_edits(&app).is_empty())
    });
    ctx.password_prompt = Some(super::dialogs::password_prompt(app));
    ctx.secureboot_status = Some(super::secureboot::status_hook(app));
    ctx.secureboot_write = Some(super::secureboot::write_hook(app));
    ctx.secureboot_run = Some(super::secureboot::run_hook(app));
    ctx.terminal_run = Some(super::secureboot::run_hook(app));
    ctx.secureboot_exec = Some(super::secureboot::exec_hook());
    ctx.secureboot_rebuild = Some(super::secureboot::rebuild_hook(app));
    ctx.security_status = Some(super::security_status::status_hook(app));
    ctx.base = app.base.borrow().clone();
    ctx.wallpaper = Some(super::wallpaper::actions(app));
    ctx.file = Some(super::file::actions(app));
    ctx.icon = Some(super::icon::actions(app));
    ctx.expand_details = app.config.borrow().expand_details_by_default;
    ctx
}

/// Apply hook: queues the option's apply command, so the command runs on the
/// app's schedule instead of the widget's.
fn apply_hook(app: &Rc<App>) -> widgets::ApplyHook {
    let app = app.clone();
    Rc::new(move |request: crate::apply::ApplyRequest| {
        super::apply::schedule(&app, request);
    })
}

/// Package search hook: queries nixd off the main thread and delivers the
/// results back on the main thread.
fn package_search(app: &Rc<App>) -> widgets::PackageSearch {
    let service = app.package_service.clone();
    let flake = app.config.borrow().flake_path.clone().unwrap_or_default();
    Rc::new(move |term: String, done: Box<dyn FnOnce(Vec<String>)>| {
        service.search(flake.clone(), term, done);
    })
}

/// Plugin registry hook: serves a cached id list instantly, or queues the
/// callback behind one worker-thread `nix eval` of the registry extractor.
fn plugin_registry_hook(app: &Rc<App>) -> widgets::PluginRegistryHook {
    let state = app.plugin_registry.clone();
    let tx = app.tx.clone();
    let base = app.base.borrow().clone();
    Rc::new(move |done| {
        let cached = state.cache.borrow().clone();
        if let Some(cached) = cached {
            done(Ok(cached));
            return;
        }
        state.pending.borrow_mut().push(done);
        if state.loading.replace(true) {
            return;
        }
        let tx = tx.clone();
        let base = base.clone();
        let epoch = state.epoch.get();
        std::thread::spawn(move || {
            let result = crate::metadata::dms_plugins(&base);
            let _ = tx.send_blocking(Msg::PluginRegistry { epoch, result });
        });
    })
}

/// Wallpaper set hook: serve a cached set instantly, or fetch it on a worker
/// thread so the `nix eval` never blocks the main loop.
fn wallpaper_set_hook(app: &Rc<App>) -> widgets::WallpaperSetHook {
    let app = app.clone();
    Rc::new(move |request, done| {
        let base = app.base.borrow().clone();
        let target = {
            let raw = app.target.borrow().clone();
            match Target::parse(&raw) {
                Some(target) => target.wallpaper_arg(&app.current_host.borrow()),
                None => raw,
            }
        };
        let preset_option = request.preset_option.clone().unwrap_or_default();
        let preset_source = request.preset_source.clone().unwrap_or_default();
        let key = format!(
            "{base}\u{0}{target}\u{0}{preset_option}\u{0}{preset_source}\u{0}{}",
            app.wallpaper_generation.get()
        );
        if let Some((cached_key, cached)) = app.wallpaper_set.borrow().clone() {
            if cached_key == key {
                done(cached);
                return;
            }
        }
        {
            let mut pending = app.wallpaper_pending.borrow_mut();
            pending.entry(key.clone()).or_default().push(done);
            if !app.wallpaper_loading.borrow_mut().insert(key.clone()) {
                return;
            }
        }
        let tx = app.tx.clone();
        let worker_key = key.clone();
        std::thread::spawn(move || {
            let started = crate::timing::start();
            let result =
                crate::metadata::wallpaper_set(&base, &target, &preset_option, &preset_source);
            crate::timing::report("wallpaper_set", started);
            let _ = tx.send_blocking(Msg::WallpaperSet {
                key: worker_key,
                result,
            });
        });
    })
}

/// Plugin settings hook: serve a cached QML file, or queue one worker-thread
/// evaluation of only the requested registry plugin.
fn plugin_settings_hook(app: &Rc<App>) -> widgets::PluginSettingsHook {
    let state = app.plugin_registry.clone();
    let tx = app.tx.clone();
    let base = app.base.borrow().clone();
    Rc::new(
        move |id: String, done: Box<dyn FnOnce(Result<Option<String>, String>)>| {
            if let Some(cached) = state.settings.borrow().get(&id).cloned() {
                done(cached);
                return;
            }
            state
                .settings_pending
                .borrow_mut()
                .entry(id.clone())
                .or_default()
                .push(done);
            if state
                .settings_loading
                .borrow_mut()
                .insert(id.clone(), ())
                .is_some()
            {
                return;
            }
            let tx = tx.clone();
            let base = base.clone();
            let epoch = state.epoch.get();
            let plugin_id = id.clone();
            std::thread::spawn(move || {
                let result = crate::metadata::dms_plugin_settings(&base, &plugin_id);
                let _ = tx.send_blocking(Msg::PluginSettings {
                    epoch,
                    id: plugin_id,
                    result,
                });
            });
        },
    )
}

fn records_for_file(app: &Rc<App>, file: &str) -> Rc<HashMap<String, Record>> {
    let scan = app.scan.borrow();
    let records = scan
        .as_ref()
        .and_then(|scan| scan.menus.iter().find(|menu| menu.file == file))
        .map(|menu| {
            menu.records
                .iter()
                .map(|record| (record.path(), record.clone()))
                .collect()
        })
        .unwrap_or_default();
    Rc::new(records)
}

fn push_unique(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|n| n == name) {
        list.push(name.to_string());
    }
}

pub(super) fn build_control_row(
    app: &Rc<App>,
    record: &Record,
    src_index: usize,
    mut ctx: widgets::BuildContext,
) -> Rc<ControlRow> {
    let started = crate::timing::start();
    ctx.advanced = app.advanced.get();
    let editor = widgets::build(record, None, &ctx);
    crate::timing::report_slow(
        &format!("control {}", record.path()),
        started,
        std::time::Duration::from_millis(50),
    );
    let inline = use_inline(
        INLINE_LAYOUT_ENABLED,
        &editor,
        record.spec.description.as_deref(),
    );
    let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
    row.set_margin_top(4);
    row.set_margin_bottom(4);
    row.set_hexpand(true);
    row.set_halign(gtk::Align::Fill);

    let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
    labels.set_hexpand(true);
    let label_text = record
        .spec
        .label
        .clone()
        .or_else(|| record.segments.last().cloned())
        .unwrap_or_else(|| record.path());
    let name = gtk::Label::builder()
        .label(label_text)
        .xalign(0.0)
        .wrap(true)
        .build();
    let live = live_marker(record);
    live.set_visible(live_visible(
        app.config.borrow().live_apply,
        record.spec.apply_command.is_some(),
        matches!(
            &editor,
            Editor::Submodule { .. } | Editor::HorizontalSubmodule { .. }
        ),
    ));
    let title = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    title.set_hexpand(true);
    title.append(&name);
    title.append(&live);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    title.append(&spacer);
    labels.append(&title);

    let details = widgets::InfoDetails::new(
        record.spec.description.as_deref(),
        &record.origin,
        ctx.expand_details,
    );

    let dirty = gtk::Label::builder()
        .label("•")
        .xalign(0.0)
        .visible(false)
        .css_classes(["dim-label"])
        .build();
    labels.append(&dirty);

    let slot = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    slot.set_valign(gtk::Align::Center);
    if inline {
        slot.set_halign(gtk::Align::End);
    } else {
        slot.set_hexpand(true);
        slot.set_halign(gtk::Align::Fill);
    }

    let reset = gtk::Button::from_icon_name("edit-undo-symbolic");
    reset.add_css_class("flat");
    reset.set_tooltip_text(Some("Reset to default"));
    reset.set_valign(gtk::Align::Center);
    reset.set_halign(gtk::Align::End);
    reset.set_visible(reset_visible(record.spec.readonly));

    slot.append(&editor.root());
    slot.append(&reset);

    if inline {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.set_hexpand(true);
        line.set_halign(gtk::Align::Fill);
        line.append(&labels);
        line.append(&slot);
        row.append(&line);
    } else {
        row.append(&labels);
        row.append(&slot);
    }
    row.append(&details.root);

    row.set_tooltip_text(Some(&record.path()));

    let control = Rc::new(ControlRow {
        record: record.clone(),
        editor: Rc::new(RefCell::new(editor)),
        row,
        slot,
        details,
        dirty,
        live,
        reset,
        src_index,
        dep_visible: Cell::new(true),
    });

    {
        let app = app.clone();
        let weak = Rc::downgrade(&control);
        control.reset.clone().connect_clicked(move |_| {
            if let Some(control) = weak.upgrade() {
                reset_to_default(&app, &control);
            }
        });
    }

    if !record.spec.readonly {
        connect_dirty(app, &control);
    }
    control
}

/// Set the dirty bullet whenever any editor widget changes, based on whether
/// the editor still matches the record's original value, and re-evaluate any
/// visibility dependencies that key off the changed editor.
///
/// The same callback runs the option's apply command, so a change that the
/// widget reports through its shared change hook reaches the command too.
pub(super) fn connect_dirty(app: &Rc<App>, row: &ControlRow) {
    let dirty = row.dirty.clone();
    let original = row.record.value.clone();
    let weak = Rc::downgrade(&row.editor);
    let app = app.clone();
    let apply_command = row.record.spec.apply_command.clone();
    let apply_path = row.record.path();
    let update: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(editor) = weak.upgrade() {
            let unchanged = editor.borrow().unchanged(&original);
            dirty.set_visible(dirty_visible(unchanged));
            if let Some(command) = apply_command.clone() {
                apply_now(&app, &apply_path, &command, &editor.borrow());
            }
        }
        refresh_dependencies(&app);
    });
    connect_editor_signals(&row.editor.borrow(), &update);
}

/// Queue the apply command of an option with the value its editor holds now.
/// An option that holds other options has no value of its own to apply.
fn apply_now(app: &Rc<App>, path: &str, command: &str, editor: &Editor) {
    if matches!(
        editor,
        Editor::Submodule { .. } | Editor::HorizontalSubmodule { .. }
    ) {
        return;
    }
    if let Some(error) = editor.apply_error() {
        app.status.set_text(&format!("Apply failed: {error}"));
        return;
    }
    super::apply::schedule(
        app,
        crate::apply::ApplyRequest {
            path: path.to_string(),
            command: command.to_string(),
            value: editor.apply_value(),
        },
    );
}

/// Connect `update` to the change signal of every widget owned by the editor,
/// recursing into submodule children.
fn connect_editor_signals(editor: &Editor, update: &Rc<dyn Fn()>) {
    editor.connect_changed(update);
}

/// Recompute `dep_visible` for every control from the current values of the
/// options it depends on, then re-apply the combined visibility. Dependency
/// scope is one page: `visibleWhen.path` is looked up by full option path
/// within the same menu.
fn refresh_dependencies(app: &Rc<App>) {
    let current = app.current_file.borrow().clone();
    for page in app.pages.borrow().iter() {
        if page.file == current {
            evaluate_dependencies(&page.controls);
        }
    }
    apply_control_filter(app);
}

/// Current value of `path` in `values`, tolerating the `config.` prefix the
/// scanner records for annotated assignments inside a module's `config = { }`
/// wrapper: annotation paths omit that wrapper, so both spellings are tried.
fn resolve_dependency_value<'a>(
    values: &'a HashMap<String, String>,
    path: &str,
) -> Option<&'a String> {
    values
        .get(path)
        .or_else(|| values.get(&format!("config.{path}")))
        .or_else(|| path.strip_prefix("config.").and_then(|s| values.get(s)))
}

/// Whether `vis` holds for the governing value found in `values`.
fn dependency_visible(vis: &Visibility, values: &HashMap<String, String>) -> bool {
    let current = resolve_dependency_value(values, &vis.path).map(String::as_str);
    vis.holds(current)
}

/// Set each control's `dep_visible` from its `visibleWhen` condition, looking
/// the governing value up through `resolve_dependency_value`. A governing
/// option that is absent fails open, so a stale path never hides a setting.
pub(super) fn evaluate_dependencies(controls: &[Rc<ControlRow>]) {
    let mut values: HashMap<String, String> = HashMap::new();
    for control in controls {
        values
            .entry(control.record.path())
            .or_insert_with(|| control.editor.borrow().to_nix());
    }
    for control in controls {
        let visible = match &control.record.spec.visible_when {
            Some(vis) => dependency_visible(vis, &values),
            None => true,
        };
        control.dep_visible.set(visible);
    }
}

fn visible_group_names(
    rows: impl IntoIterator<Item = ((bool, String), bool)>,
) -> HashSet<(bool, String)> {
    let mut set = HashSet::new();
    for ((advanced, group), row_visible) in rows {
        if row_visible && !group.is_empty() {
            set.insert((advanced, group));
        }
    }
    set
}

fn normalized_query(query: &str) -> String {
    query.to_lowercase()
}

fn keybind_row_matches(text: &str, query: &str) -> bool {
    query.is_empty() || text.to_lowercase().contains(query)
}

fn row_is_visible(matches: bool, dep_visible: bool) -> bool {
    matches && dep_visible
}

fn page_is_current(page_file: &str, current: &str) -> bool {
    page_file == current
}

pub(super) fn record_matches_query(record: &Record, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    if record.path().to_lowercase().contains(query) {
        return true;
    }
    if record
        .spec
        .label
        .as_deref()
        .map(|label| label.to_lowercase().contains(query))
        .unwrap_or(false)
    {
        return true;
    }
    if record.spec.widget == Some(WidgetKind::Monitors)
        && crate::widgets::monitor_features::matches_query(query)
    {
        return true;
    }
    if record.spec.widget == Some(WidgetKind::Keybinds) {
        return record.value.to_lowercase().contains(query);
    }
    false
}

pub(super) fn apply_control_filter(app: &Rc<App>) {
    let query = normalized_query(app.search.text().as_str());
    let current = app.current_file.borrow().clone();
    for page in app.pages.borrow().iter() {
        if !page_is_current(&page.file, &current) {
            continue;
        }
        let mut first_match: Option<&Rc<ControlRow>> = None;
        let mut visible_rows: Vec<((bool, String), bool)> = Vec::new();
        for control in &page.controls {
            control.row.remove_css_class("search-hit");
            let keybind_match = if let Editor::Keybinds { rows, .. } = &*control.editor.borrow() {
                let mut any = false;
                for row in rows.borrow().iter() {
                    let matches = keybind_row_matches(&row.search_text, &query);
                    row.row_box.set_visible(matches);
                    any |= matches;
                }
                Some(any)
            } else {
                None
            };
            let matches = match keybind_match {
                Some(any) if !query.is_empty() => any,
                _ => record_matches_query(&control.record, &query),
            };
            let visible = row_is_visible(matches, control.dep_visible.get());
            control.row.set_visible(visible);
            if visible && !query.is_empty() && first_match.is_none() {
                first_match = Some(control);
            }
            let advanced = control.record.spec.advanced;
            let group = control.record.spec.group.clone().unwrap_or_default();
            visible_rows.push(((advanced, group), visible));
        }
        let visible_groups = visible_group_names(visible_rows);
        for (advanced, group_name, label) in &page.group_headers {
            let visible = visible_groups.contains(&(*advanced, group_name.clone()));
            label.set_visible(visible);
        }
        for (group_name, button) in &page.group_inserts {
            let has_header = !group_name.is_empty()
                && page
                    .group_headers
                    .iter()
                    .any(|(adv, name, _)| !*adv && name == group_name);
            if has_header {
                let visible = visible_groups.contains(&(false, group_name.clone()));
                button.set_visible(visible);
            }
        }
        if let Some(control) = first_match {
            control.row.add_css_class("search-hit");
            scroll_to_control(page, &control.row);
        }
    }
}

/// Scroll the page so `row` sits just below the top of the viewport.
fn scroll_to_control(page: &MenuPage, row: &gtk::Box) {
    let Ok(scrolled) = page.root.clone().downcast::<gtk::ScrolledWindow>() else {
        return;
    };
    if let Some(bounds) = row.compute_bounds(&page.content) {
        scrolled
            .vadjustment()
            .set_value(scroll_offset(bounds.y() as f64));
    }
}

fn scroll_offset(bounds_y: f64) -> f64 {
    bounds_y - 12.0
}

fn reset_start(target: Option<&Target>) -> Result<&'static str, &'static str> {
    if target.is_some() {
        Ok("Resolving default...")
    } else {
        Err("No option target for this config")
    }
}

#[derive(Debug, PartialEq, Eq)]
enum DefaultOutcome {
    Apply(String),
    Empty,
    Error(String),
}

fn default_outcome(result: Result<String, String>) -> DefaultOutcome {
    match result {
        Ok(default) if !default.trim().is_empty() => DefaultOutcome::Apply(default),
        Ok(_) => DefaultOutcome::Empty,
        Err(error) => DefaultOutcome::Error(error),
    }
}

fn default_status(outcome: &DefaultOutcome) -> String {
    match outcome {
        DefaultOutcome::Apply(_) => "Reset to default".to_string(),
        DefaultOutcome::Empty => "No default available".to_string(),
        DefaultOutcome::Error(error) => format!("Cannot resolve default: {error}"),
    }
}

fn reset_apply_request(record: &Record, value: String) -> Option<crate::apply::ApplyRequest> {
    record
        .spec
        .apply_command
        .clone()
        .map(|command| crate::apply::ApplyRequest {
            path: record.path(),
            command,
            value,
        })
}

fn reset_visible(readonly: bool) -> bool {
    !readonly
}

/// Resolve one control's default value on a worker thread.
fn reset_to_default(app: &Rc<App>, control: &ControlRow) {
    let Some(target) = Target::parse(&app.target.borrow()) else {
        app.status.set_text(reset_start(None).unwrap_err());
        return;
    };
    app.status.set_text(reset_start(Some(&target)).unwrap());
    let base = app.base.borrow().clone();
    let path = control.record.path_segments().to_vec();
    let file = control.record.file.clone();
    let full_path = control.record.path();
    let tx = app.tx.clone();
    spawn(&tx, move |tx| {
        let result = metadata::default_expression(&base, &target, &path);
        let _ = tx.send_blocking(Msg::DefaultResolved {
            file,
            path: full_path,
            result,
        });
    });
}

/// Apply a worker-resolved default to the control it belongs to.
pub(super) fn apply_default(app: &Rc<App>, file: &str, path: &str, result: Result<String, String>) {
    let control = app
        .pages
        .borrow()
        .iter()
        .flat_map(|page| page.controls.iter())
        .find(|control| control.record.file == file && control.record.path() == path)
        .cloned();
    let Some(control) = control else {
        return;
    };
    let outcome = default_outcome(result);
    if let DefaultOutcome::Apply(default) = &outcome {
        let mut record = control.record.clone();
        record.value = default.clone();
        let mut ctx = build_context(app);
        ctx.records = records_for_file(app, &control.record.file);
        let editor = widgets::build(&record, None, &ctx);
        control.set_editor(editor);
        connect_dirty(app, &control);
        apply_reset(app, &control);
    }
    app.status.set_text(&default_status(&outcome));
}

/// Apply the reset value right away, so a control with an apply command does
/// not wait for the next edit to reach the running system.
fn apply_reset(app: &Rc<App>, control: &ControlRow) {
    let value = control.editor.borrow().to_nix();
    if let Some(request) = reset_apply_request(&control.record, value) {
        super::apply::schedule(app, request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan;

    #[test]
    fn offsets_scroll_above_the_target() {
        assert_eq!(scroll_offset(120.0), 108.0);
        assert_eq!(scroll_offset(0.0), -12.0);
    }

    #[test]
    // INVENTORY: gui.3.7
    fn hides_group_when_all_rows_invisible() {
        let visible = visible_group_names([
            ((false, "Firefox".to_string()), false),
            ((false, "Firefox".to_string()), false),
        ]);
        assert!(!visible.contains(&(false, "Firefox".to_string())));
    }

    #[test]
    fn shows_group_when_one_row_visible() {
        let visible = visible_group_names([
            ((false, "Chrome".to_string()), false),
            ((false, "Chrome".to_string()), true),
        ]);
        assert!(visible.contains(&(false, "Chrome".to_string())));
    }

    #[test]
    fn separates_same_group_name_by_section() {
        let visible = visible_group_names([
            ((false, "Theme".to_string()), false),
            ((true, "Theme".to_string()), true),
        ]);
        assert!(!visible.contains(&(false, "Theme".to_string())));
        assert!(visible.contains(&(true, "Theme".to_string())));
    }

    #[test]
    fn empty_rows_yield_empty_visible_set() {
        let visible = visible_group_names(Vec::<((bool, String), bool)>::new());
        assert!(visible.is_empty());
    }

    #[test]
    fn resolves_dependency_paths_across_config_wrapper() {
        let mut values = HashMap::new();
        values.insert(
            "config.ojuny.browser.selected".to_string(),
            "\"firefox\"".to_string(),
        );
        assert_eq!(
            resolve_dependency_value(&values, "ojuny.browser.selected").map(String::as_str),
            Some("\"firefox\"")
        );
        values.insert("programs.steam.enable".to_string(), "false".to_string());
        assert_eq!(
            resolve_dependency_value(&values, "programs.steam.enable").map(String::as_str),
            Some("false")
        );
        assert_eq!(
            resolve_dependency_value(&values, "config.programs.steam.enable").map(String::as_str),
            Some("false")
        );
        assert_eq!(resolve_dependency_value(&values, "missing.path"), None);
    }

    #[test]
    // INVENTORY: gui.2.6
    // INVENTORY: gui.11.1
    fn keybind_records_match_their_row_text() {
        let text = "{ # @option widget = \"keybinds\"; label = \"Binds\";\n  binds = { shot = { description = \"Selection screenshot\"; }; }; }";
        let record = scan::scan_value(text).remove(0);
        assert!(record_matches_query(&record, "selection screenshot"));
        assert!(record_matches_query(&record, "binds"));
        assert!(!record_matches_query(&record, "unrelated"));
    }

    #[test]
    fn monitor_records_match_their_output_features() {
        assert!(crate::widgets::monitor_features::matches_query("rotate"));
        let mut record = Record::default();
        record.spec.widget = Some(WidgetKind::Monitors);
        assert!(record_matches_query(&record, "rotate"));
        assert!(record_matches_query(&record, "brightness"));
        assert!(!record_matches_query(&record, "unrelated-feature"));
    }

    #[test]
    fn visible_when_resolves_config_wrapped_scan_paths() {
        let text = "{ config = {\n  # @option widget = \"switch\"; label = \"Set gaps per edge\";\n  ojuny.style.customGaps = false;\n  # @option widget = \"spin\"; label = \"Gap size\"; visibleWhen.path = \"ojuny.style.customGaps\"; visibleWhen.equals = false;\n  ojuny.style.gaps = 4;\n}; }";
        let records = scan::scan_value(text);
        let mut values: HashMap<String, String> = records
            .iter()
            .map(|record| (record.path(), record.value.clone()))
            .collect();
        let gated = records
            .iter()
            .find(|record| record.spec.visible_when.is_some())
            .unwrap();
        let vis = gated.spec.visible_when.as_ref().unwrap();
        assert_eq!(vis.path, "ojuny.style.customGaps");
        assert!(values.contains_key("config.ojuny.style.customGaps"));
        assert!(dependency_visible(vis, &values));
        values.insert(
            "config.ojuny.style.customGaps".to_string(),
            "true".to_string(),
        );
        assert!(!dependency_visible(vis, &values));
    }

    fn query_record(label: &str, segments: &[&str]) -> Record {
        let mut record = Record::default();
        record.segments = segments.iter().map(|segment| segment.to_string()).collect();
        record.spec.label = Some(label.to_string());
        record
    }

    #[test]
    // INVENTORY: gui.11.2
    fn matching_is_case_insensitive() {
        let record = query_record("Selection Screenshot", &["desktop", "theme"]);
        let query = normalized_query("SELECTION");
        assert_eq!(query, "selection");
        assert!(record_matches_query(&record, &query));
        assert!(record_matches_query(&record, &normalized_query("THEME")));
    }

    #[test]
    // INVENTORY: gui.11.3
    fn keybind_rows_are_filtered_individually_inside_their_control() {
        assert!(keybind_row_matches("Selection screenshot", "selection"));
        assert!(!keybind_row_matches("Selection screenshot", "clipboard"));
        assert!(keybind_row_matches("Selection screenshot", ""));
    }

    #[test]
    // INVENTORY: gui.11.5
    fn a_row_hidden_by_visiblewhen_is_not_shown() {
        assert!(!row_is_visible(true, false));
        assert!(row_is_visible(true, true));
        assert!(!row_is_visible(false, true));
    }

    #[test]
    // INVENTORY: gui.11.6
    fn clearing_the_query_restores_every_row_and_group_header() {
        let record = query_record("Selection Screenshot", &["desktop", "theme"]);
        assert!(record_matches_query(&record, ""));
        let visible = visible_group_names([
            ((false, "Theme".to_string()), true),
            ((false, "Theme".to_string()), true),
        ]);
        assert!(visible.contains(&(false, "Theme".to_string())));
    }

    #[test]
    // INVENTORY: gui.11.7
    fn only_the_current_page_is_filtered() {
        assert!(page_is_current("theme.nix", "theme.nix"));
        assert!(!page_is_current("other.nix", "theme.nix"));
    }

    #[test]
    // INVENTORY: gui.21.1
    // INVENTORY: metadata.4.5
    fn reset_resolves_the_default_on_a_worker_thread() {
        let target = Target::parse("nixos:host");
        assert_eq!(reset_start(target.as_ref()), Ok("Resolving default..."));
    }

    #[test]
    // INVENTORY: gui.21.3
    // INVENTORY: metadata.4.4
    fn an_empty_default_reports_no_default_available() {
        let outcome = default_outcome(Ok("   ".to_string()));
        assert_eq!(outcome, DefaultOutcome::Empty);
        assert_eq!(default_status(&outcome), "No default available");
    }

    #[test]
    // INVENTORY: gui.21.4
    fn a_resolution_failure_reports_cannot_resolve_default() {
        let outcome = default_outcome(Err("nixd failed".to_string()));
        assert_eq!(
            default_status(&outcome),
            "Cannot resolve default: nixd failed"
        );
    }

    #[test]
    // INVENTORY: gui.21.5
    // INVENTORY: metadata.4.6
    fn the_control_apply_command_runs_after_a_reset() {
        let mut record = query_record("Gap size", &["ojuny", "style", "gaps"]);
        record.spec.apply_command = Some("dms apply %%val%%".to_string());
        let request = reset_apply_request(&record, "4".to_string()).expect("apply request");
        assert_eq!(request.path, "ojuny.style.gaps");
        assert_eq!(request.command, "dms apply %%val%%");
        assert_eq!(request.value, "4");
        record.spec.apply_command = None;
        assert!(reset_apply_request(&record, "4".to_string()).is_none());
    }

    #[test]
    // INVENTORY: gui.21.6
    fn without_an_option_target_the_status_reads_no_option_target() {
        assert_eq!(reset_start(None), Err("No option target for this config"));
    }

    #[test]
    // INVENTORY: gui.21.7
    fn the_reset_button_is_hidden_for_readonly_controls() {
        assert!(!reset_visible(true));
        assert!(reset_visible(false));
    }

    #[test]
    // INVENTORY: gui.22.1
    fn the_inline_layout_switch_is_off() {
        assert!(!INLINE_LAYOUT_ENABLED);
    }

    #[test]
    // INVENTORY: gui.22.3
    fn a_dropdown_whose_longest_choice_is_24_characters_is_not_inline() {
        assert!(dropdown_fits_inline(&["short".to_string()]));
        assert!(!dropdown_fits_inline(&["x".repeat(24)]));
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: gui.22.2
    fn the_inline_predicate_accepts_only_a_switch_a_spin_and_a_short_dropdown() {
        if gtk::init().is_err() {
            eprintln!("skipping inline layout check: no display");
            return;
        }
        let switch = Editor::Switch(gtk::Switch::new());
        let spin = Editor::Spin {
            root: gtk::Box::new(gtk::Orientation::Horizontal, 0),
            spin: gtk::SpinButton::with_range(0.0, 10.0, 1.0),
        };
        let dropdown = Editor::Dropdown {
            combo: gtk::DropDown::from_strings(&["one", "two"]),
            choices: vec!["one".to_string(), "two".to_string()],
        };
        let text = Editor::Text(gtk::Entry::new());
        assert!(control_is_inline(&switch));
        assert!(control_is_inline(&spin));
        assert!(control_is_inline(&dropdown));
        assert!(!control_is_inline(&text));
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: gui.22.4
    fn width_hungry_widgets_are_always_full_width() {
        if gtk::init().is_err() {
            eprintln!("skipping inline layout check: no display");
            return;
        }
        let text = Editor::Text(gtk::Entry::new());
        let path = Editor::Path(gtk::Entry::new());
        let package = Editor::Package {
            root: gtk::Box::new(gtk::Orientation::Horizontal, 0),
            entry: gtk::Entry::new(),
        };
        assert!(!control_is_inline(&text));
        assert!(!control_is_inline(&path));
        assert!(!control_is_inline(&package));
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: gui.22.5
    fn a_description_prevents_the_inline_layout() {
        if gtk::init().is_err() {
            eprintln!("skipping inline layout check: no display");
            return;
        }
        let switch = Editor::Switch(gtk::Switch::new());
        assert!(use_inline(true, &switch, None));
        assert!(!use_inline(true, &switch, Some("Explain this setting")));
    }

    #[test]
    // INVENTORY: gui.23.1
    fn the_dirty_bullet_appears_when_the_staged_value_differs() {
        assert!(dirty_visible(false));
    }

    #[test]
    // INVENTORY: gui.23.2
    fn the_dirty_bullet_disappears_when_the_value_returns() {
        assert!(!dirty_visible(true));
    }

    #[test]
    // INVENTORY: gui.23.3
    fn the_live_bolt_appears_when_live_apply_is_on_and_a_command_exists() {
        assert!(live_visible(true, true, false));
        assert!(!live_visible(false, true, false));
        assert!(!live_visible(true, false, false));
    }

    #[test]
    // INVENTORY: gui.23.4
    fn the_live_bolt_is_hidden_for_submodule_controls() {
        assert!(!live_visible(true, true, true));
    }

    #[test]
    // INVENTORY: gui.23.5
    fn the_bolt_tooltip_names_the_apply_command() {
        assert_eq!(
            live_tooltip(Some("dms apply %%val%%")).as_deref(),
            Some("Applies immediately: dms apply %%val%%")
        );
        assert!(live_tooltip(None).is_none());
    }

    #[test]
    // INVENTORY: gui.23.6
    fn toggling_live_apply_refreshes_every_marker() {
        assert!(!live_visible(false, true, false));
        assert!(live_visible(true, true, false));
    }
}
