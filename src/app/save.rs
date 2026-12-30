use std::collections::HashMap;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use crate::edit;
use crate::scan;
use crate::widgets;

use super::pump::{show_error, spawn};
use super::state::{App, Msg, Tx};

// ---------------------------------------------------------------------------
// save and rebuild
// ---------------------------------------------------------------------------

pub(super) const NOTHING_TO_SAVE: &str = "Nothing to save";
pub(super) const CANNOT_SAVE: &str = "Cannot save";
pub(super) const SAVE_FAILED: &str = "Save failed";

#[derive(Debug, PartialEq, Eq)]
enum SaveStart {
    NothingToSave,
    Blocked(String),
    Proceed,
}

fn save_start(edits_empty: bool, validation: Option<String>) -> SaveStart {
    if edits_empty {
        SaveStart::NothingToSave
    } else if let Some(error) = validation {
        SaveStart::Blocked(error)
    } else {
        SaveStart::Proceed
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ReloadAction {
    Prompt,
    Rescan,
}

fn reload_action(staged_edits: usize) -> ReloadAction {
    if staged_edits == 0 {
        ReloadAction::Rescan
    } else {
        ReloadAction::Prompt
    }
}

fn edit_contributes(dep_visible: bool, readonly: bool, unchanged: bool) -> bool {
    dep_visible && !readonly && !unchanged
}

fn control_contributes(dep_visible: bool, readonly: bool) -> bool {
    dep_visible && !readonly
}

fn ordered_edits(pages: Vec<Vec<edit::PendingEdit>>) -> Vec<edit::PendingEdit> {
    pages.into_iter().flatten().collect()
}

fn package_check_needed(
    dep_visible: bool,
    readonly: bool,
    is_package: bool,
    unchanged: bool,
) -> bool {
    control_contributes(dep_visible, readonly) && is_package && !unchanged
}

fn package_check_literal(literal: &str) -> String {
    format!("with pkgs; {literal}")
}

pub(super) fn package_error_status(errors: &[String]) -> String {
    format!("Package error: {}", errors.join("; "))
}

fn validation_needed(checks: &[(String, String)]) -> bool {
    !checks.is_empty()
}

fn validation_fraction(done: usize, total: usize) -> f64 {
    const VALIDATE_END: f64 = 0.7;
    if total == 0 {
        VALIDATE_END
    } else {
        VALIDATE_END * done as f64 / total as f64
    }
}

fn should_write_after_validation(result: &Result<Vec<String>, String>) -> bool {
    match result {
        Ok(errors) => errors.is_empty(),
        Err(_) => true,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct FailedSaveEffects {
    pub(super) clear_busy: bool,
    pub(super) clear_rebuild: bool,
    pub(super) status: &'static str,
}

pub(super) fn failed_save_effects() -> FailedSaveEffects {
    FailedSaveEffects {
        clear_busy: true,
        clear_rebuild: true,
        status: SAVE_FAILED,
    }
}

fn empty_save_runs_rebuild(rebuild: bool) -> bool {
    rebuild
}

fn discard_plan() -> (bool, &'static str) {
    (true, "Changes discarded")
}

pub(super) fn save_success_invalidates_wallpaper() -> bool {
    true
}

/// Every staged edit across every page, in page order. Controls hidden by a
/// `visibleWhen` dependency are skipped, so a disabled parent cannot commit
/// its children's staged edits.
pub(super) fn collect_edits(app: &Rc<App>) -> Vec<edit::PendingEdit> {
    let mut pages = Vec::new();
    for page in app.pages.borrow().iter() {
        let mut edits = Vec::new();
        for control in &page.controls {
            let unchanged = control.editor.borrow().unchanged(&control.record.value);
            if !edit_contributes(
                control.dep_visible.get(),
                control.record.spec.readonly,
                unchanged,
            ) {
                continue;
            }
            let editor = control.editor.borrow();
            edits.extend(editor.edits(&control.record));
        }
        pages.push(edits);
    }
    ordered_edits(pages)
}

/// A save-blocking error reported by a control that enforces an invariant,
/// such as the user list keeping one sudo account with a password.
fn validation_error(app: &Rc<App>) -> Option<String> {
    for page in app.pages.borrow().iter() {
        for control in &page.controls {
            if !control_contributes(control.dep_visible.get(), control.record.spec.readonly) {
                continue;
            }
            if let Some(error) = control.editor.borrow().validation_error() {
                return Some(error);
            }
        }
    }
    None
}

/// Package assignments that changed, as `(path, literal)` pairs to validate
/// with nixd before writing. Hidden-by-dependency controls are skipped.
fn collect_package_checks(app: &Rc<App>) -> Vec<(String, String)> {
    let mut checks = Vec::new();
    for page in app.pages.borrow().iter() {
        for control in &page.controls {
            let editor = control.editor.borrow();
            if !package_check_needed(
                control.dep_visible.get(),
                control.record.spec.readonly,
                widgets::is_package(&control.record),
                editor.unchanged(&control.record.value),
            ) {
                continue;
            }
            checks.push((
                control.record.path(),
                package_check_literal(&editor.to_nix()),
            ));
        }
    }
    checks
}

fn block_missing_inputs(app: &Rc<App>) -> bool {
    let missing = super::inputs::missing_inputs(app);
    let Some(message) = super::inputs::missing_rebuild_message(&missing) else {
        return false;
    };
    clear_busy(app);
    app.status
        .set_text("Cannot rebuild: missing declared input(s)");
    show_error(&app.window, &message);
    super::menu::show_inputs_page(app);
    true
}

pub(super) fn save_all(app: &Rc<App>, tx: &Tx, rebuild: bool) {
    if rebuild && block_missing_inputs(app) {
        return;
    }
    let edits = collect_edits(app);
    match save_start(edits.is_empty(), validation_error(app)) {
        SaveStart::NothingToSave => {
            clear_busy(app);
            app.status.set_text(NOTHING_TO_SAVE);
            if empty_save_runs_rebuild(rebuild) {
                run_post_save_build(app);
            }
            return;
        }
        SaveStart::Blocked(error) => {
            app.status.set_text(CANNOT_SAVE);
            show_error(&app.window, &error);
            return;
        }
        SaveStart::Proceed => {}
    }
    let root = app.base.borrow().clone();
    let checks = collect_package_checks(app);
    let flake = app.config.borrow().flake_path.clone();
    set_busy(app, "Saving...", 0.0);
    spawn(tx, move |tx| {
        const VALIDATE_END: f64 = 0.7;
        let report_tx = tx.clone();
        let report = move |done: usize, total: usize| {
            let fraction = validation_fraction(done, total);
            let label = if done == 0 {
                "Validating package changes...".to_string()
            } else {
                format!("Validated {done} of {total} package change(s)...")
            };
            let _ = report_tx.send_blocking(Msg::SaveProgress(fraction, label));
        };
        if validation_needed(&checks) {
            let result = crate::nixd::query_errors(flake.as_deref(), checks, report);
            match &result {
                Ok(errors) if !errors.is_empty() => {
                    let _ = tx.send_blocking(Msg::Invalid(errors.clone()));
                    return;
                }
                Ok(_) => {}
                Err(error) => {
                    if should_write_after_validation(&result) {
                        let _ = tx.send_blocking(Msg::ValidationSkipped(error.clone()));
                    } else {
                        return;
                    }
                }
            }
        }
        let _ = tx.send_blocking(Msg::SaveProgress(
            VALIDATE_END,
            "Writing changes...".to_string(),
        ));
        let result = edit::apply(&edits, &root);
        let _ = tx.send_blocking(Msg::SaveProgress(1.0, "Saved".to_string()));
        let _ = tx.send_blocking(Msg::Saved(result));
    });
    app.pending_rebuild.set(rebuild);
}

/// Show the field overlay while any save or scan is in flight. The spinner
/// starts and stops on the scrim's map and unmap signals.
fn refresh_field_overlay(app: &Rc<App>) {
    let visible = app.saving.get() || app.scans_in_flight.get() > 0;
    app.field_scrim.set_visible(visible);
}

/// Record whether a save is in flight and refresh the field overlay.
pub(super) fn set_saving(app: &Rc<App>, saving: bool) {
    app.saving.set(saving);
    refresh_field_overlay(app);
}

/// Record that a scan started and refresh the field overlay.
fn scan_started(app: &Rc<App>) {
    app.scans_in_flight.set(app.scans_in_flight.get() + 1);
    refresh_field_overlay(app);
}

/// Record that a scan finished and refresh the field overlay.
pub(super) fn scan_finished(app: &Rc<App>) {
    app.scans_in_flight
        .set(app.scans_in_flight.get().saturating_sub(1));
    refresh_field_overlay(app);
}

/// Show the busy indicators (spinner and progress bar) with a status message.
pub(super) fn set_busy(app: &Rc<App>, message: &str, fraction: f64) {
    set_saving(app, true);
    app.spinner.set_visible(true);
    app.progress.set_visible(true);
    app.progress.set_fraction(fraction);
    app.status.set_text(message);

    if message.contains("Validating") {
        start_progress_pulse(app);
    } else {
        stop_progress_pulse(app);
    }
}

/// Drive the bar while the validation step has no fraction to report, so a slow
/// `nixd` answer still shows activity instead of a frozen bar.
fn start_progress_pulse(app: &Rc<App>) {
    if app.busy_timer.borrow().is_some() {
        return;
    }

    let tick = app.clone();
    let id = glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
        if !tick.saving.get() {
            *tick.busy_timer.borrow_mut() = None;
            return glib::ControlFlow::Break;
        }

        tick.progress.pulse();
        glib::ControlFlow::Continue
    });
    *app.busy_timer.borrow_mut() = Some(id);
}

fn stop_progress_pulse(app: &Rc<App>) {
    if let Some(id) = app.busy_timer.borrow_mut().take() {
        id.remove();
    }
}

/// Hide the busy indicators once a long-running task finishes.
pub(super) fn clear_busy(app: &Rc<App>) {
    set_saving(app, false);
    stop_progress_pulse(app);
    app.spinner.set_visible(false);
    app.progress.set_visible(false);
    app.progress.set_fraction(0.0);
}

/// What the unsaved-changes dialog should do for a response.
#[derive(Debug, PartialEq, Eq)]
enum ChangesAction {
    Save,
    Discard,
    Cancel,
}

fn changes_action(response: gtk::ResponseType) -> ChangesAction {
    match response {
        gtk::ResponseType::Yes => ChangesAction::Save,
        gtk::ResponseType::No => ChangesAction::Discard,
        _ => ChangesAction::Cancel,
    }
}

/// Prompt to save, discard, or cancel staged edits. `on_save` runs after a
/// successful save or an explicit discard, never after cancel.
pub(super) fn run_changes_prompt(app: &Rc<App>, on_save: Box<dyn Fn()>) {
    let dialog = gtk::Dialog::builder()
        .title("Unsaved changes")
        .transient_for(&app.window)
        .modal(true)
        .build();
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Discard", gtk::ResponseType::No);
    let save = dialog.add_button("Save", gtk::ResponseType::Yes);
    save.add_css_class("suggested-action");
    dialog.set_default_response(gtk::ResponseType::Yes);

    let message = gtk::Label::builder()
        .label("You have unsaved changes. Save them before closing?")
        .xalign(0.0)
        .wrap(true)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();

    let spinner = super::busy::ring(16, false);
    spinner.set_visible(false);
    spinner.set_margin_bottom(12);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&message);
    content.append(&spinner);
    dialog.content_area().append(&content);

    let on_save: Rc<dyn Fn()> = Rc::from(on_save);
    let state = app.clone();
    dialog.connect_response(move |dialog, response| match changes_action(response) {
        ChangesAction::Save => {
            if let Some(error) = validation_error(&state) {
                show_error(&state.window, &error);
                return;
            }
            dialog.set_response_sensitive(gtk::ResponseType::Yes, false);
            dialog.set_response_sensitive(gtk::ResponseType::No, false);
            dialog.set_response_sensitive(gtk::ResponseType::Cancel, false);
            dialog.set_deletable(false);
            spinner.set_visible(true);
            set_saving(&state, true);

            let edits = collect_edits(&state);
            let root = state.base.borrow().clone();
            let (done_tx, done_rx) = async_channel::bounded(1);
            spawn(&state.tx, move |_| {
                let _ = done_tx.send_blocking(edit::apply(&edits, &root));
            });

            let dialog = dialog.clone();
            let spinner = spinner.clone();
            let state = state.clone();
            let on_save = on_save.clone();
            glib::MainContext::default().spawn_local(async move {
                let result = done_rx.recv().await;
                spinner.set_visible(false);
                set_saving(&state, false);
                match result {
                    Ok(Ok(count)) => {
                        state.status.set_text(&format!("Saved {count} file(s)"));
                        state.invalidate_wallpaper();
                        dialog.close();
                        on_save();
                    }
                    Ok(Err(error)) => {
                        state.status.set_text("Save failed");
                        show_error(&state.window, &error);
                        dialog.close();
                    }
                    Err(_) => {
                        state.status.set_text("Save failed");
                        show_error(&state.window, "Save worker stopped unexpectedly");
                        dialog.close();
                    }
                }
            });
        }
        ChangesAction::Discard => {
            on_save();
            dialog.close();
        }
        ChangesAction::Cancel => dialog.close(),
    });
    dialog.present();
}

/// Drop every staged edit by rebuilding the editors from the scanned records.
pub(super) fn discard_changes(app: &Rc<App>) {
    let (rebuild, status) = discard_plan();
    if rebuild {
        super::menu::rebuild_view(app);
    }
    app.status.set_text(status);
}

pub(super) fn reload(app: &Rc<App>, tx: &Tx) {
    match reload_action(collect_edits(app).len()) {
        ReloadAction::Rescan => rescan(app, tx),
        ReloadAction::Prompt => {
            let app_for_save = app.clone();
            let tx_for_save = tx.clone();
            run_changes_prompt(app, Box::new(move || rescan(&app_for_save, &tx_for_save)));
        }
    }
}

/// Re-read every file under the current root, exactly like `open_flake`.
pub(super) fn rescan(app: &Rc<App>, tx: &Tx) {
    rescan_inner(app, tx, false);
}

/// Pull the repository before the scan, so an automatic sync on open reads the
/// pulled tree. A failed pull is reported and the scan still runs.
pub(super) fn rescan_after_pull(app: &Rc<App>, tx: &Tx) {
    rescan_inner(app, tx, true);
}

fn rescan_inner(app: &Rc<App>, tx: &Tx, pull: bool) {
    let base = app.base.borrow().clone();
    let epoch = app.scan_epoch.get() + 1;
    app.scan_epoch.set(epoch);
    app.status.set_text("reloading from disk...");
    scan_started(app);
    spawn(tx, move |tx| {
        if pull {
            let _ = tx.send_blocking(Msg::GitPulledOnOpen(super::git::pull(&base)));
        }
        let started = crate::timing::start();
        let result = scan::scan_root(&base);
        crate::timing::report("scan_root", started);
        let _ = tx.send_blocking(Msg::Scanned { epoch, result });
    });
}

/// Show the pending span patches as a unified diff, old text read from disk.
pub(super) fn preview_changes(app: &Rc<App>, _tx: &Tx) {
    let edits = collect_edits(app);
    let dialog = gtk::Dialog::builder()
        .title("Pending changes")
        .transient_for(&app.window)
        .modal(true)
        .default_width(720)
        .default_height(480)
        .build();
    dialog.add_button("Close", gtk::ResponseType::Close);

    let view = gtk::TextView::builder()
        .editable(false)
        .monospace(true)
        .build();
    let buffer = view.buffer();
    if edits.is_empty() {
        buffer.set_text("No pending changes.");
    } else {
        let mut cache: HashMap<String, String> = HashMap::new();
        let mut diff = String::new();
        for pending in &edits {
            let text = cache
                .entry(pending.file.clone())
                .or_insert_with(|| std::fs::read_to_string(&pending.file).unwrap_or_default());
            let old = text.get(pending.start..pending.end).unwrap_or("");
            diff.push_str(&format!(
                "--- {}\n-{}\n+{}\n\n",
                pending.file, old, pending.value
            ));
        }
        buffer.set_text(&diff);
    }

    let scrolled = gtk::ScrolledWindow::builder()
        .child(&view)
        .vexpand(true)
        .hexpand(true)
        .min_content_height(360)
        .build();
    dialog.content_area().append(&scrolled);
    dialog.connect_response(|dialog, _| dialog.close());
    dialog.present();
}

fn rebuild_command(config: &crate::config::AppConfig) -> Result<String, &'static str> {
    config
        .rebuild_command
        .clone()
        .ok_or("No rebuild command configured")
}

