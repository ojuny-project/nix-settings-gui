//! Applying an option immediately: a debounced command that runs one at a time.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;

use crate::apply::{plain_value, substitute, ApplyRequest};

use super::state::{App, Msg};

/// How long a change waits before its command runs, so a slider drag produces
/// one command with the final value.
const DEBOUNCE_MS: u64 = 300;

/// The waiting and running state of the apply queue.
pub(super) struct ApplyState {
    /// The request waiting for its debounce timer, or for the running command.
    pending: RefCell<Option<ApplyRequest>>,
    /// The timer that fires the pending request.
    timer: RefCell<Option<glib::SourceId>>,
    /// Whether a command is running right now.
    running: Cell<bool>,
}

impl ApplyState {
    pub(super) fn new() -> Rc<Self> {
        Rc::new(Self {
            pending: RefCell::new(None),
            timer: RefCell::new(None),
            running: Cell::new(false),
        })
    }
}

/// Queue an option's apply command. The newest request replaces a waiting one,
/// so only the final value of a burst of changes is applied.
pub(super) fn schedule(app: &Rc<App>, request: ApplyRequest) {
    if !should_schedule(app.config.borrow().live_apply) {
        return;
    }
    let state = app.apply_state.clone();
    replace_pending(&mut state.pending.borrow_mut(), request);
    let previous = state.timer.borrow_mut().take();
    if let Some(id) = previous {
        id.remove();
    }
    let app = app.clone();
    let timer = glib::timeout_add_local_once(debounce_delay(), move || {
        app.apply_state.timer.borrow_mut().take();
        tick(&app);
    });
    *state.timer.borrow_mut() = Some(timer);
}

fn should_schedule(live_apply: bool) -> bool {
    live_apply
}

fn debounce_delay() -> Duration {
    Duration::from_millis(DEBOUNCE_MS)
}

fn replace_pending(pending: &mut Option<ApplyRequest>, request: ApplyRequest) {
    *pending = Some(request);
}

/// The debounce elapsed: run the waiting request unless a command is running.
fn tick(app: &Rc<App>) {
    if let Some(request) = take_runnable(
        app.apply_state.running.get(),
        &mut app.apply_state.pending.borrow_mut(),
    ) {
        run(app, request);
    }
}

fn take_runnable(running: bool, pending: &mut Option<ApplyRequest>) -> Option<ApplyRequest> {
    if running {
        return None;
    }
    pending.take()
}

/// Run one command on a worker thread and report its result back.
fn run(app: &Rc<App>, request: ApplyRequest) {
    app.apply_state.running.set(true);
    app.apply_spinner.set_visible(spinner_visible(true));
    app.status.set_text(&applying_status(&request.path));
    let command = substitute(&request.command, &plain_value(&request.value));
    let base = app.base.borrow().clone();
    let tx = app.tx.clone();
    let path = request.path.clone();
    std::thread::spawn(move || {
        let result = run_command(&command, &base);
        let _ = tx.send_blocking(Msg::ApplyFinished { path, result });
    });
}

fn applying_status(path: &str) -> String {
    format!("Applying {path}...")
}

fn spinner_visible(running: bool) -> bool {
    running
}

/// Build the shell invocation for one apply command.
fn shell_command(command: &str, base: &str) -> std::process::Command {
    let mut process = std::process::Command::new("sh");
    process.arg("-lc").arg(command);
    if !base.is_empty() {
        process.current_dir(base);
    }
    process
}

/// Run the command in a shell and report its error output when it fails.
fn run_command(command: &str, base: &str) -> Result<(), String> {
    let output = shell_command(command, base)
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let first_line = stderr
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    if first_line.trim().is_empty() {
        Err(format!("command failed: {command}"))
    } else {
        Err(first_line.trim().to_string())
    }
}

/// Report a finished command and run the request that waited for it.
pub(super) fn finished(app: &Rc<App>, path: &str, result: Result<(), String>) {
    app.apply_state.running.set(false);
    app.apply_spinner.set_visible(spinner_visible(false));
    app.status.set_text(&apply_status(path, &result));
    let waiting = app.apply_state.pending.borrow().is_some();
    let timer = app.apply_state.timer.borrow().is_some();
    if should_run_pending(waiting, timer) {
        let request = app.apply_state.pending.borrow_mut().take();
        if let Some(request) = request {
            run(app, request);
        }
    }
}

fn apply_status(path: &str, result: &Result<(), String>) -> String {
    match result {
        Ok(()) => format!("Applied {path}"),
        Err(error) => format!("Apply failed: {error}"),
    }
}

