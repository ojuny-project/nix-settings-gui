use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use crate::edit;
use crate::flake_inputs::{self, DeclaredInput, FlakeInput, InputDocument};
use crate::flake_lock;
use crate::flake_update::{self, InputState, InputStatus};

use super::nixpkgs::{format_time, short_rev};
use super::pump::{show_error, spawn};
use super::state::{App, Msg};
use crate::nixpkgs as nixpkgs_model;

pub(super) const INPUTS_PAGE: &str = "__flake_inputs";
pub(super) const INPUTS_LABEL: &str = "Flake Inputs";

pub(super) fn flake_icon_name() -> Option<String> {
    let display = gtk::gdk::Display::default()?;
    let theme = gtk::IconTheme::for_display(&display);
    [
        "nix-snowflake-symbolic",
        "nix-symbolic",
        "nix",
        "application-x-nix",
        "package-x-generic-symbolic",
    ]
    .into_iter()
    .find(|name| theme.has_icon(name))
    .map(str::to_string)
}

pub(super) fn flake_icon_image() -> Option<gtk::Image> {
    flake_icon_name().map(|name| gtk::Image::from_icon_name(&name))
}

pub(super) fn flake_file(app: &Rc<App>) -> String {
    Path::new(&app.base.borrow().clone())
        .join("flake.nix")
        .display()
        .to_string()
}

fn non_empty(text: String) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn no_flake_status(base: &str) -> Option<&'static str> {
    base.is_empty().then_some("No flake directory open")
}

pub(super) fn checking_status(name: &str, index: usize, total: usize) -> String {
    format!("Checking {name} ({index}/{total})")
}

fn request_cancel(cancel: Option<&AtomicBool>) -> Option<&'static str> {
    cancel.map(|cancel| {
        cancel.store(true, Ordering::Relaxed);
        "Cancelling update check..."
    })
}

pub(super) fn check_done_status(cancelled: bool, errors: usize, updates: usize) -> String {
    if cancelled {
        "Update check cancelled".to_string()
    } else if errors > 0 {
        format!("{errors} flake input check(s) failed, {updates} update(s) available")
    } else if updates == 0 {
        "Flake inputs are up to date".to_string()
    } else {
        format!("{updates} flake input update(s) available")
    }
}

fn check_deadline(total: usize) -> Duration {
    flake_update::CHECK_TIMEOUT * total as u32 + Duration::from_secs(10)
}

pub(super) fn updated_status(name: &str) -> String {
    format!("Updated {name}")
}

pub(super) fn updated_all_status(count: usize) -> String {
    format!("Updated {count} flake input(s)")
}

pub(super) fn save_outcome(result: &Result<(), String>) -> (&'static str, bool) {
    match result {
        Ok(()) => ("Flake inputs saved", true),
        Err(_) => ("Flake input save failed", false),
    }
}

fn begin_save(
    checks: &RefCell<HashMap<String, Result<InputStatus, String>>>,
    epoch: &Cell<u64>,
    checking: &Cell<bool>,
    cancel: &RefCell<Option<Arc<AtomicBool>>>,
) -> u64 {
    checks.borrow_mut().clear();
    let next = epoch.get() + 1;
    epoch.set(next);
    checking.set(false);
    cancel.borrow_mut().take();
    next
}

fn apply_locked_input(status: &mut InputStatus, locked: &flake_lock::LockedInput) {
    status.current_rev = locked.rev.clone();
    status.current_date = locked.last_modified;
    if let Some(remote) = &status.remote_rev {
        status.state = match &status.current_rev {
            Some(current) if current == remote => InputState::UpToDate,
            Some(_) => InputState::UpdateAvailable,
            None => InputState::NotLocked,
        };
    }
}

fn missing_warning_tooltip(missing: &[DeclaredInput]) -> Option<String> {
    if missing.is_empty() {
        return None;
    }
    let names: Vec<&str> = missing.iter().map(|input| input.name.as_str()).collect();
    Some(format!(
        "{} declared input(s) missing: {}",
        missing.len(),
        names.join(", ")
    ))
}

pub(super) fn missing_inputs(app: &Rc<App>) -> Vec<DeclaredInput> {
    let declared = declared_inputs(app);
    let existing = flake_inputs::load(&flake_file(app))
        .map(|document| document.inputs)
        .unwrap_or_default();
    flake_inputs::missing_declared_inputs(&declared, &existing)
}

pub(super) fn missing_rebuild_message(missing: &[DeclaredInput]) -> Option<String> {
    let warning = missing_warning_tooltip(missing)?;
    Some(format!(
        "Cannot rebuild: {warning}. Add the missing inputs on the Flake Inputs page."
    ))
}

fn warning_visible(tooltip: Option<&str>) -> bool {
    tooltip.is_some()
}

pub(super) fn update_warning(app: &Rc<App>) {
    let missing = missing_inputs(app);
    let tooltip = missing_warning_tooltip(&missing);
    let visible = warning_visible(tooltip.as_deref());
    app.inputs_warning.set_visible(visible);
    app.inputs_warning.set_tooltip_text(tooltip.as_deref());
    app.grid_inputs_warning.set_visible(visible);
    app.grid_inputs_warning.set_tooltip_text(tooltip.as_deref());
}

fn declared_inputs(app: &Rc<App>) -> Vec<DeclaredInput> {
    app.scan
        .borrow()
        .as_ref()
        .map(|scan| scan.declared_inputs.clone())
        .unwrap_or_default()
}

