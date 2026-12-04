use std::io::Write;
use std::process::{Command, Stdio};

/// Hash a plaintext password for `users.users.<name>.hashedPassword`.
///
/// Prefer `mkpasswd` with yescrypt, which matches the default NixOS hash
/// format. Fall back to `openssl passwd -6` when mkpasswd is unavailable. The
/// password always travels over stdin so it never appears in the process list.
pub fn hash_password(password: &str) -> Result<String, String> {
    let mut errors = Vec::new();
    match run_hasher("mkpasswd", &["-m", "yescrypt", "-s"], password) {
        Ok(hash) => return Ok(hash),
        Err(error) => errors.push(error),
    }
    match run_hasher("openssl", &["passwd", "-6", "-stdin"], password) {
        Ok(hash) => Ok(hash),
        Err(error) => {
            errors.push(error);
            Err(errors.join("; "))
        }
    }
}

fn run_hasher(program: &str, args: &[&str], password: &str) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run {program}: {error}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(password.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .map_err(|error| format!("cannot write to {program}: {error}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|error| format!("cannot wait for {program}: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("{program} exited unsuccessfully")
        } else {
            format!("{program}: {stderr}")
        });
    }
    let hash = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !looks_like_hash(&hash) {
        return Err(format!("{program} did not return a password hash"));
    }
    Ok(hash)
}

fn looks_like_hash(text: &str) -> bool {
    text.starts_with('$') && text.len() > 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_a_missing_hasher() {
        assert!(run_hasher("nix-settings-gui-no-such-hasher", &[], "x").is_err());
    }

    #[test]
    // INVENTORY: users.3.6
    fn recognises_hash_shaped_output() {
        assert!(looks_like_hash("$6$salt$hash"));
        assert!(looks_like_hash("$y$j9T$salt$hash"));
        assert!(!looks_like_hash("plain"));
        assert!(!looks_like_hash("$"));
    }

    fn shell_path() -> Option<std::path::PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join("sh"))
            .find(|candidate| candidate.is_file())
            .and_then(|candidate| std::fs::canonicalize(candidate).ok())
    }

    fn cat_path() -> String {
        std::env::var_os("PATH")
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join("cat"))
                    .find(|candidate| candidate.is_file())
            })
            .map(|candidate| candidate.display().to_string())
            .unwrap_or_else(|| "cat".to_string())
    }

    fn with_path<R>(dir: &std::path::Path, run: impl FnOnce() -> R) -> R {
        let old = std::env::var_os("PATH");
        std::env::set_var("PATH", dir);
        let result = run();
        match old {
            Some(old) => std::env::set_var("PATH", old),
            None => std::env::remove_var("PATH"),
        }
        result
    }

    fn stub(dir: &std::path::Path, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn temp_bin(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "nsg-hash-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    // INVENTORY: users.3.3
    fn mkpasswd_with_yescrypt_is_tried_first() {
        let _guard = crate::TEST_PATH_LOCK.lock().unwrap();
        let Some(shell) = shell_path() else {
            return;
        };
        let cat = cat_path();
        let dir = temp_bin("order");
        let args_log = dir.join("args.log");
        let openssl_log = dir.join("openssl.log");
        stub(
            &dir,
            "mkpasswd",
            &format!(
                "#!{}\nprintf '%s\\n' \"$*\" > '{}'\n{cat} > /dev/null\nprintf '$y$j9T$salt$hash\\n'\n",
                shell.display(),
                args_log.display()
            ),
        );
        stub(
            &dir,
            "openssl",
            &format!(
                "#!{}\nprintf '%s\\n' \"$*\" > '{}'\n{cat} > /dev/null\nprintf '$6$salt$hash\\n'\n",
                shell.display(),
                openssl_log.display()
            ),
        );
        let hash = with_path(&dir, || hash_password("hunter2")).expect("hash");
        assert!(hash.starts_with("$y$j9T$"), "{hash}");
        let args = std::fs::read_to_string(&args_log).unwrap();
        assert_eq!(args.trim(), "-m yescrypt -s");
        assert!(!openssl_log.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    // INVENTORY: users.3.4
    fn openssl_passwd_6_stdin_is_the_fallback_hasher() {
        let _guard = crate::TEST_PATH_LOCK.lock().unwrap();
        let Some(shell) = shell_path() else {
            return;
        };
        let cat = cat_path();
        let dir = temp_bin("fallback");
        let args_log = dir.join("args.log");
        stub(
            &dir,
            "openssl",
            &format!(
                "#!{}\nprintf '%s\\n' \"$*\" > '{}'\n{cat} > /dev/null\nprintf '$6$salt$hash\\n'\n",
                shell.display(),
                args_log.display()
            ),
        );
        let hash = with_path(&dir, || hash_password("hunter2")).expect("hash");
        assert_eq!(hash, "$6$salt$hash");
        let args = std::fs::read_to_string(&args_log).unwrap();
        assert_eq!(args.trim(), "passwd -6 -stdin");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    // INVENTORY: users.3.5
    fn the_plaintext_travels_over_stdin_and_never_through_argv() {
        let _guard = crate::TEST_PATH_LOCK.lock().unwrap();
        let Some(shell) = shell_path() else {
            return;
        };
        let cat = cat_path();
        let dir = temp_bin("stdin");
        let args_log = dir.join("args.log");
        let stdin_log = dir.join("stdin.log");
        stub(
            &dir,
            "mkpasswd",
            &format!(
                "#!{}\nprintf '%s\\n' \"$*\" > '{}'\n{cat} > '{}'\nprintf '$y$j9T$salt$hash\\n'\n",
                shell.display(),
                args_log.display(),
                stdin_log.display()
            ),
        );
        let hash = with_path(&dir, || hash_password("hunter2")).expect("hash");
        assert!(hash.starts_with("$y$"));
        let args = std::fs::read_to_string(&args_log).unwrap();
        assert!(!args.contains("hunter2"), "{args}");
        let stdin = std::fs::read_to_string(&stdin_log).unwrap();
        assert_eq!(stdin, "hunter2\n");
        let _ = std::fs::remove_dir_all(dir);
    }
}
