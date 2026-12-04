use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const INPUT_NAME: &str = "nixpkgs";
pub const NIXPKGS_GIT_URL: &str = "https://github.com/NixOS/nixpkgs";

pub fn is_nixpkgs(name: &str) -> bool {
    name == INPUT_NAME
}

pub fn default_channels() -> Vec<String> {
    let mut channels = vec![
        "nixos-unstable".to_string(),
        "nixos-unstable-small".to_string(),
    ];
    for release in ["26.05", "25.11", "25.05", "24.11"] {
        channels.push(format!("nixos-{release}"));
        channels.push(format!("nixos-{release}-small"));
    }
    sort_channels(&mut channels);
    channels
}

/// Channels that are already cached, falling back to the built-in list.
pub fn channels() -> Vec<String> {
    cached_channels().unwrap_or_else(default_channels)
}

pub fn cached_channels() -> Option<Vec<String>> {
    let path = cache_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let fetched = value.get("fetched")?.as_u64()?;
    let age = now_seconds().checked_sub(fetched)?;
    if age > 24 * 60 * 60 {
        return None;
    }
    let channels: Vec<String> = value
        .get("channels")?
        .as_array()?
        .iter()
        .filter_map(|channel| channel.as_str().map(str::to_string))
        .collect();
    if channels.is_empty() {
        None
    } else {
        Some(channels)
    }
}

pub fn scan_channels() -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .args([
            "ls-remote",
            "--heads",
            NIXPKGS_GIT_URL,
            "refs/heads/nixos-*",
        ])
        .output()
        .map_err(|e| format!("cannot run git ls-remote: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("git ls-remote failed");
        return Err(detail.trim().to_string());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut channels: Vec<String> = stdout
        .lines()
        .filter_map(|line| line.split('\t').nth(1))
        .filter_map(|reference| reference.strip_prefix("refs/heads/"))
        .filter(|name| name.starts_with("nixos-"))
        .map(str::to_string)
        .collect();
    sort_channels(&mut channels);
    if channels.is_empty() {
        return Err("no NixOS channels were found".to_string());
    }
    save_cache(&channels);
    Ok(channels)
}

pub fn sort_channels(channels: &mut Vec<String>) {
    channels.sort();
    channels.dedup();
    channels.sort_by(|left, right| {
        let left = channel_parts(left);
        let right = channel_parts(right);
        right
            .0
            .cmp(&left.0)
            .then(right.1.cmp(&left.1))
            .then(left.2.cmp(&right.2))
    });
}

fn channel_parts(name: &str) -> (u32, u32, u8) {
    let Some(rest) = name.strip_prefix("nixos-") else {
        return (0, 0, 0);
    };
    let (version, small) = match rest.strip_suffix("-small") {
        Some(version) => (version, 1),
        None => (rest, 0),
    };
    if version == "unstable" {
        return (9999, 0, small);
    }
    let mut parts = version.split('.');
    let major = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    (major, minor, small)
}

fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("nix-settings-gui").join("nixpkgs-channels.json"))
}