pub(super) fn update_summary(status: &Result<InputStatus, String>) -> (String, bool) {
    let status = match status {
        Ok(status) => status,
        Err(error) => return (format!("Check failed: {error}"), false),
    };
    if let InputState::Skipped(reason) = &status.state {
        return (reason.clone(), false);
    }
    let current = match (&status.current_rev, status.current_date) {
        (Some(rev), Some(date)) => format!("current {}{}", short_rev(rev), format_time(date)),
        (Some(rev), None) => format!("current {}", short_rev(rev)),
        (None, _) => "current: not locked".to_string(),
    };
    let latest = match (&status.remote_rev, status.remote_date) {
        (Some(rev), Some(date)) => format!("latest {}{}", short_rev(rev), format_time(date)),
        (Some(rev), None) => format!("latest {}", short_rev(rev)),
        (None, _) => "latest: unknown".to_string(),
    };
    let suffix = match &status.state {
        InputState::UpToDate => " · up to date",
        InputState::UpdateAvailable => " · update available",
        InputState::NotLocked => " · not locked",
        InputState::Skipped(_) => "",
    };
    let update = matches!(
        &status.state,
        InputState::UpdateAvailable | InputState::NotLocked
    );
    (format!("{current}  →  {latest}{suffix}"), update)
}

pub(super) fn update_button(app: &Rc<App>, name: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .label("Update")
        .tooltip_text(format!("Update {name}"))
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("pill");
    let app = app.clone();
    let name = name.to_string();
    button.connect_clicked(move |button| {
        button.set_sensitive(false);
        let base = app.base.borrow().clone();
        let name = name.clone();
        app.status.set_text(&format!("Updating {name}..."));
        spawn(&app.tx, move |tx| {
            let result = flake_update::update(&base, &name).map(|_| name);
            let _ = tx.send_blocking(Msg::InputUpdated(result));
        });
    });
    button
}

/// Re-read the current revisions after an update so cached check results do not
/// keep showing the pre-update lock state.
pub(super) fn refresh_locked_revisions(app: &Rc<App>) {
    let base = app.base.borrow().clone();
    let mut checks = app.input_checks.borrow_mut();
    for (name, result) in checks.iter_mut() {
        let Ok(status) = result else {
            continue;
        };
        let Some(locked) = flake_lock::read_input_in(Path::new(&base), name) else {
            continue;
        };
        apply_locked_input(status, &locked);
    }
}

fn bulk_update_eligible(status: &Result<InputStatus, String>) -> bool {
    status
        .as_ref()
        .ok()
        .map(|status| {
            matches!(
                &status.state,
                InputState::UpdateAvailable | InputState::NotLocked
            )
        })
        .unwrap_or(false)
}

fn updatable_inputs(app: &Rc<App>, document: &InputDocument) -> Vec<String> {
    let checks = app.input_checks.borrow();
    document
        .inputs
        .iter()
        .filter(|input| !nixpkgs_model::is_nixpkgs(&input.name))
        .filter(|input| {
            bulk_update_eligible(
                &checks
                    .get(&input.name)
                    .cloned()
                    .unwrap_or(Err(String::new())),
            )
        })
        .map(|input| input.name.clone())
        .collect()
}

fn scan_updates(app: &Rc<App>) {
    let base = app.base.borrow().clone();
    if let Some(status) = no_flake_status(&base) {
        app.status.set_text(status);
        return;
    }
    let inputs = match flake_inputs::load(&flake_file(app)) {
        Ok(document) => document.inputs,
        Err(error) => {
            show_error(&app.window, &error);
            return;
        }
    };
    let total = inputs.len();
    let epoch = app.input_check_epoch.get() + 1;
    app.input_check_epoch.set(epoch);
    app.input_checks.borrow_mut().clear();
    app.input_checking.set(true);
    let cancel = Arc::new(AtomicBool::new(false));
    *app.input_check_cancel.borrow_mut() = Some(cancel.clone());
    app.status.set_text("Checking flake inputs for updates...");
    let app_for_refresh = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(0), move || refresh(&app_for_refresh));
    let worker_cancel = cancel.clone();
    spawn(&app.tx, move |tx| {
        let mut results = Vec::new();
        for (index, input) in inputs.into_iter().enumerate() {
            if worker_cancel.load(Ordering::Relaxed) {
                break;
            }
            let name = input.name.clone();
            let result = flake_update::check_with(
                &base,
                &input,
                flake_update::CHECK_TIMEOUT,
                &worker_cancel,
            );
            let _ = tx.send_blocking(Msg::InputCheckProgress {
                epoch,
                name: name.clone(),
                index: index + 1,
                total,
                result: result.clone(),
            });
            results.push((name, result));
        }
        let cancelled = worker_cancel.load(Ordering::Relaxed);
        let _ = tx.send_blocking(Msg::InputCheckDone {
            epoch,
            results,
            cancelled,
        });
    });
    schedule_check_watchdog(app, epoch, cancel, total);
}

/// Stop a check that outlives every per-input deadline, so the button can never
/// stay disabled behind a worker that stopped reporting.
fn schedule_check_watchdog(app: &Rc<App>, epoch: u64, cancel: Arc<AtomicBool>, total: usize) {
    let deadline = check_deadline(total);
    let app = app.clone();
    glib::timeout_add_local_once(deadline, move || {
        if app.input_check_epoch.get() != epoch || !app.input_checking.get() {
            return;
        }
        cancel.store(true, Ordering::Relaxed);
        app.input_check_epoch.set(epoch.wrapping_add(1));
        app.input_checking.set(false);
        app.input_check_cancel.borrow_mut().take();
        app.status.set_text("Update check timed out");
        if app.showing_inputs.get() {
            refresh(&app);
        }
    });
}

fn cancel_update_check(app: &Rc<App>) {
    if let Some(message) = request_cancel(app.input_check_cancel.borrow().as_deref()) {
        app.status.set_text(message);
    }
}

fn update_all_inputs(app: &Rc<App>, names: &[String]) {
    if names.is_empty() {
        return;
    }
    let base = app.base.borrow().clone();
    let names = names.to_vec();
    app.status.set_text("Updating flake inputs...");
    spawn(&app.tx, move |tx| {
        let result = flake_update::update_all(&base, &names);
        let _ = tx.send_blocking(Msg::InputsUpdatedAll(result));
    });
}