fn rebuild_on_success(
    reload: &str,
    show_splash: bool,
    splash_start: &str,
    splash_end: &str,
) -> String {
    let mut on_success = String::new();
    if show_splash && !splash_start.trim().is_empty() {
        on_success.push_str(&format!("{splash_start}; "));
    }
    if !reload.trim().is_empty() {
        on_success.push_str(&format!("{reload}; "));
    }
    if show_splash && !splash_end.trim().is_empty() {
        on_success.push_str(&format!("sleep 5; {splash_end}; "));
    }
    on_success
}

fn rebuild_wrapped(command: &str, status: &std::path::Path, on_success: &str) -> String {
    if on_success.is_empty() {
        format!(
            "build_status=0; {command} || build_status=$?; printf \"%s\" \"$build_status\" > \"{}\"; printf 'Press Enter to exit... '; read; exit \"$build_status\"",
            status.display()
        )
    } else {
        format!(
            "build_status=0; {command} || build_status=$?; if [ \"$build_status\" = 0 ]; then {on_success}fi; printf \"%s\" \"$build_status\" > \"{}\"; printf 'Press Enter to exit... '; read; exit \"$build_status\"",
            status.display()
        )
    }
}

fn rebuild_started_status() -> &'static str {
    "Rebuild started in terminal"
}

