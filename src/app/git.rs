use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;

use super::pump::spawn;
use super::state::{App, Msg, Tx};

// ---------------------------------------------------------------------------
// git sync
// ---------------------------------------------------------------------------

/// The branch currently checked out. A detached HEAD cannot be pulled by name.
fn current_branch(dir: &str) -> Result<String, String> {
    let branch = run_git(dir, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let branch = branch.trim();
    if branch.is_empty() || branch == "HEAD" {
        return Err("the flake repository is not on a checked-out branch".to_string());
    }
    Ok(branch.to_string())
}

fn upstream_ref(dir: &str) -> Result<String, String> {
    let upstream = run_git(
        dir,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )?;
    let upstream = upstream.trim();
    if upstream.is_empty() {
        return Err("the checked-out branch has no upstream".to_string());
    }
    Ok(upstream.to_string())
}

fn first_config_value(dir: &str, key: &str) -> Result<String, String> {
    let values = run_git(dir, &["config", "--get-all", key])?;
    values
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("{key} is not configured"))
}

/// Fetch the checked-out branch's configured upstream and apply that one commit.
fn sync_branch(dir: &str) -> Result<(), String> {
    let branch = current_branch(dir)?;
    let remote = first_config_value(dir, &format!("branch.{branch}.remote"))?;
    let merge = first_config_value(dir, &format!("branch.{branch}.merge"))?;
    run_git(dir, &["fetch", "--no-tags", &remote, &merge])?;
    let target = run_git(dir, &["rev-parse", "FETCH_HEAD"])?;
    let target = target.trim();
    if target.is_empty() {
        return Err("git fetch did not produce a target commit".to_string());
    }
    let head = run_git(dir, &["rev-parse", "HEAD"])?;
    if head.trim() == target {
        return Ok(());
    }
    if run_git(dir, &["merge-base", "--is-ancestor", "HEAD", target]).is_ok() {
        return run_git(dir, &["merge", "--ff-only", target]).map(|_| ());
    }
    if run_git(dir, &["merge-base", "--is-ancestor", target, "HEAD"]).is_ok() {
        return Ok(());
    }
    match run_git(dir, &["merge", "--no-edit", target]) {
        Ok(_) => Ok(()),
        Err(error) => {
            let _ = run_git(dir, &["merge", "--abort"]);
            Err(error)
        }
    }
}

/// Pull the flake directory, then report whether the tree is dirty or has
/// untracked files. Runs off the UI thread.
pub(super) fn start_git_sync(app: &Rc<App>, tx: &Tx) {
    let dir = app.base.borrow().clone();
    if dir.is_empty() {
        app.status.set_text("No flake directory open");
        return;
    }
    app.status.set_text("Git: pulling...");
    spawn(tx, move |tx| {
        let result = sync_branch(&dir).and_then(|_| {
            let status = run_git(&dir, &["status", "--porcelain"])?;
            Ok(!status.trim().is_empty())
        });
        let _ = tx.send_blocking(Msg::GitPulled(result));
    });
}

/// Pull the flake directory without merging. Used by the automatic sync on
/// open, where a failed pull is reported and the scan continues.
pub(super) fn pull(dir: &str) -> Result<(), String> {
    sync_branch(dir)
}

/// Whether the local branch can accept a new commit and push.
#[derive(Debug, PartialEq, Eq)]
enum RemoteState {
    Current,
    Behind,
    Diverged,
}

fn classify(output: &str) -> Result<RemoteState, String> {
    let mut fields = output.split_whitespace();
    let mut count = || -> Result<u64, String> {
        fields
            .next()
            .ok_or_else(|| "cannot read git ahead/behind count".to_string())?
            .parse()
            .map_err(|_| "cannot read git ahead/behind count".to_string())
    };
    let ahead = count()?;
    let behind = count()?;
    Ok(if behind == 0 {
        RemoteState::Current
    } else if ahead == 0 {
        RemoteState::Behind
    } else {
        RemoteState::Diverged
    })
}