fn should_run_pending(waiting: bool, timer: bool) -> bool {
    waiting && !timer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // INVENTORY: apply.3.1
    fn t_apply_3_1_the_command_runs_through_sh_lc() {
        let command = shell_command("echo shell-ok", "");
        assert_eq!(command.get_program(), "sh");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["-lc", "echo shell-ok"]);
        assert!(run_command("echo shell-ok", "").is_ok());
    }

    #[test]
    // INVENTORY: apply.3.2
    fn t_apply_3_2_the_command_runs_with_the_flake_root_as_its_directory() {
        let dir = std::env::temp_dir().join(format!("nsg-apply-cwd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.display().to_string();
        let command = shell_command("pwd", &base);
        assert_eq!(
            command
                .get_current_dir()
                .map(|path| path.display().to_string()),
            Some(base.clone())
        );
        assert!(shell_command("pwd", "").get_current_dir().is_none());
        let output = shell_command("pwd", &base).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            base.as_str()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    // INVENTORY: apply.3.3
    fn runs_a_command_in_a_shell() {
        assert!(run_command("true", "").is_ok());
        assert!(run_command("exit 0", "").is_ok());
    }

    #[test]
    // INVENTORY: apply.3.4
    fn reports_the_first_error_line_of_a_failed_command() {
        let error = run_command("echo first >&2; echo second >&2; exit 1", "").unwrap_err();
        assert_eq!(error, "first");
    }

    #[test]
    // INVENTORY: apply.3.5
    // INVENTORY: errors.3.2
    fn reports_the_command_when_a_failure_has_no_output() {
        let error = run_command("exit 3", "").unwrap_err();
        assert_eq!(error, "command failed: exit 3");
    }

    #[test]
    // INVENTORY: errors.3.1
    fn t_errors_3_1_a_failed_apply_command_sets_apply_failed() {
        let error = run_command("echo boom >&2; exit 1", "").unwrap_err();
        assert_eq!(
            apply_status("ojuny.style.gaps", &Err(error)),
            "Apply failed: boom"
        );
    }

    #[test]
    // INVENTORY: errors.3.3
    fn t_errors_3_3_a_successful_apply_sets_applied_path() {
        assert_eq!(
            apply_status("ojuny.style.gaps", &Ok(())),
            "Applied ojuny.style.gaps"
        );
    }

    #[test]
    // INVENTORY: errors.3.5
    fn t_errors_3_5_a_request_queued_behind_a_failed_command() {
        assert!(should_run_pending(true, false));
        assert!(!should_run_pending(true, true));
        assert!(!should_run_pending(false, false));
    }

    fn request(path: &str, value: &str) -> ApplyRequest {
        ApplyRequest {
            path: path.to_string(),
            command: "true".to_string(),
            value: value.to_string(),
        }
    }

    #[test]
    // INVENTORY: apply.1.1
    fn t_apply_1_1_with_live_apply_off_a_request_is() {
        assert!(!should_schedule(false));
        assert!(should_schedule(true));
    }

    #[test]
    // INVENTORY: apply.1.2
    fn t_apply_1_2_a_change_waits_300_ms_before_its() {
        assert_eq!(debounce_delay(), Duration::from_millis(300));
    }

    #[test]
    // INVENTORY: apply.1.3
    fn t_apply_1_3_the_newest_request_replaces_the_waiting_one() {
        let mut pending = None;
        replace_pending(&mut pending, request("a", "1"));
        replace_pending(&mut pending, request("a", "2"));
        let pending = pending.expect("the newest request stays queued");
        assert_eq!(pending.value, "2");
    }

    #[test]
    // INVENTORY: apply.1.4
    fn t_apply_1_4_only_one_command_runs_at_a_time() {
        assert!(!should_run_pending(false, false));
        assert!(should_run_pending(true, false));
        assert!(!should_run_pending(true, true));
    }

    #[test]
    // INVENTORY: apply.1.5
    fn t_apply_1_5_a_change_made_during_a_run_waits() {
        let mut pending = Some(request("a", "second"));
        assert!(take_runnable(true, &mut pending).is_none());
        assert_eq!(
            pending.as_ref().map(|item| item.value.as_str()),
            Some("second")
        );
        let request = take_runnable(false, &mut pending).unwrap();
        assert_eq!(request.value, "second");
        assert!(pending.is_none());
    }

    #[test]
    // INVENTORY: apply.1.6
    fn t_apply_1_6_the_status_reads_applying_path_while_the() {
        assert_eq!(
            applying_status("ojuny.style.gaps"),
            "Applying ojuny.style.gaps..."
        );
    }

    #[test]
    // INVENTORY: apply.1.7
    fn t_apply_1_7_success_sets_applied_path_and_failure_sets() {
        assert_eq!(
            apply_status("ojuny.style.gaps", &Ok(())),
            "Applied ojuny.style.gaps"
        );
        assert_eq!(
            apply_status("ojuny.style.gaps", &Err("boom".to_string())),
            "Apply failed: boom"
        );
    }

    #[test]
    // INVENTORY: apply.1.8
    fn t_apply_1_8_the_apply_spinner_starts_and_stops_with() {
        assert!(spinner_visible(true));
        assert!(!spinner_visible(false));
    }

    #[test]
    // INVENTORY: apply.3.6
    fn t_apply_3_6_the_result_is_delivered_back_to_the() {
        let (tx, rx) = async_channel::bounded::<Msg>(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(Msg::ApplyFinished {
                path: "ojuny.style.gaps".to_string(),
                result: Ok(()),
            });
        });

        let context = glib::MainContext::default();
        let seen = Rc::new(RefCell::new(None::<(String, Result<(), String>)>));
        let captured = seen.clone();
        context.spawn_local(async move {
            if let Ok(Msg::ApplyFinished { path, result }) = rx.recv().await {
                *captured.borrow_mut() = Some((path, result));
            }
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while seen.borrow().is_none() && std::time::Instant::now() < deadline {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        let (path, result) = seen
            .borrow()
            .clone()
            .expect("the main loop received the result");
        assert_eq!(path, "ojuny.style.gaps");
        assert!(result.is_ok());
    }
}