/// Clamp a saved scroll value once the new adjustment has an upper bound. A
/// rebuilt page has `upper == page_size == 0` until GTK allocates it, and a
/// plain `set_value` at that point is clamped back to the top.
fn restored_value(target: f64, upper: f64, page: f64, lower: f64) -> f64 {
    let maximum = (upper - page).max(lower);
    target.clamp(lower, maximum)
}

pub(super) fn refresh(app: &Rc<App>) {
    let scroll_position = app
        .inputs_page
        .first_child()
        .and_then(|child| child.downcast::<gtk::ScrolledWindow>().ok())
        .map(|window| window.vadjustment().value())
        .unwrap_or(0.0);
    app.input_rows.borrow_mut().clear();
    update_warning(app);
    while let Some(child) = app.inputs_page.first_child() {
        app.inputs_page.remove(&child);
    }

    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_hexpand(true);

    let heading = gtk::Label::builder()
        .label(INPUTS_LABEL)
        .xalign(0.0)
        .css_classes(["title-2"])
        .build();
    content.append(&heading);

    let file = flake_file(app);
    let document = match flake_inputs::load(&file) {
        Ok(document) => document,
        Err(error) => {
            content.append(
                &gtk::Label::builder()
                    .label(&error)
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["dim-label"])
                    .build(),
            );
            app.inputs_page.append(&scrolled(content));
            return;
        }
    };

    content.append(
        &gtk::Label::builder()
            .label(&file)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .build(),
    );

    let missing = flake_inputs::missing_declared_inputs(&declared_inputs(app), &document.inputs);
    if !missing.is_empty() {
        let names: Vec<&str> = missing
            .iter()
            .take(5)
            .map(|input| input.name.as_str())
            .collect();
        let suffix = if missing.len() > names.len() {
            ", ..."
        } else {
            ""
        };
        let banner = adw::Banner::new(&format!(
            "Missing declared input(s): {}{suffix}",
            names.join(", ")
        ));
        banner.set_revealed(true);
        content.append(&banner);
    }

    content.append(&super::nixpkgs::section(app, &document));

    let updatable = updatable_inputs(app, &document);
    let scan_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    scan_row.set_halign(gtk::Align::Start);
    let scan = gtk::Button::with_label("Check for updates");
    scan.add_css_class("pill");
    scan.set_sensitive(!app.input_checking.get());
    {
        let app = app.clone();
        scan.connect_clicked(move |_| scan_updates(&app));
    }
    let spinner = gtk::Spinner::new();
    spinner.set_visible(app.input_checking.get());
    if app.input_checking.get() {
        spinner.start();
    }
    scan_row.append(&scan);
    scan_row.append(&spinner);
    if app.input_checking.get() {
        let cancel = gtk::Button::with_label("Cancel");
        cancel.add_css_class("pill");
        let app = app.clone();
        cancel.connect_clicked(move |_| cancel_update_check(&app));
        scan_row.append(&cancel);
    }
    if !updatable.is_empty() {
        let update_all = gtk::Button::with_label("Update all inputs");
        update_all.add_css_class("suggested-action");
        let app = app.clone();
        let names = updatable;
        update_all.connect_clicked(move |button| {
            button.set_sensitive(false);
            update_all_inputs(&app, &names);
        });
        scan_row.append(&update_all);
    }
    if !missing.is_empty() {
        let add_missing =
            gtk::Button::with_label(&format!("Add {} missing input(s)", missing.len()));
        add_missing.add_css_class("suggested-action");
        let app = app.clone();
        let missing = missing.clone();
        add_missing.connect_clicked(move |button| {
            button.set_sensitive(false);
            auto_add_missing(&app, &missing);
        });
        scan_row.append(&add_missing);
    }
    content.append(&scan_row);

    let listed: Vec<&FlakeInput> = document
        .inputs
        .iter()
        .filter(|input| !nixpkgs_model::is_nixpkgs(&input.name))
        .collect();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if listed.is_empty() {
        let message = if document.inputs.is_empty() {
            "No inputs declared in this flake."
        } else {
            "No other inputs declared in this flake."
        };
        list.append(
            &gtk::Label::builder()
                .label(message)
                .xalign(0.0)
                .css_classes(["dim-label"])
                .build(),
        );
    } else {
        for input in listed {
            list.append(&input_row(app, input));
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
    }
    content.append(&list);

    let add = gtk::Button::with_label("Add input");
    add.add_css_class("pill");
    add.set_halign(gtk::Align::Start);
    {
        let app = app.clone();
        add.connect_clicked(move |_| open_dialog(&app, None));
    }
    content.append(&add);

    let window = scrolled(content);
    app.inputs_page.append(&window);
    if scroll_position > 0.0 {
        let adjustment = window.vadjustment();
        let handler: Rc<Cell<Option<glib::SignalHandlerId>>> = Rc::new(Cell::new(None));
        let handler_for_signal = handler.clone();
        let id = adjustment.connect_notify_local(Some("upper"), move |adjustment, _| {
            let upper = adjustment.upper();
            let page = adjustment.page_size();
            if upper - page < scroll_position {
                return;
            }
            adjustment.set_value(restored_value(
                scroll_position,
                upper,
                page,
                adjustment.lower(),
            ));
            if let Some(id) = handler_for_signal.take() {
                adjustment.disconnect(id);
            }
        });
        handler.set(Some(id));
        glib::idle_add_local_once(move || {
            adjustment.notify("upper");
        });
    }
}

fn scrolled(content: gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(&content)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .hexpand(true)
        .build()
}

