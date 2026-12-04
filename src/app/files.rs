use std::path::{Path, PathBuf};

use super::git;

/// Copy `source` into `dir` under a sanitized name and stage it with git.
pub(super) fn add_file(
    base: &str,
    source: &Path,
    dir: &Path,
    noun: &str,
) -> Result<PathBuf, String> {
    let name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| format!("{} has no file name", source.display()))?;
    let name = safe_name(&name, noun);
    let destination = dir.join(&name);
    if destination.exists() {
        return Err(format!("a {noun} named {name} already exists"));
    }
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    std::fs::copy(source, &destination).map_err(|error| {
        format!(
            "cannot copy {} to {}: {error}",
            source.display(),
            destination.display()
        )
    })?;
    if let Err(error) = git::stage_path(base, &destination) {
        let _ = std::fs::remove_file(&destination);
        return Err(error);
    }
    Ok(destination)
}

/// Remove a file from the repository and stage the deletion.
pub(super) fn remove_file(base: &str, path: &Path) -> Result<(), String> {
    let relative = git::relative_in_repo(base, path)?;
    std::fs::remove_file(path)
        .map_err(|error| format!("cannot remove {}: {error}", path.display()))?;
    git::stage_deletion(base, &relative)
}

/// Keep only characters that are safe in a Nix path literal.
pub(super) fn safe_name(name: &str, fallback: &str) -> String {
    let mut out = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            out.push(character);
        } else {
            out.push('-');
        }
    }
    if out.is_empty() {
        fallback.to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // INVENTORY: files.2.6
    // INVENTORY: files.2.7
    fn sanitizes_names_for_nix_path_literals() {
        assert_eq!(
            safe_name("ever forest (dark).png", "wallpaper"),
            "ever-forest--dark-.png"
        );
        assert_eq!(safe_name("paper.png", "wallpaper"), "paper.png");
        assert_eq!(safe_name("", "wallpaper"), "wallpaper");
        assert_eq!(safe_name("", "icon"), "icon");
    }

    #[test]
    // INVENTORY: files.2.2
    fn refuses_to_overwrite_an_existing_file() {
        let root =
            std::env::temp_dir().join(format!("nix-settings-gui-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("source.png");
        std::fs::write(&source, b"one").unwrap();
        let dir = root.join("icons");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("source.png"), b"two").unwrap();
        let error = add_file(root.to_str().unwrap(), &source, &dir, "icon").unwrap_err();
        assert!(error.contains("already exists"));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nsg-files-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run_git(dir: &Path, args: &[&str]) -> std::process::Output {
        std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .expect("run git")
    }

    fn git_repo() -> PathBuf {
        let root = temp_dir("repo");
        assert!(run_git(&root, &["init"]).status.success());
        assert!(run_git(&root, &["checkout", "-B", "main"]).status.success());
        assert!(run_git(&root, &["config", "user.name", "test"])
            .status
            .success());
        std::fs::write(root.join("tracked.txt"), b"tracked").unwrap();
        assert!(run_git(&root, &["add", "tracked.txt"]).status.success());
        assert!(run_git(&root, &["commit", "-m", "seed"]).status.success());
        root
    }

    #[test]
    // INVENTORY: files.2.1
    fn add_copies_the_source_into_the_target_under_a_sanitized_name() {
        let root = git_repo();
        let source = root.join("source file.png");
        std::fs::write(&source, b"image").unwrap();
        let dir = root.join("files");
        let destination = add_file(root.to_str().unwrap(), &source, &dir, "file").expect("copy");
        assert_eq!(destination, dir.join("source-file.png"));
        assert_eq!(std::fs::read(&destination).unwrap(), b"image");
        let status = run_git(&root, &["status", "--porcelain"]);
        let status = String::from_utf8_lossy(&status.stdout);
        assert!(status.contains("files/source-file.png"), "{status}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: files.2.3
    fn a_missing_source_name_is_refused() {
        let root = temp_dir("noname");
        let dir = root.join("files");
        let error = add_file(root.to_str().unwrap(), Path::new("/"), &dir, "file").unwrap_err();
        assert!(error.contains("has no file name"), "{error}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: files.2.4
    fn a_copy_failure_is_reported_and_leaves_no_partial_file() {
        let root = git_repo();
        let source = root.join("folder");
        std::fs::create_dir_all(&source).unwrap();
        let dir = root.join("files");
        let error = add_file(root.to_str().unwrap(), &source, &dir, "file").unwrap_err();
        assert!(error.contains("cannot copy"), "{error}");
        assert!(!dir.join("folder").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: files.2.5
    fn a_git_stage_failure_removes_the_copied_file() {
        let root = temp_dir("norepo");
        let source = root.join("source.txt");
        std::fs::write(&source, b"data").unwrap();
        let dir = root.join("files");
        let error = add_file(root.to_str().unwrap(), &source, &dir, "file").unwrap_err();
        assert!(error.contains("git"), "{error}");
        assert!(!dir.join("source.txt").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: files.2.8
    fn remove_deletes_the_file_and_then_stages_the_deletion() {
        let root = git_repo();
        let path = root.join("tracked.txt");
        remove_file(root.to_str().unwrap(), &path).expect("remove");
        assert!(!path.exists());
        let status = run_git(&root, &["diff", "--cached", "--name-status"]);
        let status = String::from_utf8_lossy(&status.stdout);
        assert!(status.contains("D\ttracked.txt"), "{status}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: files.2.9
    fn a_file_outside_the_repository_is_refused() {
        let root = temp_dir("inside");
        let outside = temp_dir("outside");
        let path = outside.join("file.txt");
        std::fs::write(&path, b"data").unwrap();
        let error = remove_file(root.to_str().unwrap(), &path).unwrap_err();
        assert!(error.contains("outside the repository"), "{error}");
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(outside);
    }
}