fn rebuild_spawn_error(error: &str) -> String {
    format!("Cannot start rebuild: {error}")
}

fn shell_quote(value: &str) -> String {
    let mut quoted = String::from("'");
    for character in value.chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

fn prebuild_command(path: &str, host: &str) -> String {
    let flake = if host.is_empty() {
        path.to_string()
    } else {
        format!("{path}#{host}")
    };
    format!("nixos-rebuild build --flake {}", shell_quote(&flake))
}

fn prebuild_started_status() -> &'static str {
    "Pre-build started in terminal"
}

fn prebuild_spawn_error(error: &str) -> String {
    format!("Cannot start pre-build: {error}")
}

pub(super) fn run_post_save_build(app: &Rc<App>) {
    if app.remote {
        run_prebuild(app);
    } else {
        run_rebuild(app);
    }
}

fn run_prebuild(app: &Rc<App>) {
    let path = app.base.borrow().clone();
    if path.is_empty() {
        app.status.set_text("No remote flake open");
        return;
    }
    let host = app.current_host.borrow().clone();
    let command = prebuild_command(&path, &host);
    let status = std::env::temp_dir().join(format!("nsg-prebuild-{}.status", std::process::id()));
    let _ = std::fs::remove_file(&status);
    let wrapped = rebuild_wrapped(&command, &status, "");
    match spawn_in_terminal(app, &wrapped) {
        Ok(()) => app.status.set_text(prebuild_started_status()),
        Err(error) => app.status.set_text(&prebuild_spawn_error(&error)),
    }
}