/// The widgets of one input row that a progress message changes. `status`
/// carries the check summary and `holder` carries the conditional Update
/// button, so a row is updated without rebuilding the page.
#[derive(Clone)]
pub(super) struct InputRowHandle {
    status: gtk::Label,
    holder: gtk::Box,
    has_update: Rc<Cell<bool>>,
}

/// Refresh one input row from the current check results.
pub(super) fn update_row(app: &Rc<App>, name: &str) {
    let Some(handle) = app.input_rows.borrow().get(name).cloned() else {
        return;
    };
    let checked = app.input_checks.borrow().get(name).cloned();
    match &checked {
        Some(status) => {
            let (summary, _) = update_summary(status);
            handle.status.set_text(&summary);
            handle.status.set_visible(true);
        }
        None => handle.status.set_visible(false),
    }
    let has_update = checked
        .and_then(|result| result.ok())
        .map(|status| {
            matches!(
                &status.state,
                InputState::UpdateAvailable | InputState::NotLocked
            )
        })
        .unwrap_or(false);
    if has_update == handle.has_update.get() {
        return;
    }
    while let Some(child) = handle.holder.first_child() {
        handle.holder.remove(&child);
    }
    if has_update {
        handle.holder.append(&update_button(app, name));
    }
    handle.has_update.set(has_update);
}

fn input_row(app: &Rc<App>, input: &FlakeInput) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.set_margin_top(8);
    row.set_margin_bottom(8);
    row.set_margin_start(6);
    row.set_margin_end(6);

    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let name = gtk::Label::builder()
        .label(&input.name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let subtitle_text = input
        .description
        .clone()
        .filter(|text| !text.trim().is_empty())
        .or_else(|| input.url.clone())
        .unwrap_or_default();
    let subtitle = gtk::Label::builder()
        .label(&subtitle_text)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dim-label"])
        .build();
    text.append(&name);
    text.append(&subtitle);
    let status = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    status.set_visible(false);
    text.append(&status);
    row.append(&text);

    let holder = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.append(&holder);

    let cog = gtk::Button::builder()
        .icon_name("emblem-system-symbolic")
        .tooltip_text("Edit input")
        .build();
    cog.add_css_class("flat");
    {
        let app = app.clone();
        let input = input.clone();
        cog.connect_clicked(move |_| open_dialog(&app, Some(input.clone())));
    }
    row.append(&cog);

    let delete = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text("Delete input")
        .build();
    delete.add_css_class("flat");
    {
        let app = app.clone();
        let name = input.name.clone();
        delete.connect_clicked(move |_| confirm_delete(&app, &name));
    }
    row.append(&delete);

    app.input_rows.borrow_mut().insert(
        input.name.clone(),
        InputRowHandle {
            status,
            holder,
            has_update: Rc::new(Cell::new(false)),
        },
    );
    update_row(app, &input.name);

    row
}

#[derive(Clone)]
struct FollowsUi {
    container: gtk::Box,
    entries: Rc<RefCell<Vec<(String, gtk::ComboBoxText)>>>,
    existing: Rc<RefCell<BTreeMap<String, String>>>,
    local_names: Rc<Vec<String>>,
}

fn follows_names(existing: &BTreeMap<String, String>, fetched: &[String]) -> Vec<String> {
    let mut names = fetched.to_vec();
    for name in existing.keys() {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names.sort();
    names.dedup();
    names
}

impl FollowsUi {
    fn current(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (external, combo) in self.entries.borrow().iter() {
            if let Some(local) = combo.active_id().filter(|id| !id.is_empty()) {
                out.insert(external.clone(), local.to_string());
            }
        }
        out
    }

    fn rebuild(&self, external_names: &[String]) {
        let mut known = self.existing.borrow().clone();
        for (external, combo) in self.entries.borrow().iter() {
            match combo.active_id().filter(|id| !id.is_empty()) {
                Some(local) => {
                    known.insert(external.clone(), local.to_string());
                }
                None => {
                    known.remove(external);
                }
            }
        }
        *self.existing.borrow_mut() = known.clone();

        let names = follows_names(&known, external_names);

        while let Some(child) = self.container.first_child() {
            self.container.remove(&child);
        }
        self.entries.borrow_mut().clear();

        if names.is_empty() {
            self.container.append(
                &gtk::Label::builder()
                    .label("No nested inputs loaded yet.")
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["dim-label"])
                    .build(),
            );
            return;
        }

        for external in names {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let label = gtk::Label::builder()
                .label(&external)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            let combo = gtk::ComboBoxText::new();
            combo.append(Some(""), "Do not follow");
            for local in self.local_names.iter() {
                combo.append(Some(local.as_str()), local);
            }
            if let Some(local) = known.get(&external) {
                combo.set_active_id(Some(local.as_str()));
            } else {
                combo.set_active_id(Some(""));
            }
            row.append(&label);
            row.append(&combo);
            self.container.append(&row);
            self.entries.borrow_mut().push((external, combo));
        }
    }
}