fn save_cache(channels: &[String]) {
    let Some(path) = cache_path() else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let value = serde_json::json!({
        "fetched": now_seconds(),
        "channels": channels,
    });
    let _ = std::fs::write(path, value.to_string());
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // INVENTORY: refs.3.2
    fn sorts_unstable_first_then_release_descending() {
        let mut channels = vec![
            "nixos-25.05".to_string(),
            "nixos-unstable-small".to_string(),
            "nixos-26.05-small".to_string(),
            "nixos-26.05".to_string(),
            "nixos-unstable".to_string(),
            "master".to_string(),
        ];
        sort_channels(&mut channels);
        assert_eq!(
            channels,
            vec![
                "nixos-unstable",
                "nixos-unstable-small",
                "nixos-26.05",
                "nixos-26.05-small",
                "nixos-25.05",
                "master",
            ]
        );
    }

    #[test]
    fn only_nixpkgs_is_special() {
        assert!(is_nixpkgs("nixpkgs"));
        assert!(!is_nixpkgs("nixpkgs-unstable"));
    }

    fn temp_dir(name: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nsg-nixpkgs-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_cache(dir: &std::path::Path, value: &str) {
        let path = dir.join("nix-settings-gui").join("nixpkgs-channels.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value).unwrap();
    }

    fn with_stub_git(
        script: &str,
        action: impl FnOnce(&std::path::Path) -> Vec<String>,
    ) -> (Vec<String>, String) {
        use std::os::unix::fs::PermissionsExt;
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let dir = temp_dir("stub");
        let log = dir.join("args.log");
        let git = dir.join("git");
        let body = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\n{}",
            log.display(),
            script
        );
        std::fs::write(&git, body).unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        let previous = std::env::var_os("PATH");
        let path = format!(
            "{}:{}",
            dir.display(),
            previous.as_deref().unwrap_or_default().to_string_lossy()
        );
        std::env::set_var("PATH", path);
        let result = action(&dir);
        match previous {
            Some(previous) => std::env::set_var("PATH", previous),
            None => std::env::remove_var("PATH"),
        }
        let args = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        (result, args)
    }

    // INVENTORY: refs.3.1
    #[test]
    fn t_refs_3_1_the_built_in_channel_list_has_unstable() {
        let channels = default_channels();
        assert!(channels.contains(&"nixos-unstable".to_string()));
        assert!(channels.contains(&"nixos-unstable-small".to_string()));
        for release in ["26.05", "25.11", "25.05", "24.11"] {
            assert!(channels.contains(&format!("nixos-{release}")));
            assert!(channels.contains(&format!("nixos-{release}-small")));
        }
        assert_eq!(channels.len(), 10);
    }

    // INVENTORY: refs.3.3
    #[test]
    fn t_refs_3_3_a_cache_younger_than_24_hours_is() {
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let dir = temp_dir("young");
        write_cache(
            &dir,
            &format!(
                r#"{{"fetched":{},"channels":["nixos-25.05"]}}"#,
                now_seconds()
            ),
        );
        let previous = std::env::var_os("XDG_CACHE_HOME");
        std::env::set_var("XDG_CACHE_HOME", &dir);
        let cached = cached_channels();
        match previous {
            Some(previous) => std::env::set_var("XDG_CACHE_HOME", previous),
            None => std::env::remove_var("XDG_CACHE_HOME"),
        }
        assert_eq!(cached, Some(vec!["nixos-25.05".to_string()]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: refs.3.4
    #[test]
    fn t_refs_3_4_an_expired_or_unparsable_cache_is_ignored() {
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let dir = temp_dir("expired");
        let previous = std::env::var_os("XDG_CACHE_HOME");
        std::env::set_var("XDG_CACHE_HOME", &dir);
        write_cache(&dir, r#"{"fetched":0,"channels":["nixos-25.05"]}"#);
        assert!(cached_channels().is_none());
        write_cache(&dir, "{not json");
        assert!(cached_channels().is_none());
        match previous {
            Some(previous) => std::env::set_var("XDG_CACHE_HOME", previous),
            None => std::env::remove_var("XDG_CACHE_HOME"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: refs.3.5
    #[test]
    fn t_refs_3_5_a_cached_empty_channel_list_is_ignored() {
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let dir = temp_dir("empty-cache");
        write_cache(
            &dir,
            &format!(r#"{{"fetched":{},"channels":[]}}"#, now_seconds()),
        );
        let previous = std::env::var_os("XDG_CACHE_HOME");
        std::env::set_var("XDG_CACHE_HOME", &dir);
        let cached = cached_channels();
        match previous {
            Some(previous) => std::env::set_var("XDG_CACHE_HOME", previous),
            None => std::env::remove_var("XDG_CACHE_HOME"),
        }
        assert!(cached.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: refs.3.6
    #[test]
    fn t_refs_3_6_scanning_uses_git_ls_remote_against_refs() {
        let (channels, args) = with_stub_git(
            "printf 'abc\\trefs/heads/nixos-25.05\\ndef\\trefs/heads/nixos-unstable\\n'",
            |_| scan_channels().unwrap_or_default(),
        );
        assert_eq!(
            channels,
            vec!["nixos-unstable".to_string(), "nixos-25.05".to_string()]
        );
        assert!(args.contains("ls-remote"), "{args}");
        assert!(args.contains("--heads"), "{args}");
        assert!(args.contains(NIXPKGS_GIT_URL), "{args}");
        assert!(args.contains("refs/heads/nixos-*"), "{args}");
    }

    // INVENTORY: refs.3.7
    #[test]
    fn t_refs_3_7_a_failing_scan_returns_the_first_non() {
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("failing");
        let git = dir.join("git");
        std::fs::write(
            &git,
            "#!/bin/sh\nprintf 'first line\\nsecond line\\n' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        let previous = std::env::var_os("PATH");
        std::env::set_var(
            "PATH",
            format!(
                "{}:{}",
                dir.display(),
                previous.as_deref().unwrap_or_default().to_string_lossy()
            ),
        );
        let result = scan_channels();
        match previous {
            Some(previous) => std::env::set_var("PATH", previous),
            None => std::env::remove_var("PATH"),
        }
        assert_eq!(result.unwrap_err(), "first line");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: refs.3.8
    #[test]
    fn t_refs_3_8_a_scan_with_no_channels_errors_with() {
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("no-channels");
        let git = dir.join("git");
        std::fs::write(&git, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        let previous = std::env::var_os("PATH");
        std::env::set_var(
            "PATH",
            format!(
                "{}:{}",
                dir.display(),
                previous.as_deref().unwrap_or_default().to_string_lossy()
            ),
        );
        let result = scan_channels();
        match previous {
            Some(previous) => std::env::set_var("PATH", previous),
            None => std::env::remove_var("PATH"),
        }
        assert_eq!(result.unwrap_err(), "no NixOS channels were found");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // INVENTORY: refs.3.9
    #[test]
    fn t_refs_3_9_a_successful_scan_writes_the_channel_cache() {
        let _guard = crate::TEST_PATH_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("cache-write");
        let git = dir.join("git");
        std::fs::write(&git, "#!/bin/sh\nprintf 'abc\\trefs/heads/nixos-25.05\\n'").unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        let previous_path = std::env::var_os("PATH");
        let previous_cache = std::env::var_os("XDG_CACHE_HOME");
        std::env::set_var(
            "PATH",
            format!(
                "{}:{}",
                dir.display(),
                previous_path
                    .as_deref()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
        );
        std::env::set_var("XDG_CACHE_HOME", &dir);
        let channels = scan_channels().unwrap();
        match previous_path {
            Some(previous) => std::env::set_var("PATH", previous),
            None => std::env::remove_var("PATH"),
        }
        match previous_cache {
            Some(previous) => std::env::set_var("XDG_CACHE_HOME", previous),
            None => std::env::remove_var("XDG_CACHE_HOME"),
        }
        assert_eq!(channels, vec!["nixos-25.05".to_string()]);
        let cache = dir.join("nix-settings-gui").join("nixpkgs-channels.json");
        let text = std::fs::read_to_string(&cache).unwrap();
        assert!(text.contains("nixos-25.05"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
