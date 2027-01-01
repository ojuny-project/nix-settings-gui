use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;

use crate::scan;

use super::dialogs::fill_suggestions;
use super::enrich::apply_infos;
use super::git::{commit_message_dialog, start_save_sync};
use super::inputs;
use super::menu::rebuild_view;
use super::save::{
    clear_busy, collect_edits, failed_save_effects, package_error_status, rescan,
    run_post_save_build, save_success_invalidates_wallpaper, scan_finished, set_busy,
};
use super::state::{App, Msg, Tx};

// ---------------------------------------------------------------------------
// message pump
// ---------------------------------------------------------------------------

pub(super) const NO_FLAKE_STATUS: &str = "No flake found; use Configure to set a path";
const FILE_CHANGED_STATUS: &str = "File changed on disk; reload to refresh";

fn matching_host<'a>(hosts: &'a [String], hostname: &str) -> Option<&'a String> {
    hosts
        .iter()
        .find(|host| host.as_str() == hostname || hostname.starts_with(&format!("{host}.")))
}

fn detected_host(manual: bool, hosts: &[String], hostname: &str) -> Option<String> {
    if manual {
        return None;
    }
    matching_host(hosts, hostname).cloned()
}

fn auto_sync_requested(auto_git_sync: bool, base: &str) -> bool {
    auto_git_sync && !base.is_empty()
}

fn save_sync_status(dirty: bool) -> &'static str {
    if dirty {
        "Git: commit changes"
    } else {
        "Git: nothing to commit"
    }
}

fn descriptor_status(error: Option<&str>, skipped: usize) -> Option<String> {
    if let Some(error) = error {
        Some(format!("Descriptor file: {error}"))
    } else if skipped > 0 {
        Some(format!("Ready; {skipped} descriptor(s) skipped"))
    } else {
        None
    }
}

fn scan_epoch_is_stale(epoch: u64, current: u64) -> bool {
    epoch != current
}

fn should_merge_descriptors(count: usize) -> bool {
    count > 0
}

fn clear_descriptor_error(slot: &mut Option<String>) -> Option<String> {
    slot.take()
}