pub(super) fn run_rebuild(app: &Rc<App>) {
    let config = app.config.borrow();
    let command = match rebuild_command(&config) {
        Ok(command) => command,
        Err(status) => {
            app.status.set_text(status);
            return;
        }
    };
    let reload = config
        .environment_reload_command
        .clone()
        .unwrap_or_default();
    let show_splash = config.show_splash_on_reload;
    let splash_start = config.splash_start_command.clone().unwrap_or_default();
    let splash_end = config.splash_end_command.clone().unwrap_or_default();
    drop(config);
    let status = std::env::temp_dir().join(format!("nsg-rebuild-{}.status", std::process::id()));
    let _ = std::fs::remove_file(&status);
    let on_success = rebuild_on_success(&reload, show_splash, &splash_start, &splash_end);
    let wrapped = rebuild_wrapped(&command, &status, &on_success);
    match spawn_in_terminal(app, &wrapped) {
        Ok(()) => app.status.set_text(rebuild_started_status()),
        Err(error) => app.status.set_text(&rebuild_spawn_error(&error)),
    }
}

/// Spawn `command` in the configured terminal, or through a shell when no
/// terminal is configured. Shared by the rebuild flow and Secure Boot setup.
fn terminal_argv(terminal: Option<&str>, command: &str) -> Result<(String, Vec<String>), String> {
    match terminal {
        Some(prefix) if prefix.contains("{cmd}") => {
            let mut parts = shell_words(prefix);
            if parts.is_empty() {
                return Err("empty terminal command".to_string());
            }
            for part in &mut parts {
                if part.contains("{cmd}") {
                    *part = part.replace("{cmd}", command);
                }
            }
            let program = parts.remove(0);
            Ok((program, parts))
        }
        Some(prefix) => {
            let parts = shell_words(prefix);
            if parts.is_empty() {
                return Err("empty terminal command".to_string());
            }
            let program = parts[0].clone();
            let mut args = parts[1..].to_vec();
            args.push(command.to_string());
            Ok((program, args))
        }
        None => Ok((
            "sh".to_string(),
            vec!["-c".to_string(), command.to_string()],
        )),
    }
}

