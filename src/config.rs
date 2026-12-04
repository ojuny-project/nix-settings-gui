use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// How the settings window presents pages: the menu list, or the category
/// grid modelled on the Windows 7 control panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    #[default]
    List,
    Categories,
}

impl ViewMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "list" => Some(Self::List),
            "categories" | "category" => Some(Self::Categories),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Categories => "categories",
        }
    }
}

/// A launch flag overrides the persisted view mode for that launch only.
pub fn effective_view_mode(flag: Option<ViewMode>, configured: ViewMode) -> ViewMode {
    flag.unwrap_or(configured)
}

impl<'de> Deserialize<'de> for ViewMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Ok(Self::parse(&value).unwrap_or_default())
    }
}

/// User settings persisted to `~/.config/nix-settings-gui/config.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub flake_path: Option<String>,
    #[serde(default)]
    pub terminal_command: Option<String>,
    #[serde(default = "default_rebuild_command")]
    pub rebuild_command: Option<String>,
    #[serde(default)]
    pub environment_reload_command: Option<String>,
    #[serde(default)]
    pub show_splash_on_reload: bool,
    #[serde(default = "default_splash_start_command")]
    pub splash_start_command: Option<String>,
    #[serde(default = "default_splash_end_command")]
    pub splash_end_command: Option<String>,
    #[serde(default)]
    pub recent_flake_paths: Vec<String>,
    #[serde(default = "default_true")]
    pub live_apply: bool,
    #[serde(default, skip_serializing)]
    pub reload_mango_on_rebuild: bool,
    #[serde(default, skip_serializing)]
    pub reload_dms_on_rebuild: bool,
    #[serde(default)]
    pub expand_details_by_default: bool,
    #[serde(default)]
    pub auto_git_sync: bool,
    #[serde(default)]
    pub view_mode: ViewMode,
}

fn default_true() -> bool {
    true
}

fn default_rebuild_command() -> Option<String> {
    Some("ojuny rebuild".to_string())
}

fn default_splash_start_command() -> Option<String> {
    Some("ojuny-login-splash-start".to_string())
}

fn default_splash_end_command() -> Option<String> {
    Some("ojuny-login-splash-stop".to_string())
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            flake_path: None,
            terminal_command: None,
            rebuild_command: Some("ojuny rebuild".to_string()),
            environment_reload_command: None,
            show_splash_on_reload: false,
            splash_start_command: default_splash_start_command(),
            splash_end_command: default_splash_end_command(),
            recent_flake_paths: Vec::new(),
            live_apply: true,
            reload_mango_on_rebuild: false,
            reload_dms_on_rebuild: false,
            expand_details_by_default: false,
            auto_git_sync: false,
            view_mode: ViewMode::List,
        }
    }
}

impl AppConfig {
    pub fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".config"));
        base.join("nix-settings-gui").join("config.json")
    }

    fn read_json(path: &std::path::Path) -> Option<serde_json::Value> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn merge_json(base: &mut serde_json::Value, overlay: serde_json::Value) {
        match (base, overlay) {
            (serde_json::Value::Object(base), serde_json::Value::Object(overlay)) => {
                for (key, value) in overlay {
                    Self::merge_json(base.entry(key).or_insert(serde_json::Value::Null), value);
                }
            }
            (base, overlay) => *base = overlay,
        }
    }

    pub fn load() -> Self {
        let mut value = Self::read_json(std::path::Path::new(
            "/etc/nix-settings-gui/integration.json",
        ))
        .unwrap_or_else(|| serde_json::json!({}));
        if let Some(user) = Self::read_json(&Self::path()) {
            Self::merge_json(&mut value, user);
        }
        let mut config: Self = serde_json::from_value(value).unwrap_or_default();
        config.terminal_command = config
            .terminal_command
            .filter(|value| !value.trim().is_empty());
        config.rebuild_command = config
            .rebuild_command
            .filter(|value| !value.trim().is_empty());
        config.environment_reload_command = config
            .environment_reload_command
            .filter(|value| !value.trim().is_empty());
        config.splash_start_command = config
            .splash_start_command
            .filter(|value| !value.trim().is_empty());
        config.splash_end_command = config
            .splash_end_command
            .filter(|value| !value.trim().is_empty());
        config.flake_path = effective_flake_path(config.flake_path.take(), system_flake_path());
        if config.environment_reload_command.is_none() {
            let mut commands = Vec::new();
            if config.reload_mango_on_rebuild {
                commands.push("mmsg dispatch reload_config");
            }
            if config.reload_dms_on_rebuild {
                commands.push("dms kill && mmsg dispatch spawn_shell,dms run --session");
            }
            if !commands.is_empty() {
                config.environment_reload_command = Some(commands.join(" && "));
            }
        }
        config
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, json).map_err(|e| format!("cannot write config: {e}"))
    }

    /// Record `flake` as the current path and move it to the front of recents.
    pub fn remember(&mut self, flake: &str) {
        self.flake_path = Some(flake.to_string());
        self.recent_flake_paths.retain(|p| p != flake);
        self.recent_flake_paths.insert(0, flake.to_string());
        self.recent_flake_paths.truncate(10);
    }
}

/// A configured path wins over the system default. Otherwise the system file
/// supplies the path, or `None` when neither source names a usable flake.
fn effective_flake_path(configured: Option<String>, system: Option<String>) -> Option<String> {
    configured.or(system)
}

/// The Ojuny configuration projects `ojuny.repoPath` to this file. The GUI
/// still accepts an explicit path, so a user can point it elsewhere.
fn system_flake_path() -> Option<String> {
    system_flake_path_from(std::path::Path::new("/etc/ojuny/flake-path"))
}