fn open_dialog(app: &Rc<App>, existing: Option<FlakeInput>) {
    let file = flake_file(app);
    let document = match flake_inputs::load(&file) {
        Ok(document) => document,
        Err(error) => {
            show_error(&app.window, &error);
            return;
        }
    };

    let is_new = existing.is_none();
    let input = existing.unwrap_or_else(|| FlakeInput::new(""));
    let original_name = input.name.clone();
    let local_names: Vec<String> = document
        .inputs
        .iter()
        .map(|input| input.name.clone())
        .filter(|name| name != &original_name)
        .collect();

    let dialog = gtk::Dialog::builder()
        .title(if is_new {
            "Add flake input"
        } else {
            "Edit flake input"
        })
        .transient_for(&app.window)
        .modal(true)
        .default_width(640)
        .build();
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    let accept = dialog.add_button(
        if is_new { "Add" } else { "Save" },
        gtk::ResponseType::Accept,
    );
    accept.add_css_class("suggested-action");

    let grid = gtk::Grid::builder()
        .row_spacing(8)
        .column_spacing(10)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();

    let name_entry = gtk::Entry::new();
    name_entry.set_text(&input.name);
    name_entry.set_hexpand(true);
    name_entry.set_editable(is_new);
    name_entry.set_placeholder_text(Some("input name"));

    let url_entry = gtk::Entry::new();
    url_entry.set_text(input.url.as_deref().unwrap_or(""));
    url_entry.set_hexpand(true);
    url_entry.set_placeholder_text(Some("github:owner/repo"));

    let description_entry = gtk::Entry::new();
    description_entry.set_text(input.description.as_deref().unwrap_or(""));
    description_entry.set_hexpand(true);
    description_entry.set_placeholder_text(Some("Optional description"));

    let submodules = gtk::Switch::new();
    submodules.set_active(input.submodules);
    submodules.set_halign(gtk::Align::Start);
    let lfs = gtk::Switch::new();
    lfs.set_active(input.lfs);
    lfs.set_halign(gtk::Align::Start);

    grid.attach(&gtk::Label::new(Some("Name")), 0, 0, 1, 1);
    grid.attach(&name_entry, 1, 0, 1, 1);
    grid.attach(&gtk::Label::new(Some("URL")), 0, 1, 1, 1);
    grid.attach(&url_entry, 1, 1, 1, 1);
    grid.attach(&gtk::Label::new(Some("Description")), 0, 2, 1, 1);
    grid.attach(&description_entry, 1, 2, 1, 1);
    grid.attach(&gtk::Label::new(Some("Git submodules")), 0, 3, 1, 1);
    grid.attach(&submodules, 1, 3, 1, 1);
    grid.attach(&gtk::Label::new(Some("Git LFS")), 0, 4, 1, 1);
    grid.attach(&lfs, 1, 4, 1, 1);

    let follows_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let follows = FollowsUi {
        container: follows_box.clone(),
        entries: Rc::new(RefCell::new(Vec::new())),
        existing: Rc::new(RefCell::new(input.follows.clone())),
        local_names: Rc::new(local_names),
    };
    follows.rebuild(&[]);

    let load_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let load_btn = gtk::Button::with_label("Load inputs");
    let spinner = gtk::Spinner::new();
    spinner.set_visible(false);
    load_row.append(&load_btn);
    load_row.append(&spinner);

    let error_label = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();

    let follows_area = gtk::Box::new(gtk::Orientation::Vertical, 6);
    follows_area.append(&follows_box);
    follows_area.append(&load_row);
    follows_area.append(&error_label);
    grid.attach(&gtk::Label::new(Some("Follows")), 0, 5, 1, 1);
    grid.attach(&follows_area, 1, 5, 1, 1);

    dialog.content_area().append(&grid);

    let generation = Rc::new(Cell::new(0u64));
    {
        let app = app.clone();
        let url_entry = url_entry.clone();
        let button = load_btn.clone();
        let spinner = spinner.clone();
        let error_label = error_label.clone();
        let generation = generation.clone();
        let follows = follows.clone();
        load_btn.connect_clicked(move |_| {
            load_nested_inputs(
                &app,
                &url_entry,
                &button,
                &spinner,
                &error_label,
                &generation,
                &follows,
            );
        });
    }
    if !url_entry.text().trim().is_empty() {
        let button = load_btn.clone();
        glib::timeout_add_local_once(Duration::from_millis(0), move || button.emit_clicked());
    }

    {
        let app = app.clone();
        let file = file.clone();
        let follows = follows.clone();
        dialog.connect_response(move |dialog, response| {
            if response != gtk::ResponseType::Accept {
                dialog.close();
                return;
            }
            let name = if is_new {
                name_entry.text().trim().to_string()
            } else {
                original_name.clone()
            };
            let mut updated = FlakeInput::new(name.clone());
            updated.url = non_empty(url_entry.text().to_string());
            updated.description = non_empty(description_entry.text().to_string());
            updated.submodules = submodules.is_active();
            updated.lfs = lfs.is_active();
            updated.follows = follows.current();

            if name.is_empty() {
                show_error(&app.window, "Input name cannot be empty");
                return;
            }
            let document = match flake_inputs::load(&file) {
                Ok(document) => document,
                Err(error) => {
                    show_error(&app.window, &error);
                    return;
                }
            };
            if document
                .inputs
                .iter()
                .any(|input| input.name == name && input.name != original_name)
            {
                show_error(
                    &app.window,
                    &format!("An input named `{name}` already exists"),
                );
                return;
            }
            match document.edits_for_upsert(&updated) {
                Ok(edits) => {
                    save_edits(&app, edits);
                    dialog.close();
                }
                Err(error) => show_error(&app.window, &error),
            }
        });
    }

    dialog.present();
}

fn nested_url_problem(url: &str) -> Option<&'static str> {
    if url.is_empty() {
        Some("Enter a URL first")
    } else {
        None
    }
}

fn nested_names_problem(names: &[String]) -> Option<&'static str> {
    if names.is_empty() {
        Some("This flake declares no inputs")
    } else {
        None
    }
}

fn nested_fetch_message(result: &Result<Vec<String>, String>) -> Option<String> {
    match result {
        Ok(names) => nested_names_problem(names).map(str::to_string),
        Err(error) => Some(error.clone()),
    }
}

fn fetch_is_current(generation: u64, current: u64) -> bool {
    generation == current
}