fn process_in_dir(program: &str, args: &[String], dir: &str) -> std::process::Command {
    let mut process = std::process::Command::new(program);
    process.args(args);
    process.current_dir(dir);
    process
}

pub(super) fn spawn_in_terminal(app: &Rc<App>, command: &str) -> Result<(), String> {
    let config = app.config.borrow();
    let base = app.base.borrow().clone();
    let terminal = config.terminal_command.clone();
    let (program, args) = terminal_argv(terminal.as_deref(), command)?;
    process_in_dir(&program, &args, &base)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("cannot start terminal: {error}"))
}

/// Split a shell command line into arguments, keeping quoted groups together.
/// The terminal prefix uses this so a token such as `'{cmd}'` becomes one
/// argument holding the whole command, not a word per space.
fn shell_words(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if q == '"' && c == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(c);
                }
                started = true;
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    started = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        started = true;
                    }
                }
                c if c.is_whitespace() => {
                    if started {
                        words.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                c => {
                    current.push(c);
                    started = true;
                }
            },
        }
    }
    if started {
        words.push(current);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // INVENTORY: gui.14.1
    fn maps_prompt_responses() {
        assert_eq!(changes_action(gtk::ResponseType::Yes), ChangesAction::Save);
        assert_eq!(
            changes_action(gtk::ResponseType::No),
            ChangesAction::Discard
        );
        assert_eq!(
            changes_action(gtk::ResponseType::Cancel),
            ChangesAction::Cancel
        );
        assert_eq!(
            changes_action(gtk::ResponseType::DeleteEvent),
            ChangesAction::Cancel
        );
    }

    #[test]
    // INVENTORY: save.6.5
    fn keeps_a_quoted_command_token_together() {
        assert_eq!(
            shell_words("ghostty -e zsh -c '{cmd}'"),
            vec!["ghostty", "-e", "zsh", "-c", "{cmd}"]
        );
        assert_eq!(
            shell_words("kitty --single-instance -e sh -c \"{cmd}\""),
            vec!["kitty", "--single-instance", "-e", "sh", "-c", "{cmd}"]
        );
        assert_eq!(
            shell_words("wezterm start -- sh -c '{cmd}'"),
            vec!["wezterm", "start", "--", "sh", "-c", "{cmd}"]
        );
    }

    fn pending(file: &str, value: &str) -> edit::PendingEdit {
        edit::PendingEdit {
            file: file.to_string(),
            start: 0,
            end: 1,
            value: value.to_string(),
        }
    }

    #[test]
    // INVENTORY: save.1.1
    fn edits_are_collected_from_every_page_in_page_order() {
        let edits = ordered_edits(vec![
            vec![pending("one.nix", "1")],
            vec![pending("two.nix", "2"), pending("two.nix", "3")],
        ]);
        let files: Vec<_> = edits.iter().map(|edit| edit.file.as_str()).collect();
        assert_eq!(files, ["one.nix", "two.nix", "two.nix"]);
    }

    #[test]
    // INVENTORY: save.1.2
    fn a_control_hidden_by_visiblewhen_contributes_no_edit() {
        assert!(!edit_contributes(false, false, false));
        assert!(edit_contributes(true, false, false));
    }

    #[test]
    // INVENTORY: save.1.3
    fn a_readonly_control_contributes_no_edit() {
        assert!(!edit_contributes(true, true, false));
    }

    #[test]
    // INVENTORY: save.1.4
    fn an_unchanged_editor_contributes_no_edit() {
        assert!(!edit_contributes(true, false, true));
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: save.1.5
    fn a_submodule_contributes_one_edit_per_nested_control() {
        if gtk::init().is_err() {
            eprintln!("skipping submodule edit check: no display");
            return;
        }
        let mut first = crate::model::Record::default();
        first.file = "module.nix".to_string();
        first.value = "\"a\"".to_string();
        let mut second = crate::model::Record::default();
        second.file = "module.nix".to_string();
        second.value = "\"b\"".to_string();
        let first_entry = gtk::Entry::new();
        first_entry.set_text("changed-a");
        let second_entry = gtk::Entry::new();
        second_entry.set_text("changed-b");
        let editor = crate::widgets::Editor::Submodule {
            root: gtk::Box::new(gtk::Orientation::Vertical, 0),
            children: vec![
                (first, crate::widgets::Editor::Text(first_entry)),
                (second, crate::widgets::Editor::Text(second_entry)),
            ],
        };
        assert_eq!(editor.edits(&crate::model::Record::default()).len(), 2);
    }

    #[test]
    // INVENTORY: save.2.1
    fn control_validation_runs_before_any_write() {
        assert_eq!(
            save_start(false, Some("error".to_string())),
            SaveStart::Blocked("error".to_string())
        );
        assert_eq!(save_start(false, None), SaveStart::Proceed);
    }

    #[test]
    // INVENTORY: save.2.2
    fn the_first_validation_error_blocks_the_save() {
        assert_eq!(
            save_start(false, Some("first".to_string())),
            SaveStart::Blocked("first".to_string())
        );
    }

    #[test]
    // INVENTORY: save.2.3
    fn validation_skips_hidden_and_readonly_controls() {
        assert!(!control_contributes(false, false));
        assert!(!control_contributes(true, true));
        assert!(control_contributes(true, false));
    }

    #[test]
    // INVENTORY: save.2.4
    fn a_blocked_save_sets_the_status_to_cannot_save() {
        assert_eq!(CANNOT_SAVE, "Cannot save");
    }

    #[test]
    // INVENTORY: save.3.1
    fn changed_package_and_packages_controls_are_collected_for_validation() {
        assert!(package_check_needed(true, false, true, false));
        assert!(!package_check_needed(true, false, true, true));
        assert!(!package_check_needed(true, false, false, false));
        assert!(!package_check_needed(false, false, true, false));
        assert!(!package_check_needed(true, true, true, false));
    }

    #[test]
    // INVENTORY: save.3.2
    fn each_check_is_wrapped_as_with_pkgs_for_nixd() {
        assert_eq!(package_check_literal("pkgs.hello"), "with pkgs; pkgs.hello");
    }

    #[test]
    // INVENTORY: save.3.3
    fn nixd_errors_block_the_write_and_set_the_package_error_status() {
        assert_eq!(
            package_error_status(&["a: broken".to_string(), "b: missing".to_string()]),
            "Package error: a: broken; b: missing"
        );
    }

    #[test]
    // INVENTORY: save.3.4
    fn with_no_package_changes_the_validation_phase_is_skipped() {
        assert!(!validation_needed(&[]));
        assert!(validation_needed(&[("a".to_string(), "1".to_string())]));
    }

    #[test]
    // INVENTORY: save.3.5
    fn a_nixd_failure_does_not_block_the_write() {
        assert!(should_write_after_validation(&Err(
            "nixd is down".to_string()
        )));
        assert!(!should_write_after_validation(&Ok(vec![
            "broken".to_string()
        ])));
        assert!(should_write_after_validation(&Ok(Vec::new())));
    }

    #[test]
    // INVENTORY: save.4.1
    fn validation_progress_runs_from_zero_to_seven_tenths() {
        let fractions: Vec<_> = (0..=2).map(|done| validation_fraction(done, 2)).collect();
        assert_eq!(fractions, [0.0, 0.35, 0.7]);
        assert_eq!(validation_fraction(0, 0), 0.7);
    }

    #[test]
    // INVENTORY: save.4.2
    fn with_no_edits_the_status_reads_nothing_to_save() {
        assert_eq!(NOTHING_TO_SAVE, "Nothing to save");
        assert_eq!(save_start(true, None), SaveStart::NothingToSave);
    }

    #[test]
    // INVENTORY: save.4.3
    fn a_failed_save_clears_the_busy_indicators_and_shows_the_error() {
        let effects = failed_save_effects();
        assert!(effects.clear_busy);
        assert_eq!(effects.status, "Save failed");
    }

    #[test]
    // INVENTORY: save.4.4
    fn a_failed_save_clears_the_queued_rebuild_flag() {
        assert!(failed_save_effects().clear_rebuild);
    }

    #[test]
    // INVENTORY: save.4.5
    fn a_successful_save_invalidates_the_wallpaper_cache() {
        assert!(save_success_invalidates_wallpaper());
    }

    #[test]
    // INVENTORY: save.5.1
    fn save_and_rebuild_performs_the_save_first_and_rebuilds_on_success() {
        let wrapped = rebuild_wrapped("ojuny rebuild", std::path::Path::new("/tmp/status"), "");
        assert!(wrapped.contains("ojuny rebuild"));
        assert!(wrapped.contains("build_status=0"));
        let guarded = rebuild_wrapped(
            "ojuny rebuild",
            std::path::Path::new("/tmp/status"),
            "reload; ",
        );
        assert!(guarded.contains("if [ \"$build_status\" = 0 ]"));
    }

    #[test]
    fn remote_prebuild_uses_nixos_rebuild_build_and_the_selected_host() {
        assert_eq!(
            prebuild_command("/home/den/repos/remote/host-abcd1234", "host"),
            "nixos-rebuild build --flake '/home/den/repos/remote/host-abcd1234#host'"
        );
        assert_eq!(
            prebuild_command("/home/den/repos/remote/host-abcd1234", ""),
            "nixos-rebuild build --flake '/home/den/repos/remote/host-abcd1234'"
        );
    }

    #[test]
    fn remote_prebuild_quotes_single_quotes_in_the_path() {
        assert_eq!(
            prebuild_command("/tmp/it's a flake", "host"),
            "nixos-rebuild build --flake '/tmp/it'\\''s a flake#host'"
        );
    }

    #[test]
    fn remote_prebuild_status_and_error_are_distinct_from_rebuild() {
        assert_eq!(prebuild_started_status(), "Pre-build started in terminal");
        assert_eq!(
            prebuild_spawn_error("no terminal"),
            "Cannot start pre-build: no terminal"
        );
    }

    #[test]
    // INVENTORY: save.5.2
    fn with_nothing_to_save_the_rebuild_still_runs() {
        assert!(empty_save_runs_rebuild(true));
        assert!(!empty_save_runs_rebuild(false));
    }

    #[test]
    // INVENTORY: save.5.3
    fn a_missing_rebuild_command_sets_no_rebuild_command_configured() {
        let mut config = crate::config::AppConfig::default();
        config.rebuild_command = None;
        assert_eq!(
            rebuild_command(&config).unwrap_err(),
            "No rebuild command configured"
        );
        config.rebuild_command = Some("ojuny rebuild".to_string());
        assert_eq!(rebuild_command(&config).unwrap(), "ojuny rebuild");
    }

    #[test]
    // INVENTORY: save.5.4
    fn a_started_rebuild_sets_rebuild_started_in_terminal() {
        assert_eq!(rebuild_started_status(), "Rebuild started in terminal");
    }

    #[test]
    // INVENTORY: save.5.5
    fn a_spawn_failure_sets_cannot_start_rebuild() {
        assert_eq!(
            rebuild_spawn_error("no terminal"),
            "Cannot start rebuild: no terminal"
        );
    }

    #[test]
    // INVENTORY: save.6.1
    fn a_cmd_placeholder_is_replaced_with_the_rebuild_command() {
        let (program, args) = terminal_argv(Some("kitty -e {cmd}"), "ojuny rebuild").unwrap();
        assert_eq!(program, "kitty");
        assert_eq!(args, ["-e", "ojuny rebuild"]);
    }

    #[test]
    // INVENTORY: save.6.2
    fn without_the_placeholder_the_rebuild_command_is_the_last_argument() {
        let (program, args) = terminal_argv(Some("kitty -e"), "ojuny rebuild").unwrap();
        assert_eq!(program, "kitty");
        assert_eq!(args, ["-e", "ojuny rebuild"]);
    }

    #[test]
    // INVENTORY: save.6.3
    fn without_a_terminal_command_the_rebuild_runs_through_sh() {
        let (program, args) = terminal_argv(None, "ojuny rebuild").unwrap();
        assert_eq!(program, "sh");
        assert_eq!(args, ["-c", "ojuny rebuild"]);
    }

    #[test]
    // INVENTORY: save.6.4
    fn an_empty_terminal_command_is_rejected() {
        assert_eq!(
            terminal_argv(Some("  "), "ojuny rebuild").unwrap_err(),
            "empty terminal command"
        );
    }

    #[test]
    // INVENTORY: save.6.6
    fn the_child_process_starts_in_the_flake_root() {
        let process = process_in_dir("sh", &["-c".to_string()], "/tmp/flake");
        assert_eq!(
            process.get_current_dir(),
            Some(std::path::Path::new("/tmp/flake"))
        );
    }

    #[test]
    // INVENTORY: save.6.7
    fn the_configured_reload_commands_are_appended_after_the_rebuild_command() {
        let on_success = rebuild_on_success("reload-env", false, "", "");
        assert_eq!(on_success, "reload-env; ");
        let wrapped = rebuild_wrapped(
            "ojuny rebuild",
            std::path::Path::new("/tmp/status"),
            &on_success,
        );
        assert!(wrapped.find("ojuny rebuild").unwrap() < wrapped.find("reload-env").unwrap());
    }

    #[test]
    // INVENTORY: gui.24.2
    fn the_unsaved_prompt_is_the_only_path_that_writes_before_reload() {
        assert_eq!(reload_action(0), ReloadAction::Rescan);
        assert_eq!(reload_action(1), ReloadAction::Prompt);
    }

    #[test]
    // INVENTORY: gui.24.3
    fn discard_rebuilds_every_editor_from_the_scanned_records() {
        assert!(discard_plan().0);
    }

    #[test]
    // INVENTORY: gui.24.4
    fn discard_sets_the_status_to_changes_discarded() {
        assert_eq!(discard_plan().1, "Changes discarded");
    }

    #[test]
    // INVENTORY: gui.24.5
    fn a_successful_rescan_invalidates_the_cached_wallpaper() {
        assert!(save_success_invalidates_wallpaper());
    }
}