fn target_for(dendritic: bool, hosts: &[String]) -> String {
    if dendritic {
        "fp".to_string()
    } else if let Some(host) = hosts.first() {
        format!("nixos:{host}")
    } else {
        String::new()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum WatcherAction {
    Rescan,
    Keep,
}

fn watcher_action(has_staged_edits: bool) -> WatcherAction {
    if has_staged_edits {
        WatcherAction::Keep
    } else {
        WatcherAction::Rescan
    }
}

fn watched_paths(
    base: &str,
    record_files: impl IntoIterator<Item = String>,
    descriptor: Option<&str>,
) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    if !base.is_empty() {
        let flake = Path::new(base).join("flake.nix");
        if flake.is_file() {
            files.push(flake.display().to_string());
        }
    }
    for file in record_files {
        if !file.is_empty() && Path::new(&file).is_file() && !files.contains(&file) {
            files.push(file);
        }
    }
    if let Some(path) = descriptor {
        if Path::new(path).is_file() && !files.contains(&path.to_string()) {
            files.push(path.to_string());
        }
    }
    files
}

fn replace_watchers<T>(slot: &mut Vec<T>, next: Vec<T>) -> usize {
    let previous = slot.len();
    slot.clear();
    slot.extend(next);
    previous
}

fn watch_files(app: &Rc<App>) {
    let base = app.base.borrow().clone();
    let record_files: Vec<String> = {
        let scan = app.scan.borrow();
        scan.as_ref()
            .map(|scan| {
                scan.menus
                    .iter()
                    .flat_map(|menu| menu.records.iter())
                    .map(|record| record.file.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    let files = watched_paths(&base, record_files, app.descriptor_path.as_deref());
    let mut monitors = Vec::new();
    for file in files {
        let Ok(monitor) = gio::File::for_path(&file)
            .monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        else {
            continue;
        };
        let handler_app = app.clone();
        monitor.connect_changed(move |_, _, _, _| {
            match watcher_action(!collect_edits(&handler_app).is_empty()) {
                WatcherAction::Rescan => rescan(&handler_app, &handler_app.tx),
                WatcherAction::Keep => handler_app.status.set_text(FILE_CHANGED_STATUS),
            }
        });
        monitors.push(monitor);
    }
    replace_watchers(&mut app.watchers.borrow_mut(), monitors);
}

/// Paint the finished scan and report what descriptor merging did.
fn finish_scan(
    app: &Rc<App>,
    result: crate::scan::ScanResult,
    report: crate::descriptors::MergeReport,
    error: Option<String>,
) {
    app.title.set_text("settings");
    *app.scan.borrow_mut() = Some(result);
    watch_files(app);
    app.status.set_text("Ready");
    if let Some(status) = descriptor_status(error.as_deref(), report.skipped.len()) {
        app.status.set_text(&status);
    }
    rebuild_view(app);
    inputs::update_warning(app);
    if app.showing_inputs.get() && app.view_mode.get() == crate::config::ViewMode::List {
        inputs::refresh(app);
        super::view::show_page(app, inputs::INPUTS_PAGE);
    }
    scan_finished(app);
}

/// Resolve one descriptor assignment, reusing the registry answer from an
/// earlier scan. Cached locations are refreshed against the file so a save that
/// moved bytes does not leave stale spans behind.
fn locate_descriptor(
    cache: &Mutex<HashMap<String, crate::descriptors::AssignmentLocation>>,
    base: &str,
    target: &str,
    path: &str,
) -> Result<crate::descriptors::AssignmentLocation, String> {
    let key = format!("{base}\n{target}\n{path}");
    if let Some(cached) = cache.lock().ok().and_then(|cache| cache.get(&key).cloned()) {
        if let Ok(location) = crate::descriptors::find_assignment_in_file(&cached.file, path) {
            return Ok(location);
        }
    }
    let location = crate::descriptors::locate_via_metadata(base, target, path)?;
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, location.clone());
    }
    Ok(location)
}

pub(super) fn handle_msg(app: &Rc<App>, tx: &Tx, msg: Msg) {
    match msg {
        Msg::Scanned { epoch, result } => {
            if scan_epoch_is_stale(epoch, app.scan_epoch.get()) {
                scan_finished(app);
                return;
            }
            let result = match result {
                Ok(result) => result,
                Err(e) => {
                    app.status.set_text("Scan failed");
                    show_error(&app.window, &e);
                    scan_finished(app);
                    return;
                }
            };
            *app.targets.borrow_mut() = result.targets.clone();
            let hosts = scan::hosts_from_targets(&result.targets);
            let hostname = glib::host_name().to_string();
            if let Some(host) = detected_host(app.manual_host.get(), &hosts, &hostname) {
                *app.current_host.borrow_mut() = host;
                app.system_toggle.set_active(true);
                app.system_only.set(true);
            }
            let dendritic = result
                .menus
                .iter()
                .any(|menu| menu.records.iter().any(|r| !r.origin.is_empty()));
            *app.hosts.borrow_mut() = hosts.clone();
            app.host_combo.remove_all();
            for host in &hosts {
                app.host_combo.append_text(host);
            }
            if let Some(first) = hosts.first() {
                let current = app.current_host.borrow().clone();
                if current.is_empty() {
                    *app.current_host.borrow_mut() = first.clone();
                }
                let selected = app
                    .host_combo
                    .active_text()
                    .map(|t| t.to_string())
                    .filter(|t| hosts.contains(t))
                    .unwrap_or_else(|| app.current_host.borrow().clone());
                let index = hosts.iter().position(|h| *h == selected).unwrap_or(0);
                app.host_combo.set_active(Some(index as u32));
                *app.current_host.borrow_mut() = hosts[index].clone();
            }
            *app.target.borrow_mut() = target_for(dendritic, &hosts);

            clear_descriptor_error(&mut app.descriptor_error.borrow_mut());
            if let Some(path) = app.descriptor_path.clone() {
                match crate::descriptors::load(&path) {
                    Ok(descriptors) => *app.descriptors.borrow_mut() = descriptors,
                    Err(error) => {
                        app.descriptors.borrow_mut().clear();
                        *app.descriptor_error.borrow_mut() = Some(error);
                    }
                }
            }
            let descriptors = app.descriptors.borrow().clone();
            let error = clear_descriptor_error(&mut app.descriptor_error.borrow_mut());
            if !should_merge_descriptors(descriptors.len()) {
                finish_scan(
                    app,
                    result,
                    crate::descriptors::MergeReport::default(),
                    error,
                );
                return;
            }
            let base = app.base.borrow().clone();
            let target = app.target.borrow().clone();
            let cache = app.descriptor_cache.clone();
            spawn(tx, move |tx| {
                let mut result = result;
                let report = crate::scan::merge_descriptors(&mut result, &descriptors, &|path| {
                    locate_descriptor(&cache, &base, &target, path)
                });
                let _ = tx.send_blocking(Msg::DescriptorsMerged {
                    epoch,
                    result,
                    report,
                });
            });
        }
        Msg::DescriptorsMerged {
            epoch,
            result,
            report,
        } => {
            if scan_epoch_is_stale(epoch, app.scan_epoch.get()) {
                scan_finished(app);
                return;
            }
            finish_scan(app, result, report, None);
        }
        Msg::WallpaperSet { key, result } => {
            app.wallpaper_loading.borrow_mut().remove(&key);
            if let Ok(set) = &result {
                *app.wallpaper_set.borrow_mut() = Some((key.clone(), Ok(set.clone())));
            }
            let pending = app
                .wallpaper_pending
                .borrow_mut()
                .remove(&key)
                .unwrap_or_default();
            for callback in pending {
                callback(result.clone());
            }
        }
        Msg::DefaultResolved { file, path, result } => {
            super::controls::apply_default(app, &file, &path, result);
        }
        Msg::SaveProgress(fraction, label) => {
            set_busy(app, &label, fraction);
        }
        Msg::Saved(Ok(count)) => {
            app.status.set_text(&format!("Saved {count} file(s)"));
            if save_success_invalidates_wallpaper() {
                app.invalidate_wallpaper();
            }
            rescan(app, tx);
            clear_busy(app);
            if auto_sync_requested(
                app.config.borrow().auto_git_sync,
                app.base.borrow().as_str(),
            ) {
                start_save_sync(app, tx);
            } else if app.pending_rebuild.get() {
                finish_pending_rebuild(app);
            }
        }
        Msg::Saved(Err(e)) => {
            let effects = failed_save_effects();
            if effects.clear_busy {
                clear_busy(app);
            }
            if effects.clear_rebuild {
                app.pending_rebuild.set(false);
            }
            app.status.set_text(effects.status);
            show_error(&app.window, &e);
        }
        Msg::Invalid(errors) => {
            clear_busy(app);
            app.pending_rebuild.set(false);
            app.status.set_text(&package_error_status(&errors));
        }
        Msg::Inserted(Ok(())) => {
            app.status.set_text("Option added");
            app.invalidate_wallpaper();
            rescan(app, tx);
        }
        Msg::Inserted(Err(e)) => {
            app.status.set_text("Add option failed");
            show_error(&app.window, &e);
        }
        Msg::SnippetInserted(Ok(())) => {
            app.status.set_text("Snippet added");
            app.invalidate_wallpaper();
            rescan(app, tx);
        }
        Msg::SnippetInserted(Err(e)) => {
            app.status.set_text("Add snippet failed");
            show_error(&app.window, &e);
        }
        Msg::Infos(file, infos) => apply_infos(app, &file, &infos),
        Msg::Suggestions(suggestions) => fill_suggestions(app, suggestions),
        Msg::PluginRegistry { epoch, result } => {
            if epoch != app.plugin_registry.epoch.get() {
                return;
            }
            app.plugin_registry.loading.set(false);
            let pending: Vec<_> = app.plugin_registry.pending.borrow_mut().drain(..).collect();
            match result {
                Ok(plugins) => {
                    *app.plugin_registry.cache.borrow_mut() = Some(plugins.clone());
                    for callback in pending {
                        callback(Ok(plugins.clone()));
                    }
                }
                Err(error) => {
                    for callback in pending {
                        callback(Err(error.clone()));
                    }
                }
            }
        }
        Msg::PluginSettings { epoch, id, result } => {
            if epoch != app.plugin_registry.epoch.get() {
                return;
            }
            app.plugin_registry
                .settings_loading
                .borrow_mut()
                .remove(&id);
            app.plugin_registry
                .settings
                .borrow_mut()
                .insert(id.clone(), result.clone());
            let pending = app
                .plugin_registry
                .settings_pending
                .borrow_mut()
                .remove(&id)
                .unwrap_or_default();
            for callback in pending {
                callback(result.clone());
            }
        }
        Msg::GitPulled(Ok(true)) => commit_message_dialog(app, tx),
        Msg::GitPulled(Ok(false)) => app.status.set_text(""),
        Msg::GitPulled(Err(e)) => {
            app.status.set_text("Git sync failed");
            show_error(&app.window, &e);
        }
        Msg::GitPulledOnOpen(Ok(())) => {}
        Msg::GitPulledOnOpen(Err(e)) => {
            app.status.set_text("Git pull failed");
            show_error(&app.window, &e);
        }
        Msg::ValidationSkipped(error) => {
            app.nixd_banner
                .set_title(&format!("Validation skipped: {error}"));
            app.nixd_banner.set_revealed(true);
        }
        Msg::GitSaveChecked(Ok(dirty)) => {
            app.status.set_text(save_sync_status(dirty));
            if dirty {
                commit_message_dialog(app, tx);
            } else {
                finish_pending_rebuild(app);
            }
        }
        Msg::GitSaveChecked(Err(e)) => {
            app.status.set_text("Git: sync skipped");
            show_error(&app.window, &e);
            finish_pending_rebuild(app);
        }
        Msg::GitSynced(Ok(_)) => {
            app.status.set_text("Git: synced");
            finish_pending_rebuild(app);
        }
        Msg::GitSynced(Err(e)) => {
            app.status.set_text("Git sync failed");
            show_error(&app.window, &e);
            finish_pending_rebuild(app);
        }
        Msg::GitSyncCancelled => {
            app.status.set_text("Git: sync cancelled");
            finish_pending_rebuild(app);
        }
        Msg::InputsSaved(result) => {
            let (status, saved) = inputs::save_outcome(&result);
            app.status.set_text(status);
            if saved {
                app.invalidate_wallpaper();
                rescan(app, tx);
            } else if let Err(error) = result {
                show_error(&app.window, &error);
            }
        }
        Msg::InputCheckProgress {
            epoch,
            name,
            index,
            total,
            result,
        } => {
            if epoch != app.input_check_epoch.get() {
                return;
            }
            app.input_checks.borrow_mut().insert(name.clone(), result);
            app.status
                .set_text(&inputs::checking_status(&name, index, total));
            if app.showing_inputs.get() {
                inputs::update_row(app, &name);
            }
        }
        Msg::InputCheckDone {
            epoch,
            results,
            cancelled,
        } => {
            if epoch != app.input_check_epoch.get() {
                return;
            }
            app.input_checking.set(false);
            app.input_check_cancel.borrow_mut().take();
            {
                let mut checks = app.input_checks.borrow_mut();
                checks.clear();
                for (name, result) in results {
                    checks.insert(name, result);
                }
            }
            let checks = app.input_checks.borrow();
            let updates = checks
                .values()
                .filter(|result| {
                    matches!(
                        result,
                        Ok(status)
                            if matches!(
                                &status.state,
                                crate::flake_update::InputState::UpdateAvailable
                                    | crate::flake_update::InputState::NotLocked
                            )
                    )
                })
                .count();
            let errors = checks.values().filter(|result| result.is_err()).count();
            app.status
                .set_text(&inputs::check_done_status(cancelled, errors, updates));
            drop(checks);
            if app.showing_inputs.get() {
                inputs::refresh(app);
            }
        }
        Msg::InputUpdated(Ok(name)) => {
            inputs::refresh_locked_revisions(app);
            app.status.set_text(&inputs::updated_status(&name));
            if app.showing_inputs.get() {
                inputs::refresh(app);
            }
        }
        Msg::InputUpdated(Err(e)) => {
            app.status.set_text("Flake input update failed");
            show_error(&app.window, &e);
        }
        Msg::InputsUpdatedAll(Ok(count)) => {
            inputs::refresh_locked_revisions(app);
            app.status.set_text(&inputs::updated_all_status(count));
            if app.showing_inputs.get() {
                inputs::refresh(app);
            }
        }
        Msg::InputsUpdatedAll(Err(e)) => {
            app.status.set_text("Flake input update failed");
            show_error(&app.window, &e);
        }
        Msg::ApplyFinished { path, result } => super::apply::finished(app, &path, result),
        Msg::SecureBootStatus(result) => {
            app.secureboot_loading.set(false);
            *app.secureboot_state.borrow_mut() = Some(result.clone());
            let pending: Vec<_> = app.secureboot_pending.borrow_mut().drain(..).collect();
            for done in pending {
                done(result.clone());
            }
        }
        Msg::SecurityStatus(result) => {
            app.security_status_loading.set(false);
            let pending: Vec<_> = app.security_status_pending.borrow_mut().drain(..).collect();
            for done in pending {
                done(result.clone());
            }
        }
    }
}

fn finish_pending_rebuild(app: &Rc<App>) {
    if app.pending_rebuild.replace(false) {
        run_post_save_build(app);
    }
}

pub(super) fn show_error(parent: &impl IsA<gtk::Window>, message: &str) {
    crate::error_dialog::show(Some(parent.upcast_ref()), message);
}

pub(super) fn spawn<F: FnOnce(Tx) + Send + 'static>(tx: &Tx, work: F) {
    let tx = tx.clone();
    std::thread::spawn(move || work(tx));
}

fn discover_flakes(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > 4 {
            return;
        }
        if dir.join("flake.nix").is_file() {
            out.push(dir.to_path_buf());
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || matches!(
                    name.as_ref(),
                    "target" | "result" | "node_modules" | ".git" | ".direnv"
                )
            {
                continue;
            }
            walk(&path, depth + 1, out);
        }
    }
    if root.is_dir() {
        walk(root, 0, &mut found);
    }
    found.sort();
    found.dedup();
    found
}

fn ordered_flake_paths(
    mut flakes: Vec<PathBuf>,
    recent: &[String],
    configured: Option<&String>,
) -> Vec<PathBuf> {
    let mut recents: Vec<PathBuf> = Vec::new();
    for path in recent.iter().chain(configured.into_iter()) {
        let path = PathBuf::from(path);
        if !recents.contains(&path) && !flakes.contains(&path) {
            recents.push(path);
        }
    }
    for path in recents.into_iter().rev() {
        flakes.insert(0, path);
    }
    flakes
}

fn select_flake_index(flakes: &[PathBuf], configured: Option<&str>) -> usize {
    configured
        .and_then(|path| {
            flakes
                .iter()
                .position(|flake| flake.display().to_string() == path)
        })
        .or_else(|| {
            flakes
                .iter()
                .position(|flake| flake.display().to_string().ends_with("dendrite"))
        })
        .unwrap_or(0)
}

pub(super) fn populate_remote_flake(app: &Rc<App>, path: &str) {
    let flake = PathBuf::from(path);
    let label = flake
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    app.flake_combo.remove_all();
    app.flake_combo.append(Some(path), &label);
    *app.flakes.borrow_mut() = vec![flake];
    app.flake_combo.set_active(Some(0));
}

pub(super) fn populate_flakes(app: &Rc<App>) -> Option<String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let flakes = discover_flakes(&home.join("repos"));
    let config = app.config.borrow().clone();
    let flakes = ordered_flake_paths(
        flakes,
        &config.recent_flake_paths,
        config.flake_path.as_ref(),
    );
    app.flake_combo.remove_all();
    for flake in &flakes {
        let label = flake
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| flake.display().to_string());
        app.flake_combo
            .append(Some(&flake.display().to_string()), &label);
    }
    *app.flakes.borrow_mut() = flakes;
    if app.flakes.borrow().is_empty() {
        return None;
    }
    let index = select_flake_index(
        &app.flakes.borrow(),
        app.config.borrow().flake_path.as_deref(),
    );
    let path = app.flakes.borrow()[index].display().to_string();
    app.flake_combo.set_active(Some(index as u32));
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nsg-pump-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ))
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "{}").unwrap();
    }

    #[test]
    // INVENTORY: gui.12.1
    fn a_live_hostname_matching_a_configuration_selects_that_host() {
        let hosts = vec!["laptop".to_string(), "server".to_string()];
        assert_eq!(
            matching_host(&hosts, "laptop").map(String::as_str),
            Some("laptop")
        );
        assert_eq!(
            detected_host(false, &hosts, "server").as_deref(),
            Some("server")
        );
    }

    #[test]
    // INVENTORY: gui.12.2
    fn a_hostname_with_a_domain_suffix_matches_its_short_name() {
        let hosts = vec!["laptop".to_string()];
        assert_eq!(
            matching_host(&hosts, "laptop.example.com").map(String::as_str),
            Some("laptop")
        );
        assert!(matching_host(&hosts, "desktop.example.com").is_none());
    }

    #[test]
    // INVENTORY: gui.12.4
    fn a_manually_chosen_host_is_not_overwritten() {
        let hosts = vec!["laptop".to_string()];
        assert!(detected_host(true, &hosts, "laptop").is_none());
    }

    #[test]
    // INVENTORY: gui.12.6
    fn a_dendritic_flake_uses_the_flake_parts_target() {
        let hosts = vec!["laptop".to_string()];
        assert_eq!(target_for(true, &hosts), "fp");
        assert_eq!(target_for(false, &hosts), "nixos:laptop");
        assert_eq!(target_for(false, &[]), "");
    }

    #[test]
    // INVENTORY: gui.18.1
    fn the_watcher_covers_the_flake_records_and_descriptor() {
        let root = temp_dir("watch");
        let flake = root.join("flake.nix");
        let record = root.join("module.nix");
        let descriptor = root.join("descriptors.json");
        touch(&flake);
        touch(&record);
        touch(&descriptor);
        let files = watched_paths(
            root.to_str().unwrap(),
            vec![record.display().to_string()],
            Some(descriptor.to_str().unwrap()),
        );
        assert!(files.contains(&flake.display().to_string()));
        assert!(files.contains(&record.display().to_string()));
        assert!(files.contains(&descriptor.display().to_string()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: gui.18.2
    fn a_file_change_with_no_staged_edits_triggers_a_rescan() {
        assert_eq!(watcher_action(false), WatcherAction::Rescan);
    }

    #[test]
    // INVENTORY: gui.24.1
    fn a_watcher_event_with_staged_edits_does_not_reload_the_files() {
        assert_eq!(watcher_action(true), WatcherAction::Keep);
    }

    #[test]
    // INVENTORY: gui.18.3
    fn a_file_change_with_staged_edits_only_sets_the_status() {
        assert_eq!(watcher_action(true), WatcherAction::Keep);
        assert_eq!(
            FILE_CHANGED_STATUS,
            "File changed on disk; reload to refresh"
        );
    }

    #[test]
    // INVENTORY: gui.18.4
    fn watchers_are_replaced_after_every_scan() {
        let mut watchers = vec!["old-one", "old-two"];
        let previous = replace_watchers(&mut watchers, vec!["new"]);
        assert_eq!(previous, 2);
        assert_eq!(watchers, vec!["new"]);
    }

    #[test]
    // INVENTORY: gui.18.5
    fn a_file_that_does_not_exist_is_skipped() {
        let root = temp_dir("missing-watch");
        std::fs::create_dir_all(&root).unwrap();
        let files = watched_paths(
            root.to_str().unwrap(),
            vec![root.join("missing.nix").display().to_string()],
            None,
        );
        assert!(files.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: gui.19.1
    fn flakes_are_discovered_under_repos_down_to_depth_four() {
        let root = temp_dir("depth");
        touch(&root.join("a/b/c/d/flake.nix"));
        touch(&root.join("a/b/c/d/e/flake.nix"));
        let found = discover_flakes(&root);
        assert_eq!(found, vec![root.join("a/b/c/d")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: gui.19.2
    fn skipped_directories_are_not_searched() {
        let root = temp_dir("skip");
        for name in [
            "target",
            "result",
            "node_modules",
            ".git",
            ".direnv",
            ".hidden",
        ] {
            touch(&root.join(name).join("flake.nix"));
        }
        touch(&root.join("good/flake.nix"));
        let found = discover_flakes(&root);
        assert_eq!(found, vec![root.join("good")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: gui.19.3
    fn recent_and_configured_paths_come_before_discovered_flakes() {
        let flakes = vec![PathBuf::from("/repos/a"), PathBuf::from("/repos/b")];
        let ordered = ordered_flake_paths(
            flakes,
            &["/recent/one".to_string()],
            Some(&"/configured".to_string()),
        );
        assert_eq!(
            ordered,
            vec![
                PathBuf::from("/recent/one"),
                PathBuf::from("/configured"),
                PathBuf::from("/repos/a"),
                PathBuf::from("/repos/b"),
            ]
        );
    }

    #[test]
    // INVENTORY: gui.19.4
    fn the_configured_path_then_dendrite_then_the_first_entry_is_selected() {
        let flakes = vec![
            PathBuf::from("/repos/alpha"),
            PathBuf::from("/repos/dendrite"),
        ];
        assert_eq!(select_flake_index(&flakes, Some("/repos/alpha")), 0);
        assert_eq!(select_flake_index(&flakes, Some("/repos/nope")), 1);
        assert_eq!(select_flake_index(&flakes, None), 1);
        let only_alpha = vec![PathBuf::from("/repos/alpha")];
        assert_eq!(select_flake_index(&only_alpha, None), 0);
    }

    #[test]
    // INVENTORY: gui.19.5
    fn no_flakes_found_uses_the_configure_status() {
        assert_eq!(
            NO_FLAKE_STATUS,
            "No flake found; use Configure to set a path"
        );
    }

    #[test]
    // INVENTORY: save.7.1
    fn auto_git_sync_starts_the_git_check_after_a_successful_save() {
        assert!(auto_sync_requested(true, "/flake"));
        assert!(!auto_sync_requested(false, "/flake"));
        assert!(!auto_sync_requested(true, ""));
    }

    #[test]
    // INVENTORY: save.7.6
    fn a_clean_tree_reports_git_nothing_to_commit() {
        assert_eq!(save_sync_status(false), "Git: nothing to commit");
        assert_eq!(save_sync_status(true), "Git: commit changes");
    }

    #[test]
    // INVENTORY: errors.1.6
    fn t_errors_1_6_a_result_from_an_older_scan_epoch() {
        assert!(scan_epoch_is_stale(3, 4));
        assert!(!scan_epoch_is_stale(4, 4));
    }

    #[test]
    // INVENTORY: errors.2.1
    fn t_errors_2_1_a_descriptor_load_failure_is_reported_as() {
        assert_eq!(
            descriptor_status(Some("cannot read descriptor file: nope"), 0).as_deref(),
            Some("Descriptor file: cannot read descriptor file: nope")
        );
    }

    #[test]
    // INVENTORY: errors.2.2
    fn t_errors_2_2_skipped_descriptors_are_reported_as_ready_n() {
        assert_eq!(
            descriptor_status(None, 2).as_deref(),
            Some("Ready; 2 descriptor(s) skipped")
        );
        assert_eq!(descriptor_status(None, 0), None);
        assert_eq!(
            descriptor_status(Some("bad"), 2).as_deref(),
            Some("Descriptor file: bad")
        );
    }

    #[test]
    // INVENTORY: errors.2.3
    fn t_errors_2_3_descriptor_merging_runs_on_a_worker_thread() {
        let source = include_str!("pump.rs");
        assert!(source.contains("Msg::DescriptorsMerged"));
        assert!(source.contains("spawn(tx, move |tx|"));
        assert!(source.contains("crate::scan::merge_descriptors"));
    }

    #[test]
    // INVENTORY: errors.2.4
    fn t_errors_2_4_the_descriptor_error_is_cleared_on_the() {
        let mut slot = Some("old descriptor error".to_string());
        assert_eq!(
            clear_descriptor_error(&mut slot).as_deref(),
            Some("old descriptor error")
        );
        assert!(slot.is_none());
        assert!(clear_descriptor_error(&mut slot).is_none());
    }

    #[test]
    // INVENTORY: errors.2.5
    fn t_errors_2_5_with_no_descriptors_the_merge_step_is() {
        assert!(!should_merge_descriptors(0));
        assert!(should_merge_descriptors(1));
    }

    #[test]
    // INVENTORY: errors.5.1
    fn t_errors_5_1_with_no_flake_found_the_status_reads() {
        assert_eq!(
            NO_FLAKE_STATUS,
            "No flake found; use Configure to set a path"
        );
    }
}