fn load_nested_inputs(
    app: &Rc<App>,
    url_entry: &gtk::Entry,
    button: &gtk::Button,
    spinner: &gtk::Spinner,
    error_label: &gtk::Label,
    generation: &Rc<Cell<u64>>,
    follows: &FollowsUi,
) {
    let url = url_entry.text().trim().to_string();
    if let Some(problem) = nested_url_problem(&url) {
        error_label.set_text(problem);
        return;
    }
    let current = generation.get() + 1;
    generation.set(current);
    button.set_sensitive(false);
    spinner.set_visible(true);
    spinner.start();
    error_label.set_text("");

    let base = app.base.borrow().clone();
    let (sender, receiver) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let result = flake_inputs::fetch_nested_inputs(&base, &url);
        let _ = sender.send_blocking(result);
    });

    let button = button.clone();
    let spinner = spinner.clone();
    let error_label = error_label.clone();
    let generation = generation.clone();
    let follows = follows.clone();
    glib::MainContext::default().spawn_local(async move {
        let result = receiver
            .recv()
            .await
            .unwrap_or_else(|_| Err("input lookup stopped unexpectedly".to_string()));
        if !fetch_is_current(generation.get(), current) {
            return;
        }
        button.set_sensitive(true);
        spinner.stop();
        spinner.set_visible(false);
        if let Ok(names) = &result {
            follows.rebuild(names);
        }
        if let Some(message) = nested_fetch_message(&result) {
            error_label.set_text(&message);
        }
    });
}

fn auto_add_missing(app: &Rc<App>, missing: &[DeclaredInput]) {
    let file = flake_file(app);
    let document = match flake_inputs::load(&file) {
        Ok(document) => document,
        Err(error) => {
            show_error(&app.window, &error);
            return;
        }
    };
    let inputs: Vec<FlakeInput> = missing
        .iter()
        .map(|declared| {
            let mut input = FlakeInput::new(declared.name.clone());
            input.url = Some(declared.url.clone());
            input
        })
        .collect();
    match document.edits_for_add_all(&inputs) {
        Ok(edits) => save_edits(app, edits),
        Err(error) => show_error(&app.window, &error),
    }
}

pub(super) fn save_edits(app: &Rc<App>, edits: Vec<edit::PendingEdit>) {
    let root = app.base.borrow().clone();
    begin_save(
        &app.input_checks,
        &app.input_check_epoch,
        &app.input_checking,
        &app.input_check_cancel,
    );
    app.status.set_text("Saving flake inputs...");
    spawn(&app.tx, move |tx| {
        let result = edit::apply(&edits, &root).map(|_| ());
        let _ = tx.send_blocking(Msg::InputsSaved(result));
    });
}