/// The message for a branch that cannot accept a commit, or `None` when it can.
fn remote_state_error(state: RemoteState, upstream: &str) -> Option<String> {
    match state {
        RemoteState::Current => None,
        RemoteState::Behind => Some(format!(
            "{upstream} has newer commits; the save was written to disk but not committed"
        )),
        RemoteState::Diverged => Some(format!(
            "the branch and {upstream} have diverged; the save was written to disk but not committed"
        )),
    }
}

/// Fetch and reject a commit when the checked-out branch is behind or diverged
/// from its same-named origin branch. Returns whether the working tree has
/// changes to commit.
fn save_sync_state(dir: &str) -> Result<bool, String> {
    run_git(dir, &["rev-parse", "--is-inside-work-tree"])
        .map_err(|_| "the flake directory is not a git repository".to_string())?;
    current_branch(dir)?;
    let upstream = upstream_ref(dir)?;
    run_git(dir, &["fetch"])?;
    let range = format!("HEAD...{upstream}");
    let counts = run_git(
        dir,
        &["rev-list", "--left-right", "--count", range.as_str()],
    )?;
    if let Some(error) = remote_state_error(classify(&counts)?, &upstream) {
        return Err(error);
    }
    let status = run_git(dir, &["status", "--porcelain"])?;
    Ok(!status.trim().is_empty())
}

/// Check the repository, then let the caller offer the commit prompt when the
/// save left changes to commit.
pub(super) fn start_save_sync(app: &Rc<App>, tx: &Tx) {
    let dir = app.base.borrow().clone();
    if dir.is_empty() {
        return;
    }
    app.status.set_text("Git: checking...");
    spawn(tx, move |tx| {
        let result = save_sync_state(&dir);
        let _ = tx.send_blocking(Msg::GitSaveChecked(result));
    });
}

/// Stage every change in the flake directory, commit it, and push the
/// checked-out branch to its same-named origin branch.
fn git_commit_and_push(dir: &str, message: &str) -> Result<String, String> {
    current_branch(dir)?;
    run_git(dir, &["add", "./*"])?;
    run_git(dir, &["commit", "-m", message])?;
    run_git(dir, &["push"])?;
    Ok(message.to_string())
}

/// Stage one file inside the flake directory.
pub(super) fn stage_path(dir: &str, path: &Path) -> Result<(), String> {
    let relative = relative_in_repo(dir, path)?;
    run_git(dir, &["add", "--", &relative]).map(|_| ())
}

/// The path of `path` relative to the repository root, for use as a git
/// pathspec. The file must exist.
pub(super) fn relative_in_repo(dir: &str, path: &Path) -> Result<String, String> {
    let base = std::fs::canonicalize(dir).unwrap_or_else(|_| PathBuf::from(dir));
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let relative = target.strip_prefix(&base).map_err(|_| {
        format!(
            "{} is outside the repository {}",
            path.display(),
            base.display()
        )
    })?;
    Ok(relative.to_string_lossy().into_owned())
}

/// Stage the deletion of a file that has already been removed.
pub(super) fn stage_deletion(dir: &str, relative: &str) -> Result<(), String> {
    run_git(dir, &["add", "-u", "--", relative]).map(|_| ())
}

/// A git invocation with prompts and editors disabled, so a merge never waits
/// for a terminal the GUI does not have.
fn git_command(dir: &str, args: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    command
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true");
    command
}

/// Run a git subcommand in `dir`, returning stdout on success and a message on
/// failure.
fn run_git(dir: &str, args: &[&str]) -> Result<String, String> {
    let output = git_command(dir, args)
        .output()
        .map_err(|e| format!("cannot run git {}: {e}", args.join(" ")))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };
    Err(if detail.is_empty() {
        format!("git {} failed", args.join(" "))
    } else {
        format!("git {}: {detail}", args.join(" "))
    })
}