fn system_flake_path_from(source: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(source).ok()?;
    let path = text.trim();
    if path.is_empty() || !PathBuf::from(path).join("flake.nix").is_file() {
        return None;
    }
    Some(path.to_string())
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remember_keeps_recent_unique() {
        let mut config = AppConfig::default();
        config.remember("/tmp/a");
        config.remember("/tmp/b");
        config.remember("/tmp/a");
        assert_eq!(config.flake_path.as_deref(), Some("/tmp/a"));
        assert_eq!(config.recent_flake_paths, vec!["/tmp/a", "/tmp/b"]);
    }

    #[test]
    fn defaults_enable_live_apply() {
        let config = AppConfig::default();
        assert!(config.live_apply);
        assert!(config.environment_reload_command.is_none());
        assert_eq!(config.rebuild_command.as_deref(), Some("ojuny rebuild"));
        assert!(!config.expand_details_by_default);
        assert!(!config.auto_git_sync);
    }

    #[test]
    fn migrates_old_reload_switches() {
        let config: AppConfig = serde_json::from_str(r#"{"reload_dms_on_rebuild":true}"#).unwrap();
        let mut loaded = config;
        if loaded.environment_reload_command.is_none() {
            let mut commands = Vec::new();
            if loaded.reload_mango_on_rebuild {
                commands.push("mmsg dispatch reload_config");
            }
            if loaded.reload_dms_on_rebuild {
                commands.push("dms kill && mmsg dispatch spawn_shell,dms run --session");
            }
            if !commands.is_empty() {
                loaded.environment_reload_command = Some(commands.join(" && "));
            }
        }
        assert_eq!(
            loaded.environment_reload_command.as_deref(),
            Some("dms kill && mmsg dispatch spawn_shell,dms run --session")
        );
    }

    #[test]
    fn missing_auto_git_sync_deserializes_to_off() {
        let config: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(!config.auto_git_sync);
    }

    #[test]
    fn parses_view_mode_names() {
        assert_eq!(ViewMode::parse("list"), Some(ViewMode::List));
        assert_eq!(ViewMode::parse(" CATEGORIES "), Some(ViewMode::Categories));
        assert_eq!(ViewMode::parse("grid"), None);
        assert_eq!(ViewMode::List.as_str(), "list");
        assert_eq!(ViewMode::Categories.as_str(), "categories");
    }

    #[test]
    fn missing_view_mode_defaults_to_list() {
        let config: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config.view_mode, ViewMode::List);
    }

    #[test]
    fn unknown_view_mode_falls_back_to_list() {
        let config: AppConfig = serde_json::from_str(r#"{"view_mode":"grid"}"#).unwrap();
        assert_eq!(config.view_mode, ViewMode::List);
    }

    fn temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nsg-config-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ))
    }

    #[test]
    // INVENTORY: gui.20.1
    fn reads_the_system_flake_path_file() {
        let root = temp_dir("system-path");
        let flake = root.join("flake");
        std::fs::create_dir_all(&flake).unwrap();
        std::fs::write(flake.join("flake.nix"), "{}").unwrap();
        let source = root.join("flake-path");
        std::fs::write(&source, flake.display().to_string()).unwrap();
        assert_eq!(
            system_flake_path_from(&source).as_deref(),
            Some(flake.to_str().unwrap())
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: gui.20.2
    fn trims_the_system_flake_path_contents() {
        let root = temp_dir("trim");
        let flake = root.join("flake");
        std::fs::create_dir_all(&flake).unwrap();
        std::fs::write(flake.join("flake.nix"), "{}").unwrap();
        let source = root.join("flake-path");
        std::fs::write(&source, format!("  {}\n", flake.display())).unwrap();
        assert_eq!(
            system_flake_path_from(&source).as_deref(),
            Some(flake.to_str().unwrap())
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: gui.20.3
    fn rejects_a_system_path_without_a_flake() {
        let root = temp_dir("no-flake");
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("flake-path");
        std::fs::write(&source, root.display().to_string()).unwrap();
        assert!(system_flake_path_from(&source).is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    // INVENTORY: gui.20.4
    fn a_configured_path_wins_over_the_system_file() {
        assert_eq!(
            effective_flake_path(Some("/configured".to_string()), Some("/system".to_string()))
                .as_deref(),
            Some("/configured")
        );
    }

    #[test]
    // INVENTORY: gui.20.5
    fn a_missing_or_empty_system_file_leaves_the_path_unset() {
        let root = temp_dir("empty");
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("flake-path");
        std::fs::write(&source, "  \n").unwrap();
        assert!(system_flake_path_from(&source).is_none());
        assert!(system_flake_path_from(&root.join("missing")).is_none());
        assert_eq!(effective_flake_path(None, None), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn round_trips_through_json() {
        let mut config = AppConfig::default();
        config.remember("/tmp/flake");
        config.terminal_command = Some("ghostty -e zsh -c '{cmd}'".into());
        config.environment_reload_command =
            Some("dms kill && mmsg dispatch spawn_shell,dms run".into());
        config.live_apply = false;
        config.expand_details_by_default = true;
        config.auto_git_sync = true;
        config.view_mode = ViewMode::Categories;
        let json = serde_json::to_string(&config).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.flake_path, config.flake_path);
        assert_eq!(back.terminal_command, config.terminal_command);
        assert_eq!(back.live_apply, config.live_apply);
        assert_eq!(
            back.environment_reload_command,
            config.environment_reload_command
        );
        assert_eq!(
            back.expand_details_by_default,
            config.expand_details_by_default
        );
        assert_eq!(back.auto_git_sync, config.auto_git_sync);
        assert_eq!(back.view_mode, config.view_mode);
    }
}