fn confirm_delete(app: &Rc<App>, name: &str) {
    let dialog = adw::MessageDialog::builder()
        .transient_for(&app.window)
        .modal(true)
        .heading("Delete input")
        .body(format!(
            "Delete \"{name}\" from flake.nix? This cannot be undone."
        ))
        .build();
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("delete", "Delete");
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let app = app.clone();
    let name = name.to_string();
    let file = flake_file(&app);
    dialog.connect_response(None, move |dialog: &adw::MessageDialog, response: &str| {
        if response == "delete" {
            match flake_inputs::load(&file) {
                Ok(document) => match document.edits_for_delete(&name) {
                    Ok(edits) => save_edits(&app, edits),
                    Err(error) => show_error(&app.window, &error),
                },
                Err(error) => show_error(&app.window, &error),
            }
        }
        dialog.close();
    });
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::{
        apply_locked_input, begin_save, bulk_update_eligible, check_deadline, check_done_status,
        checking_status, fetch_is_current, follows_names, missing_rebuild_message,
        missing_warning_tooltip, nested_fetch_message, nested_names_problem, nested_url_problem,
        no_flake_status, request_cancel, restored_value, save_outcome, updated_all_status,
        updated_status, warning_visible,
    };
    use crate::flake_inputs::DeclaredInput;
    use crate::flake_update::{InputState, InputStatus};
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn status(state: InputState) -> Result<InputStatus, String> {
        Ok(InputStatus {
            current_rev: None,
            current_date: None,
            remote_rev: None,
            remote_date: None,
            state,
        })
    }

    #[test]
    // INVENTORY: inputs.3.6
    fn t_inputs_3_6_deleting_an_unknown_input_reports_it_was_not_found() {
        let dir = std::env::temp_dir().join(format!("nsg-inputs-delete-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("flake.nix");
        std::fs::write(
            &file,
            "{ inputs = { nixpkgs.url = \"github:NixOS/nixpkgs\"; }; outputs = { self, ... }: {}; }",
        )
        .unwrap();
        let document = crate::flake_inputs::load(file.to_str().unwrap()).unwrap();
        let error = document.edits_for_delete("missing").unwrap_err();
        assert!(error.contains("input `missing` was not found"), "{error}");
        assert!(!document.edits_for_delete("nixpkgs").unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: inputs.6.4
    fn t_inputs_6_4_only_updatable_or_unlocked_inputs_are_bulk_eligible() {
        assert!(bulk_update_eligible(&status(InputState::UpdateAvailable)));
        assert!(bulk_update_eligible(&status(InputState::NotLocked)));
        assert!(!bulk_update_eligible(&status(InputState::UpToDate)));
        assert!(!bulk_update_eligible(&status(InputState::Skipped(
            "local input".into()
        ))));
        assert!(!bulk_update_eligible(&Err("boom".into())));
    }

    #[test]
    // INVENTORY: inputs.4.1
    fn t_inputs_4_1_the_warning_banner_appears_when_declared_inputs_are_missing() {
        let declared = vec![DeclaredInput {
            name: "foo".to_string(),
            url: "github:owner/foo".to_string(),
            file: "flake.nix".to_string(),
            line: 1,
        }];
        let missing = crate::flake_inputs::missing_declared_inputs(&declared, &[]);
        assert_eq!(missing.len(), 1);
        assert!(missing_warning_tooltip(&missing).is_some());
    }

    #[test]
    // INVENTORY: inputs.4.2
    fn t_inputs_4_2_the_banner_tooltip_lists_the_missing_input_names() {
        let declared = vec![
            DeclaredInput {
                name: "alpha".to_string(),
                url: "github:owner/alpha".to_string(),
                file: "flake.nix".to_string(),
                line: 1,
            },
            DeclaredInput {
                name: "beta".to_string(),
                url: "github:owner/beta".to_string(),
                file: "flake.nix".to_string(),
                line: 2,
            },
        ];
        let tooltip = missing_warning_tooltip(&declared).unwrap();
        assert_eq!(tooltip, "2 declared input(s) missing: alpha, beta");
    }

    #[test]
    // INVENTORY: inputs.4.7
    fn t_inputs_4_7_the_banner_is_hidden_when_nothing_is_missing() {
        assert_eq!(missing_warning_tooltip(&[]), None);
        assert!(crate::flake_inputs::missing_declared_inputs(&[], &[]).is_empty());
    }

    #[test]
    fn missing_declared_inputs_block_rebuild_with_a_named_warning() {
        let missing = vec![
            DeclaredInput {
                name: "alpha".to_string(),
                url: "github:owner/alpha".to_string(),
                file: "flake.nix".to_string(),
                line: 1,
            },
            DeclaredInput {
                name: "beta".to_string(),
                url: "github:owner/beta".to_string(),
                file: "flake.nix".to_string(),
                line: 2,
            },
        ];
        let message = missing_rebuild_message(&missing).unwrap();
        assert!(message.contains("2 declared input(s) missing: alpha, beta"));
        assert!(message.contains("Flake Inputs page"));
        assert_eq!(missing_rebuild_message(&[]), None);
    }

    #[test]
    fn categories_warning_button_follows_missing_input_state() {
        let missing = vec![DeclaredInput {
            name: "alpha".to_string(),
            url: "github:owner/alpha".to_string(),
            file: "flake.nix".to_string(),
            line: 1,
        }];
        assert!(!warning_visible(missing_warning_tooltip(&[]).as_deref()));
        assert!(warning_visible(
            missing_warning_tooltip(&missing).as_deref()
        ));
    }

    #[test]
    // INVENTORY: inputs.7.2
    fn t_inputs_7_2_an_empty_url_reports_enter_a_url_first() {
        assert_eq!(nested_url_problem(""), Some("Enter a URL first"));
        assert_eq!(nested_url_problem("github:owner/repo"), None);
    }

    #[test]
    // INVENTORY: inputs.7.3
    fn t_inputs_7_3_a_flake_with_no_inputs_reports_that_it_declares_none() {
        assert_eq!(
            nested_names_problem(&[]),
            Some("This flake declares no inputs")
        );
        assert_eq!(nested_names_problem(&["foo".to_string()]), None);
    }

    #[test]
    // INVENTORY: inputs.5.1
    fn t_inputs_5_1_check_for_updates_without_an_open_flake() {
        assert_eq!(no_flake_status(""), Some("No flake directory open"));
        assert_eq!(no_flake_status("/repo"), None);
    }

    #[test]
    // INVENTORY: inputs.5.2
    fn t_inputs_5_2_progress_is_reported_per_input_with_its() {
        assert_eq!(checking_status("nixpkgs", 1, 3), "Checking nixpkgs (1/3)");
        assert_eq!(checking_status("ojuny", 3, 3), "Checking ojuny (3/3)");
    }

    #[test]
    // INVENTORY: inputs.5.3
    fn t_inputs_5_3_cancel_sets_the_cancel_flag_and_reports() {
        let flag = Arc::new(AtomicBool::new(false));
        assert_eq!(
            request_cancel(Some(flag.as_ref())),
            Some("Cancelling update check...")
        );
        assert!(flag.load(Ordering::Relaxed));
        assert_eq!(request_cancel(None), None);
    }

    #[test]
    // INVENTORY: inputs.5.4
    fn t_inputs_5_4_a_cancelled_check_reports_update_check_cancelled() {
        assert_eq!(check_done_status(true, 0, 0), "Update check cancelled");
    }

    #[test]
    // INVENTORY: inputs.5.6
    fn t_inputs_5_6_the_watchdog_cancels_a_stuck_check_after() {
        assert_eq!(check_deadline(0), std::time::Duration::from_secs(10));
        assert_eq!(check_deadline(1), std::time::Duration::from_secs(30));
        assert_eq!(check_deadline(3), std::time::Duration::from_secs(70));
    }

    #[test]
    // INVENTORY: inputs.5.7
    fn t_inputs_5_7_a_failed_or_timed_out_input_shows() {
        let msg = Err("timed out".to_string());
        assert_eq!(
            super::update_summary(&msg),
            ("Check failed: timed out".to_string(), false)
        );
    }

    #[test]
    // INVENTORY: inputs.5.8
    fn t_inputs_5_8_the_summary_counts_failed_and_updatable_inputs() {
        assert_eq!(
            check_done_status(false, 2, 3),
            "2 flake input check(s) failed, 3 update(s) available"
        );
        assert_eq!(
            check_done_status(false, 0, 3),
            "3 flake input update(s) available"
        );
    }

    #[test]
    // INVENTORY: inputs.5.9
    fn t_inputs_5_9_with_no_updates_the_status_reads_flake() {
        assert_eq!(
            check_done_status(false, 0, 0),
            "Flake inputs are up to date"
        );
    }

    #[test]
    // INVENTORY: inputs.6.5
    fn t_inputs_6_5_a_single_update_reports_updated_name() {
        assert_eq!(updated_status("nixpkgs"), "Updated nixpkgs");
    }

    #[test]
    // INVENTORY: inputs.6.6
    fn t_inputs_6_6_a_bulk_update_reports_updated_count_flake() {
        assert_eq!(updated_all_status(0), "Updated 0 flake input(s)");
        assert_eq!(updated_all_status(2), "Updated 2 flake input(s)");
    }

    #[test]
    // INVENTORY: inputs.6.7
    fn t_inputs_6_7_the_locked_revisions_are_refreshed_after_an() {
        let mut status = InputStatus {
            current_rev: Some("old".to_string()),
            current_date: Some(1),
            remote_rev: Some("new".to_string()),
            remote_date: None,
            state: InputState::UpdateAvailable,
        };
        let locked = crate::flake_lock::LockedInput {
            rev: Some("new".to_string()),
            last_modified: Some(42),
            ..crate::flake_lock::LockedInput::default()
        };
        apply_locked_input(&mut status, &locked);
        assert_eq!(status.current_rev.as_deref(), Some("new"));
        assert_eq!(status.current_date, Some(42));
        assert_eq!(status.state, InputState::UpToDate);

        let mut missing = InputStatus {
            current_rev: Some("old".to_string()),
            current_date: None,
            remote_rev: Some("new".to_string()),
            remote_date: None,
            state: InputState::UpToDate,
        };
        apply_locked_input(&mut missing, &crate::flake_lock::LockedInput::default());
        assert_eq!(missing.current_rev, None);
        assert_eq!(missing.state, InputState::NotLocked);
    }

    #[test]
    // INVENTORY: inputs.7.4
    fn t_inputs_7_4_the_follows_dropdown_is_rebuilt_from_the() {
        let mut existing = std::collections::BTreeMap::new();
        existing.insert("kept".to_string(), "nixpkgs".to_string());
        let names = follows_names(&existing, &["fetched".to_string(), "nixpkgs".to_string()]);
        assert_eq!(
            names,
            vec![
                "fetched".to_string(),
                "kept".to_string(),
                "nixpkgs".to_string()
            ]
        );
    }

    #[test]
    // INVENTORY: inputs.7.5
    fn t_inputs_7_5_a_fetch_failure_is_shown_inline() {
        assert_eq!(
            nested_fetch_message(&Err("lookup failed".to_string())),
            Some("lookup failed".to_string())
        );
        assert_eq!(
            nested_fetch_message(&Ok(Vec::new())),
            Some("This flake declares no inputs".to_string())
        );
        assert_eq!(nested_fetch_message(&Ok(vec!["foo".to_string()])), None);
    }

    #[test]
    // INVENTORY: inputs.7.6
    fn t_inputs_7_6_a_stale_fetch_generation_is_dropped() {
        assert!(fetch_is_current(3, 3));
        assert!(!fetch_is_current(2, 3));
    }

    #[test]
    // INVENTORY: inputs.12.1
    fn t_inputs_12_1_a_save_writes_the_edits_and_reports() {
        let dir = std::env::temp_dir().join(format!("nsg-inputs-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("flake.nix");
        let text = "{ inputs = { nixpkgs.url = \"github:NixOS/nixpkgs\"; }; outputs = { self, ... }: {}; }\n";
        std::fs::write(&file, text).unwrap();
        let start = text.find("github:NixOS/nixpkgs").unwrap();
        let edit = crate::edit::PendingEdit {
            file: file.display().to_string(),
            start,
            end: start + "github:NixOS/nixpkgs".len(),
            value: "github:NixOS/nixpkgs/nixos-unstable".to_string(),
        };
        crate::edit::apply(&[edit], dir.to_str().unwrap()).unwrap();
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("nixos-unstable"));
        assert_eq!(save_outcome(&Ok(())), ("Flake inputs saved", true));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: inputs.12.2
    fn t_inputs_12_2_a_failed_save_reports_flake_input_save() {
        let dir = std::env::temp_dir().join(format!("nsg-inputs-fail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("flake.nix");
        std::fs::write(&file, "{ }\n").unwrap();
        let edit = crate::edit::PendingEdit {
            file: file.display().to_string(),
            start: 99,
            end: 100,
            value: "x".to_string(),
        };
        let error = crate::edit::apply(&[edit], dir.to_str().unwrap()).unwrap_err();
        assert!(error.contains("out of range"), "{error}");
        assert_eq!(
            save_outcome(&Err(error)),
            ("Flake input save failed", false)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: inputs.12.3
    fn t_inputs_12_3_a_save_clears_the_input_check_state() {
        let checks: RefCell<HashMap<String, Result<InputStatus, String>>> =
            RefCell::new(HashMap::new());
        checks
            .borrow_mut()
            .insert("nixpkgs".to_string(), status(InputState::UpToDate));
        let epoch = Cell::new(4);
        let checking = Cell::new(true);
        let cancel: RefCell<Option<Arc<AtomicBool>>> =
            RefCell::new(Some(Arc::new(AtomicBool::new(false))));
        assert_eq!(begin_save(&checks, &epoch, &checking, &cancel), 5);
        assert!(checks.borrow().is_empty());
        assert_eq!(epoch.get(), 5);
        assert!(!checking.get());
        assert!(cancel.borrow().is_none());
    }

    #[test]
    // INVENTORY: inputs.12.4
    fn t_inputs_12_4_a_successful_save_rescans_the_tree() {
        let (_, rescan) = save_outcome(&Ok(()));
        assert!(rescan);
        let (_, rescan) = save_outcome(&Err("boom".to_string()));
        assert!(!rescan);
    }

    #[test]
    fn scroll_restore_waits_for_an_upper_bound() {
        assert_eq!(restored_value(120.0, 0.0, 0.0, 0.0), 0.0);
        assert_eq!(restored_value(120.0, 500.0, 100.0, 0.0), 120.0);
    }

    #[test]
    fn scroll_restore_is_clamped_to_the_new_range() {
        assert_eq!(restored_value(900.0, 500.0, 100.0, 0.0), 400.0);
        assert_eq!(restored_value(20.0, 500.0, 100.0, 40.0), 40.0);
    }
}