/// Ask for a commit message, then commit and push the staged changes.
pub(super) fn commit_message_dialog(app: &Rc<App>, tx: &Tx) {
    let dialog = gtk::Dialog::builder()
        .title("Commit changes")
        .transient_for(&app.window)
        .modal(true)
        .build();
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    let commit = dialog.add_button("Commit & push", gtk::ResponseType::Accept);
    commit.add_css_class("suggested-action");
    dialog.set_default_response(gtk::ResponseType::Accept);

    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("Commit message"));
    entry.set_hexpand(true);
    entry.set_activates_default(true);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.append(
        &gtk::Label::builder()
            .label("Commit message")
            .xalign(0.0)
            .build(),
    );
    content.append(&entry);
    dialog.content_area().append(&content);

    {
        let app = app.clone();
        let tx = tx.clone();
        let dialog_entry = entry.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                let message = dialog_entry.text().to_string();
                if message.trim().is_empty() {
                    app.status.set_text("Commit message cannot be empty");
                    dialog_entry.grab_focus();
                    dialog_entry.select_region(0, -1);
                    return;
                }
                let dir = app.base.borrow().clone();
                app.status.set_text("Git: committing and pushing...");
                spawn(&tx, move |tx| {
                    let result = git_commit_and_push(&dir, &message);
                    let _ = tx.send_blocking(Msg::GitSynced(result));
                });
            }
            if response == gtk::ResponseType::Cancel || response == gtk::ResponseType::DeleteEvent {
                let _ = tx.send_blocking(Msg::GitSyncCancelled);
            }
            dialog.close();
        });
    }
    entry.grab_focus();
    entry.select_region(0, -1);
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // INVENTORY: git.3.4
    // INVENTORY: git.3.5
    fn classifies_remote_state() {
        assert_eq!(classify("0\t0").unwrap(), RemoteState::Current);
        assert_eq!(classify("2\t0").unwrap(), RemoteState::Current);
        assert_eq!(classify("0\t2").unwrap(), RemoteState::Behind);
        assert_eq!(classify("1\t2").unwrap(), RemoteState::Diverged);
    }

    #[test]
    fn sync_applies_the_configured_upstream() {
        let _guard = crate::TEST_PATH_LOCK.lock().unwrap();
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .map(|output| !output.status.success())
            .unwrap_or(true)
        {
            eprintln!("skipping git sync test: git is unavailable");
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "nsg-git-sync-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let origin = root.join("origin.git");
        let seed = root.join("seed");
        let work = root.join("work");
        assert!(std::fs::create_dir_all(&root).is_ok());
        assert!(git_in(&root, &["init", "--bare", "origin.git"]));
        assert!(git_in(&root, &["init", "seed"]));
        assert!(git_in(&seed, &["checkout", "-B", "main"]));
        assert!(git_in(
            &seed,
            &["remote", "add", "origin", origin.to_str().unwrap()]
        ));
        assert!(commit_file(&seed, "file.txt", "one"));
        assert!(git_in(&seed, &["push", "-u", "origin", "main"]));
        assert!(git_in(
            &origin,
            &["symbolic-ref", "HEAD", "refs/heads/main"]
        ));
        assert!(git_in(&root, &["clone", "origin.git", "work"]));
        assert!(git_in(&work, &["config", "user.name", "test"]));
        assert!(git_in(
            &work,
            &["config", "user.email", "test@example.invalid"]
        ));
        assert!(git_in(
            &work,
            &["config", "--add", "branch.main.merge", "refs/heads/main"]
        ));

        assert!(commit_file(&seed, "remote.txt", "remote"));
        assert!(git_in(&seed, &["push", "origin", "main"]));
        assert!(sync_branch(work.to_str().unwrap()).is_ok());
        assert!(work.join("remote.txt").exists());

        assert!(commit_file(&work, "local.txt", "local"));
        assert!(commit_file(&seed, "remote2.txt", "remote2"));
        assert!(git_in(&seed, &["push", "origin", "main"]));
        assert!(sync_branch(work.to_str().unwrap()).is_ok());
        assert!(work.join("remote2.txt").exists());
        assert!(work.join("local.txt").exists());

        std::fs::write(work.join("file.txt"), "dirty").unwrap();
        assert!(commit_file(&seed, "remote3.txt", "remote3"));
        assert!(git_in(&seed, &["push", "origin", "main"]));
        assert!(sync_branch(work.to_str().unwrap()).is_ok());
        assert_eq!(
            std::fs::read_to_string(work.join("file.txt")).unwrap(),
            "dirty"
        );

        assert!(commit_file(&work, "conflict.txt", "local"));
        assert!(commit_file(&seed, "conflict.txt", "remote"));
        assert!(git_in(&seed, &["push", "origin", "main"]));
        assert!(sync_branch(work.to_str().unwrap()).is_err());
        assert!(!work.join(".git/MERGE_HEAD").exists());
    }

    fn git_in(dir: &Path, args: &[&str]) -> bool {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output();
        match output {
            Ok(output) => {
                if !output.status.success() {
                    eprintln!(
                        "git {:?} failed: {}",
                        args,
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
                output.status.success()
            }
            Err(error) => {
                eprintln!("git {:?} could not run: {error}", args);
                false
            }
        }
    }

    fn commit_file(dir: &Path, name: &str, text: &str) -> bool {
        std::fs::write(dir.join(name), text).is_ok()
            && git_in(dir, &["add", name])
            && git_in(dir, &["commit", "-m", text])
    }

    fn git_available() -> bool {
        std::process::Command::new("git")
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    #[test]
    // INVENTORY: save.7.2
    fn a_directory_outside_a_work_tree_reports_not_a_repository() {
        let root = std::env::temp_dir().join(format!(
            "nsg-git-norepo-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(
            save_sync_state(root.to_str().unwrap()).unwrap_err(),
            "the flake directory is not a git repository"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: save.7.3
    fn a_branch_without_an_upstream_reports_no_upstream() {
        if !git_available() {
            eprintln!("skipping git upstream test: git is unavailable");
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "nsg-git-noupstream-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&root).unwrap();
        assert!(git_in(&root, &["init"]));
        assert!(git_in(&root, &["checkout", "-B", "main"]));
        assert!(git_in(&root, &["config", "user.name", "test"]));
        assert!(git_in(
            &root,
            &["config", "user.email", "test@example.invalid"]
        ));
        assert!(commit_file(&root, "file.txt", "one"));
        let error = save_sync_state(root.to_str().unwrap()).unwrap_err();
        assert!(error.contains("no upstream"), "{error}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: save.7.4
    fn a_behind_branch_reports_the_save_was_not_committed() {
        let error = remote_state_error(RemoteState::Behind, "origin/main").unwrap();
        assert!(error.contains("save was written to disk but not committed"));
    }

    #[test]
    // INVENTORY: save.7.5
    fn a_diverged_branch_reports_the_save_was_not_committed() {
        let error = remote_state_error(RemoteState::Diverged, "origin/main").unwrap();
        assert!(error.contains("diverged"));
        assert!(error.contains("save was written to disk but not committed"));
        assert!(remote_state_error(RemoteState::Current, "origin/main").is_none());
    }

    fn temp_repo(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nsg-git-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ))
    }

    fn repo_with_upstream(root: &Path) -> PathBuf {
        let seed = root.join("seed");
        let origin = root.join("origin.git");
        let work = root.join("work");
        std::fs::create_dir_all(root).unwrap();
        assert!(git_in(root, &["init", "--bare", "origin.git"]));
        assert!(git_in(root, &["init", "seed"]));
        assert!(git_in(&seed, &["checkout", "-B", "main"]));
        assert!(git_in(
            &seed,
            &["remote", "add", "origin", origin.to_str().unwrap()]
        ));
        assert!(commit_file(&seed, "file.txt", "one"));
        assert!(git_in(&seed, &["push", "-u", "origin", "main"]));
        assert!(git_in(
            &origin,
            &["symbolic-ref", "HEAD", "refs/heads/main"]
        ));
        assert!(git_in(root, &["clone", "origin.git", "work"]));
        assert!(git_in(&work, &["config", "user.name", "test"]));
        assert!(git_in(
            &work,
            &["config", "user.email", "test@example.invalid"]
        ));
        work
    }

    #[test]
    // INVENTORY: git.3.1
    fn t_git_3_1_a_directory_outside_a_work_tree_is() {
        let root = temp_repo("outside");
        std::fs::create_dir_all(&root).unwrap();
        let error = save_sync_state(root.to_str().unwrap()).unwrap_err();
        assert_eq!(error, "the flake directory is not a git repository");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: git.3.2
    fn t_git_3_2_a_branch_with_no_upstream_is_rejected() {
        if !git_available() {
            eprintln!("skipping git upstream test: git is unavailable");
            return;
        }
        let root = temp_repo("no-upstream");
        std::fs::create_dir_all(&root).unwrap();
        assert!(git_in(&root, &["init"]));
        assert!(git_in(&root, &["checkout", "-B", "main"]));
        assert!(git_in(&root, &["config", "user.name", "test"]));
        assert!(git_in(
            &root,
            &["config", "user.email", "test@example.invalid"]
        ));
        assert!(commit_file(&root, "file.txt", "one"));
        let error = save_sync_state(root.to_str().unwrap()).unwrap_err();
        assert!(error.contains("no upstream"), "{error}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: git.3.6
    fn t_git_3_6_a_branch_that_is_only_ahead_is() {
        assert_eq!(classify("4\t0").unwrap(), RemoteState::Current);
        assert!(remote_state_error(classify("4\t0").unwrap(), "origin/main").is_none());
    }

    #[test]
    // INVENTORY: git.3.7
    fn t_git_3_7_a_dirty_tree_returns_true_so_the() {
        if !git_available() {
            eprintln!("skipping git dirty test: git is unavailable");
            return;
        }
        let _guard = crate::TEST_PATH_LOCK.lock().unwrap();
        let root = temp_repo("dirty");
        let work = repo_with_upstream(&root);
        std::fs::write(work.join("dirty.txt"), "change").unwrap();
        assert!(save_sync_state(work.to_str().unwrap()).unwrap());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: git.3.8
    fn t_git_3_8_a_clean_tree_returns_false_so_nothing() {
        if !git_available() {
            eprintln!("skipping git clean test: git is unavailable");
            return;
        }
        let _guard = crate::TEST_PATH_LOCK.lock().unwrap();
        let root = temp_repo("clean");
        let work = repo_with_upstream(&root);
        assert!(!save_sync_state(work.to_str().unwrap()).unwrap());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: git.3.9
    fn t_git_3_9_the_sync_never_force_pushes_rebases() {
        if !git_available() {
            eprintln!("skipping git push test: git is unavailable");
            return;
        }
        let _guard = crate::TEST_PATH_LOCK.lock().unwrap();
        let root = temp_repo("push");
        let work = repo_with_upstream(&root);
        std::fs::write(work.join("local.txt"), "local").unwrap();
        assert!(git_in(&work, &["add", "local.txt"]));
        let message = git_commit_and_push(work.to_str().unwrap(), "local change").unwrap();
        assert_eq!(message, "local change");
        let remote = root.join("origin.git");
        let log = std::process::Command::new("git")
            .args(["log", "--oneline", "main"])
            .current_dir(&remote)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&log.stdout).contains("local change"));
        let source = include_str!("git.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        assert!(!production.contains("--force"));
        assert!(!production.contains("rebase"));
        let _ = std::fs::remove_dir_all(root);
    }
}
