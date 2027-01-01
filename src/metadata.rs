use std::os::unix::process::CommandExt;
use std::process::Command;

use serde::Deserialize;

/// An embedded copy of the option-registry extractor. It is evaluated with
/// `nix eval` and returns one level of a flake's option set as JSON.
const OPTIONS_TO_JSON: &str = include_str!("nix/options-to-json.nix");

/// An embedded copy of the Dux Modular Shell plugin registry extractor. It is evaluated
/// with `nix eval` and returns the registry's plugin ids as JSON.
const DUX_PLUGINS_TO_JSON: &str = include_str!("nix/dms-plugins-to-json.nix");

/// An embedded copy of the one-plugin settings extractor. It reads only the
/// requested plugin's `plugin.json` and settings QML.
const DUX_PLUGIN_SETTINGS_TO_JSON: &str = include_str!("nix/dms-plugin-settings-to-json.nix");

/// An embedded copy of the wallpaper extractor. It returns the generated
/// wallpaper directory for the selected target, or the raw presets from the
/// config flake input when the target has no generated set.
const WALLPAPERS_TO_JSON: &str = include_str!("nix/wallpapers-to-json.nix");

/// An embedded copy of the security status extractor. It evaluates the
/// selected configuration's security options into status rows.
const SECURITY_STATUS_TO_JSON: &str = include_str!("nix/security-status-to-json.nix");

/// Applies the registry extractor to its named arguments. The values arrive
/// through the environment so no user path is interpolated into Nix source.
const DUX_PLUGINS_APPLY: &str = r#"f: f {
  flakePath = builtins.getEnv "NSG_FLAKE_PATH";
  system = builtins.getEnv "NSG_SYSTEM";
}"#;

/// Applies the wallpaper extractor to its named arguments.
const WALLPAPERS_APPLY: &str = r#"f: f {
  flakePath = builtins.getEnv "NSG_FLAKE_PATH";
  target = builtins.getEnv "NSG_TARGET";
  presetOption = builtins.getEnv "NSG_PRESET_OPTION";
  presetSource = builtins.getEnv "NSG_PRESET_SOURCE";
}"#;

/// Applies the security status extractor to its named arguments.
const SECURITY_STATUS_APPLY: &str = r#"f: f {
  flakePath = builtins.getEnv "NSG_FLAKE_PATH";
  target = builtins.getEnv "NSG_TARGET";
}"#;

/// Applies the one-plugin settings extractor to its named arguments.
const DUX_PLUGIN_SETTINGS_APPLY: &str = r#"f: f {
  flakePath = builtins.getEnv "NSG_FLAKE_PATH";
  system = builtins.getEnv "NSG_SYSTEM";
  pluginId = builtins.getEnv "NSG_PLUGIN_ID";
}"#;

/// Applies the option extractor to its named arguments.
const OPTIONS_APPLY: &str = r#"f: f {
  flakePath = builtins.getEnv "NSG_FLAKE_PATH";
  target = builtins.getEnv "NSG_TARGET";
  path = builtins.fromJSON (builtins.getEnv "NSG_PATH_JSON");
  detail = builtins.fromJSON (builtins.getEnv "NSG_DETAIL");
  full = builtins.fromJSON (builtins.getEnv "NSG_FULL");
}"#;

/// The Nix system string for the machine the app runs on.
fn host_system() -> String {
    let arch = match std::env::consts::ARCH {
        "x86" => "i686",
        "arm" => "armv7l",
        other => other,
    };
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    format!("{arch}-{os}")
}

/// Evaluate an embedded extractor with explicit arguments.
///
/// `--impure` is required because the extractor reads a local flake through
/// `builtins.getFlake`. `--apply` calls the file's top-level function; recent
/// Nix versions do not auto-call it from `--argstr`.
fn eval_command(script: &std::path::Path, apply: &str, envs: &[(&str, &str)]) -> Command {
    let mut command = Command::new("nix");
    command.args([
        "eval",
        "--json",
        "--impure",
        "--extra-experimental-features",
        "nix-command flakes",
        "--file",
    ]);
    command.arg(script).arg("--apply").arg(apply);
    for (name, value) in envs {
        command.env(name, value);
    }
    // QEMU user-mode cannot propagate exec failures through glibc posix_spawn.
    // A no-op pre_exec hook forces the fork/exec path so a missing nix binary
    // returns the spawn error instead of a false empty eval failure.
    unsafe {
        command.pre_exec(|| Ok(()));
    }
    command
}

fn eval_script(
    script: &std::path::Path,
    apply: &str,
    envs: &[(&str, &str)],
) -> Result<String, String> {
    let output = eval_command(script, apply, envs)
        .output()
        .map_err(|e| format!("failed to run nix: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("nix eval failed: {}", stderr.trim()));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("nix output was not utf8: {e}"))
}

/// A configuration target inside a flake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    FlakeParts,
    Nixos(String),
    Home(String),
    HomeInNixos { host: String, user: String },
    Darwin(String),
}

impl Target {
    pub fn parse(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split(':').collect();
        match parts.first().copied()? {
            "fp" => Some(Target::FlakeParts),
            "nixos" => Some(Target::Nixos(parts.get(1)?.to_string())),
            "home" => Some(Target::Home(parts.get(1)?.to_string())),
            "hm" => Some(Target::HomeInNixos {
                host: parts.get(1)?.to_string(),
                user: parts.get(2)?.to_string(),
            }),
            "darwin" => Some(Target::Darwin(parts.get(1)?.to_string())),
            _ => None,
        }
    }

    /// The `target` argument the Nix extractor and nixd both expect.
    pub fn as_arg(&self) -> String {
        match self {
            Target::FlakeParts => "fp".to_string(),
            Target::Nixos(host) => format!("nixos:{host}"),
            Target::Home(user) => format!("home:{user}"),
            Target::HomeInNixos { host, user } => format!("hm:{host}:{user}"),
            Target::Darwin(host) => format!("darwin:{host}"),
        }
    }

    /// The target for the wallpaper extractor. A dendritic flake scans as
    /// `fp`, but its generated wallpaper set lives on the host configuration,
    /// so the wallpaper scan needs that host when one is known.
    pub fn wallpaper_arg(&self, host: &str) -> String {
        match self {
            Target::FlakeParts | Target::Nixos(_) if !host.is_empty() => {
                format!("nixos:{host}")
            }
            _ => self.as_arg(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChildOption {
    pub name: String,
    pub path: String,
    pub segments: Vec<String>,
    #[serde(rename = "type")]
    pub type_str: String,
    pub description: String,
    pub read_only: bool,
    pub visible: bool,
    pub internal: bool,
    pub set: bool,
    pub has_children: bool,
    #[serde(default)]
    pub default: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Position {
    pub file: String,
    pub line: i64,
    pub column: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Definition {
    pub file: String,
    pub line: i64,
    pub column: i64,
    pub value: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OptionDetail {
    pub config_name: String,
    pub path: String,
    pub value: Option<String>,
    pub declarations: Vec<Position>,
    pub definitions: Vec<Definition>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConfigNames {
    pub nixos: Vec<String>,
    pub home: Vec<String>,
    pub darwin: Vec<String>,
    pub flake_parts: bool,
}

#[derive(Debug, Deserialize)]
struct ConfigsPayload {
    configs: ConfigNames,
}

#[derive(Debug, Deserialize)]
struct OptionsPayload {
    options: Vec<ChildOption>,
}

/// Write the embedded extractor to a stable temp path and return it.
fn script_path() -> std::path::PathBuf {
    let path = std::env::temp_dir().join("nix-settings-gui-options-to-json.nix");
    let _ = std::fs::write(&path, OPTIONS_TO_JSON);
    path
}

/// One plugin of the upstream Dux Modular Shell plugin registry: the id as written in
/// configuration, plus the registry's display metadata when available.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RegistryPlugin {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub repo: Option<String>,
    /// Path to the plugin's settings QML, relative to the plugin directory.
    #[serde(default)]
    pub settings: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PluginsPayload {
    plugins: Vec<RegistryPlugin>,
}

/// The ids (and metadata) of the config flake's Dux Modular Shell plugin registry, via
/// `nix eval` of the embedded extractor. Reads `dux-plugin-registry` first,
/// then the legacy `dms-plugin-registry` and `dms-plugins` inputs. Empty/error
/// when the flake has no desktop shell input.
pub fn dms_plugins(flake_path: &str) -> Result<Vec<RegistryPlugin>, String> {
    let path = std::env::temp_dir().join("nix-settings-gui-dux-plugins-to-json.nix");
    let _ = std::fs::write(&path, DUX_PLUGINS_TO_JSON);
    let system = host_system();
    let json = eval_script(
        &path,
        DUX_PLUGINS_APPLY,
        &[("NSG_FLAKE_PATH", flake_path), ("NSG_SYSTEM", &system)],
    )?;
    let payload: PluginsPayload =
        serde_json::from_str(&json).map_err(|e| format!("cannot parse nix output: {e}"))?;
    Ok(payload.plugins)
}

/// One wallpaper entry, either a bundled preset or a user image.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WallpaperPreset {
    pub name: String,
    pub label: String,
    pub path: String,
}

/// The generated wallpaper set for one configuration target. The raw fallback
/// returned for unsupported targets leaves the generated fields empty.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WallpaperSet {
    #[serde(default)]
    pub directory: String,
    #[serde(default)]
    pub selected: String,
    #[serde(default, rename = "default")]
    pub default_path: String,
    #[serde(default, rename = "storePath")]
    pub store_path: String,
    #[serde(default, rename = "drvPath")]
    pub drv_path: String,
    #[serde(default)]
    pub presets: Vec<WallpaperPreset>,
    #[serde(default)]
    pub user: Vec<WallpaperPreset>,
    /// A non-fatal problem with the generated set, for example a failed
    /// `nix-store --realise`. The empty string means no warning.
    #[serde(default)]
    pub warning: String,
}

/// Ensure the generated wallpaper directory exists in the store. A failure is
/// returned so the picker can report that the previews are not built.
fn realize_wallpapers(out_path: &str, drv_path: &str) -> Option<String> {
    if out_path.is_empty() || std::path::Path::new(out_path).exists() {
        return None;
    }
    if drv_path.is_empty() {
        return None;
    }
    match Command::new("nix-store")
        .arg("--realise")
        .arg(drv_path)
        .output()
    {
        Ok(output) if output.status.success() => None,
        Ok(output) => {
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Some(if detail.is_empty() {
                "the generated wallpaper set could not be built".to_string()
            } else {
                format!("the generated wallpaper set could not be built: {detail}")
            })
        }
        Err(error) => Some(format!(
            "the generated wallpaper set could not be built: {error}"
        )),
    }
}

/// The generated wallpaper set for a target, or the raw presets declared by
/// the config flake input when the target has no generated set.
pub fn wallpaper_set(
    flake_path: &str,
    target: &str,
    preset_option: &str,
    preset_source: &str,
) -> Result<WallpaperSet, String> {
    let path = std::env::temp_dir().join("nix-settings-gui-wallpapers-to-json.nix");
    let _ = std::fs::write(&path, WALLPAPERS_TO_JSON);
    let json = eval_script(
        &path,
        WALLPAPERS_APPLY,
        &[
            ("NSG_FLAKE_PATH", flake_path),
            ("NSG_TARGET", target),
            ("NSG_PRESET_OPTION", preset_option),
            ("NSG_PRESET_SOURCE", preset_source),
        ],
    )?;
    let payload: WallpaperSet =
        serde_json::from_str(&json).map_err(|e| format!("cannot parse nix output: {e}"))?;
    let warning = realize_wallpapers(&payload.store_path, &payload.drv_path);
    Ok(WallpaperSet {
        warning: warning.unwrap_or_default(),
        ..payload
    })
}

/// The evaluated security status rows for a target.
pub fn security_status(
    flake_path: &str,
    target: &str,
) -> Result<Vec<crate::security_status::StatusRow>, String> {
    let path = std::env::temp_dir().join("nix-settings-gui-security-status-to-json.nix");
    let _ = std::fs::write(&path, SECURITY_STATUS_TO_JSON);
    let json = eval_script(
        &path,
        SECURITY_STATUS_APPLY,
        &[("NSG_FLAKE_PATH", flake_path), ("NSG_TARGET", target)],
    )?;
    crate::security_status::parse(&json)
}

#[cfg(test)]
mod wallpaper_tests {
    use super::*;

    #[test]
    fn realize_skips_when_there_is_nothing_to_build() {
        assert_eq!(realize_wallpapers("", ""), None);
        assert_eq!(realize_wallpapers("/tmp", ""), None);
        assert_eq!(realize_wallpapers("/nix/store/does-not-exist", ""), None);
    }

    #[test]
    fn a_wallpaper_set_parses_without_the_warning_field() {
        let set: WallpaperSet = serde_json::from_str(
            r#"{"directory":"","selected":"","default":"","storePath":"","drvPath":"","presets":[],"user":[]}"#,
        )
        .unwrap();
        assert_eq!(set.warning, "");
    }
}

#[derive(Debug, Deserialize)]
struct PluginSettingsPayload {
    #[allow(dead_code)]
    id: String,
    #[serde(default)]
    settings: Option<String>,
}

/// The declarative settings QML of one registry plugin, or `None` when the
/// plugin ships no settings file. Evaluates only that plugin's package.
pub fn dms_plugin_settings(flake_path: &str, plugin_id: &str) -> Result<Option<String>, String> {
    let path = std::env::temp_dir().join("nix-settings-gui-dux-plugin-settings-to-json.nix");
    let _ = std::fs::write(&path, DUX_PLUGIN_SETTINGS_TO_JSON);
    let system = host_system();
    let json = eval_script(
        &path,
        DUX_PLUGIN_SETTINGS_APPLY,
        &[
            ("NSG_FLAKE_PATH", flake_path),
            ("NSG_SYSTEM", &system),
            ("NSG_PLUGIN_ID", plugin_id),
        ],
    )?;
    let payload: PluginSettingsPayload =
        serde_json::from_str(&json).map_err(|e| format!("cannot parse nix output: {e}"))?;
    Ok(payload.settings)
}

fn run(
    flake_path: &str,
    target: &str,
    path: &[String],
    detail: bool,
    full: bool,
) -> Result<String, String> {
    let script = script_path();
    let path_json = serde_json::to_string(path).map_err(|e| format!("cannot encode path: {e}"))?;
    let detail_json = if detail { "true" } else { "false" };
    let full_json = if full { "true" } else { "false" };
    eval_script(
        &script,
        OPTIONS_APPLY,
        &[
            ("NSG_FLAKE_PATH", flake_path),
            ("NSG_TARGET", target),
            ("NSG_PATH_JSON", &path_json),
            ("NSG_DETAIL", detail_json),
            ("NSG_FULL", full_json),
        ],
    )
}

/// List the configurations a flake exposes.
pub fn configs(flake_path: &str) -> Result<ConfigNames, String> {
    let json = run(flake_path, "", &[], false, false)?;
    let payload: ConfigsPayload =
        serde_json::from_str(&json).map_err(|e| format!("cannot parse nix output: {e}"))?;
    Ok(payload.configs)
}

/// Enumerate the options directly under `path` for one target.
pub fn enumerate(
    flake_path: &str,
    target: &Target,
    path: &[String],
) -> Result<Vec<ChildOption>, String> {
    let json = run(flake_path, &target.as_arg(), path, false, false)?;
    let payload: OptionsPayload =
        serde_json::from_str(&json).map_err(|e| format!("cannot parse nix output: {e}"))?;
    Ok(payload.options)
}

/// Fetch the value, declarations, and definitions of a single option.
pub fn detail(flake_path: &str, target: &Target, path: &[String]) -> Result<OptionDetail, String> {
    let json = run(flake_path, &target.as_arg(), path, true, false)?;
    serde_json::from_str(&json).map_err(|e| format!("cannot parse nix output: {e}"))
}

#[derive(Debug, Deserialize)]
struct PathsPayload {
    paths: Vec<String>,
}

/// Every option path in one target's registry, via a recursive (full) eval.
/// Used as the add-option autocomplete source when a complete list is wanted.
pub fn all_options(flake_path: &str, target: &Target) -> Result<Vec<String>, String> {
    let json = run(flake_path, &target.as_arg(), &[], false, true)?;
    let payload: PathsPayload =
        serde_json::from_str(&json).map_err(|e| format!("cannot parse nix output: {e}"))?;
    Ok(payload.paths)
}

/// The pretty-printed default expression of one option, read from its parent.
pub fn default_expression(
    flake_path: &str,
    target: &Target,
    path: &[String],
) -> Result<String, String> {
    let (name, parent) = path.split_last().ok_or("empty option path")?;
    let options = enumerate(flake_path, target, parent)?;
    find_default(&options, name)
}

fn find_default(options: &[ChildOption], name: &str) -> Result<String, String> {
    options
        .iter()
        .find(|option| option.name == name)
        .map(|option| option.default.clone())
        .ok_or_else(|| format!("no option named {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // INVENTORY: metadata.7.5
    fn registry_command_is_impure_and_applies_the_extractor() {
        let command = eval_command(
            std::path::Path::new("/tmp/dms.nix"),
            DUX_PLUGINS_APPLY,
            &[("NSG_FLAKE_PATH", "/repo"), ("NSG_SYSTEM", "x86_64-linux")],
        );
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|arg| arg == "--impure"));
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "--apply" && pair[1] == DUX_PLUGINS_APPLY));
        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(envs.contains(&("NSG_FLAKE_PATH".to_string(), Some("/repo".to_string()))));
        assert!(envs.contains(&("NSG_SYSTEM".to_string(), Some("x86_64-linux".to_string()))));
    }

    #[test]
    // INVENTORY: metadata.2.7
    fn host_system_is_a_nix_triple() {
        let system = host_system();
        assert!(system.contains('-'), "{system}");
    }

    #[test]
    // INVENTORY: metadata.9.3
    fn plugin_settings_command_passes_the_plugin_id() {
        let command = eval_command(
            std::path::Path::new("/tmp/dms-settings.nix"),
            DUX_PLUGIN_SETTINGS_APPLY,
            &[
                ("NSG_FLAKE_PATH", "/repo"),
                ("NSG_SYSTEM", "x86_64-linux"),
                ("NSG_PLUGIN_ID", "barDropdown"),
            ],
        );
        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(envs.contains(&("NSG_PLUGIN_ID".to_string(), Some("barDropdown".to_string()))));
    }

    #[test]
    #[ignore = "needs a sibling ojuny-template checkout and Nix evaluation"]
    fn loads_registry_from_sibling_template() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ojuny-template");
        if !path.join("flake.nix").exists() {
            return;
        }
        let plugins =
            dms_plugins(&path.to_string_lossy()).expect("the template registry should load");
        assert!(
            plugins.len() > 100,
            "registry had {} plugins",
            plugins.len()
        );
    }

    #[test]
    #[ignore = "needs a sibling ojuny-template checkout and Nix evaluation"]
    fn loads_plugin_settings_from_sibling_template() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ojuny-template");
        if !path.join("flake.nix").exists() {
            return;
        }
        let qml = dms_plugin_settings(&path.to_string_lossy(), "barDropdown")
            .expect("the registry plugin should load")
            .expect("barDropdown ships settings");
        assert!(qml.contains("settingKey"));
    }

    #[test]
    // INVENTORY: metadata.1.1
    // INVENTORY: metadata.1.2
    // INVENTORY: metadata.1.4
    fn parses_targets() {
        assert_eq!(Target::parse("fp"), Some(Target::FlakeParts));
        assert_eq!(
            Target::parse("nixos:x570"),
            Some(Target::Nixos("x570".into()))
        );
        assert_eq!(
            Target::parse("hm:x570:den"),
            Some(Target::HomeInNixos {
                host: "x570".into(),
                user: "den".into()
            })
        );
        assert_eq!(Target::parse("home:den").unwrap().as_arg(), "home:den");
        assert!(Target::parse("bogus").is_none());
    }

    #[test]
    fn wallpaper_target_uses_the_host_for_a_dendritic_flake() {
        assert_eq!(Target::FlakeParts.wallpaper_arg("ojuny"), "nixos:ojuny");
        assert_eq!(Target::FlakeParts.wallpaper_arg(""), "fp");
        assert_eq!(
            Target::Nixos("fixture".into()).wallpaper_arg("ojuny"),
            "nixos:ojuny"
        );
        assert_eq!(
            Target::Home("den".into()).wallpaper_arg("ojuny"),
            "home:den"
        );
    }

    #[test]
    fn parses_child_options() {
        let json = r#"{"config_name":"nixos:x","path":"","options":[
            {"name":"services","path":"services","segments":["services"],
             "type":"namespace","description":"","read_only":false,"visible":true,
             "internal":false,"set":false,"has_children":true}
        ]}"#;
        let payload: OptionsPayload = serde_json::from_str(json).unwrap();
        assert_eq!(payload.options[0].name, "services");
        assert!(payload.options[0].has_children);
        assert_eq!(payload.options[0].default, "");
    }

    #[test]
    // INVENTORY: metadata.4.3
    // INVENTORY: gui.21.2
    fn find_default_reads_pretty_printed_value() {
        let json = r#"{"config_name":"nixos:x","path":"services","options":[
            {"name":"openssh","path":"services.openssh","segments":["services","openssh"],
             "type":"submodule","description":"","read_only":false,"visible":true,
             "internal":false,"set":false,"has_children":true,
             "default":"{\n  enable = false;\n}"}
        ]}"#;
        let payload: OptionsPayload = serde_json::from_str(json).unwrap();
        let default = find_default(&payload.options, "openssh").unwrap();
        assert!(default.contains("enable = false"));
        assert!(find_default(&payload.options, "missing").is_err());
    }

    #[test]
    fn parses_full_option_paths() {
        let json = r#"{"config_name":"nixos:x","paths":["services.pipewire.enable"]}"#;
        let payload: PathsPayload = serde_json::from_str(json).unwrap();
        assert_eq!(payload.paths, vec!["services.pipewire.enable"]);
    }

    #[test]
    fn parses_option_detail() {
        let json = r#"{"config_name":"nixos:x","path":"services.openssh.enable",
            "value":"true",
            "declarations":[{"file":"/etc/nixos/configuration.nix","line":5,"column":3}],
            "definitions":[{"file":"/etc/nixos/configuration.nix","line":5,"column":3,"value":"true"}]}"#;
        let detail: OptionDetail = serde_json::from_str(json).unwrap();
        assert_eq!(detail.value.as_deref(), Some("true"));
        assert_eq!(detail.declarations[0].line, 5);
    }

    // INVENTORY: metadata.1.3
    #[test]
    fn t_metadata_1_3_a_nixos_home_or_darwin_target_without() {
        assert!(Target::parse("nixos").is_none());
        assert!(Target::parse("home").is_none());
        assert!(Target::parse("darwin").is_none());
        assert!(Target::parse("hm:x570").is_none());
        assert!(Target::parse("hm").is_none());
    }

    // INVENTORY: metadata.1.5
    #[test]
    fn t_metadata_1_5_hm_requires_both_the_host_and_the() {
        assert_eq!(
            Target::parse("hm:x570:den").map(|target| target.as_arg()),
            Some("hm:x570:den".to_string())
        );
        assert!(Target::parse("hm:x570:").is_some());
        assert!(Target::parse("hm").is_none());
    }

    fn stub_dir(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "nsg-metadata-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    struct PathGuard(Option<std::ffi::OsString>);

    impl PathGuard {
        fn prepend(dir: &std::path::Path) -> Self {
            let old = std::env::var_os("PATH");
            let joined = match &old {
                Some(old) => format!("{}:{}", dir.display(), old.to_string_lossy()),
                None => dir.display().to_string(),
            };
            std::env::set_var("PATH", joined);
            Self(old)
        }

        fn only(dir: &std::path::Path) -> Self {
            let old = std::env::var_os("PATH");
            std::env::set_var("PATH", dir);
            Self(old)
        }
    }

    impl Drop for PathGuard {
        fn drop(&mut self) {
            match self.0.take() {
                Some(old) => std::env::set_var("PATH", old),
                None => std::env::remove_var("PATH"),
            }
        }
    }

    fn write_script(dir: &std::path::Path, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).unwrap();
    }

    fn nix_stub(dir: &std::path::Path, output: &str) {
        let body = format!("#!/bin/sh\ncat {}\n", dir.join("stdout.json").display());
        std::fs::write(dir.join("stdout.json"), output).unwrap();
        write_script(dir, "nix", &body);
    }

    fn failing_nix_stub(dir: &std::path::Path, message: &str) {
        let body = format!("#!/bin/sh\necho \"{message}\" >&2\nexit 1\n");
        write_script(dir, "nix", &body);
    }

    const CHILD_OPTION: &str = r#"{"name":"services","path":"services","segments":["services"],
        "type":"namespace","description":"","read_only":false,"visible":true,
        "internal":false,"set":false,"has_children":true}"#;

    // INVENTORY: metadata.2.1
    #[test]
    fn t_metadata_2_1_enumerate_returns_the_direct_children_of_a() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("enumerate");
        nix_stub(&dir, &format!(r#"{{"options":[{CHILD_OPTION}]}}"#));
        let _path = PathGuard::prepend(&dir);
        let options = enumerate("/flake", &Target::FlakeParts, &[]).unwrap();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].name, "services");
        assert!(options[0].has_children);
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.2.2
    #[test]
    fn t_metadata_2_2_detail_returns_the_value_declarations_and_definitions() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("detail");
        nix_stub(
            &dir,
            r#"{"config_name":"nixos:x","path":"services.openssh.enable","value":"true",
                "declarations":[{"file":"/etc/nixos/configuration.nix","line":5,"column":3}],
                "definitions":[{"file":"/etc/nixos/configuration.nix","line":5,"column":3,"value":"true"}]}"#,
        );
        let _path = PathGuard::prepend(&dir);
        let detail = detail(
            "/flake",
            &Target::Nixos("x".to_string()),
            &[
                "services".to_string(),
                "openssh".to_string(),
                "enable".to_string(),
            ],
        )
        .unwrap();
        assert_eq!(detail.value.as_deref(), Some("true"));
        assert_eq!(detail.declarations.len(), 1);
        assert_eq!(detail.definitions.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.2.3
    #[test]
    fn t_metadata_2_3_all_options_returns_every_option_path_for() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("all");
        nix_stub(
            &dir,
            r#"{"paths":["services.openssh.enable","services.pipewire.enable"]}"#,
        );
        let _path = PathGuard::prepend(&dir);
        let paths = all_options("/flake", &Target::FlakeParts).unwrap();
        assert_eq!(
            paths,
            ["services.openssh.enable", "services.pipewire.enable"]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.2.4
    #[test]
    fn t_metadata_2_4_a_non_zero_nix_exit_returns_nix() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("failing");
        failing_nix_stub(&dir, "attribute 'nope' missing");
        let _path = PathGuard::prepend(&dir);
        let error = enumerate("/flake", &Target::FlakeParts, &[]).unwrap_err();
        assert_eq!(error, "nix eval failed: attribute 'nope' missing");
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.2.5
    #[test]
    fn t_metadata_2_5_output_that_is_not_json_returns_cannot() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("not-json");
        nix_stub(&dir, "this is not json");
        let _path = PathGuard::prepend(&dir);
        let error = enumerate("/flake", &Target::FlakeParts, &[]).unwrap_err();
        assert!(error.starts_with("cannot parse nix output"), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.2.6
    #[test]
    fn t_metadata_2_6_the_eval_command_passes_impure_apply_and() {
        let command = eval_command(
            std::path::Path::new("/tmp/options.nix"),
            OPTIONS_APPLY,
            &[
                ("NSG_FLAKE_PATH", "/repo"),
                ("NSG_TARGET", "fp"),
                ("NSG_PATH_JSON", "[]"),
                ("NSG_DETAIL", "false"),
                ("NSG_FULL", "false"),
            ],
        );
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|arg| arg == "--impure"));
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "--apply" && pair[1] == OPTIONS_APPLY));
        let envs: Vec<String> = command
            .get_envs()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        for name in [
            "NSG_FLAKE_PATH",
            "NSG_TARGET",
            "NSG_PATH_JSON",
            "NSG_DETAIL",
            "NSG_FULL",
        ] {
            assert!(envs.iter().any(|env| env == name), "missing {name}");
        }
    }

    // INVENTORY: metadata.4.1
    #[test]
    fn t_metadata_4_1_default_expression_enumerates_the_parent_path_and() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("default");
        nix_stub(
            &dir,
            r#"{"options":[{"name":"openssh","path":"services.openssh","segments":["services","openssh"],
                "type":"submodule","description":"","read_only":false,"visible":true,
                "internal":false,"set":false,"has_children":true,"default":"{ enable = true; }"}]}"#,
        );
        let _path = PathGuard::prepend(&dir);
        let default = default_expression(
            "/flake",
            &Target::Nixos("x".to_string()),
            &["services".to_string(), "openssh".to_string()],
        )
        .unwrap();
        assert_eq!(default, "{ enable = true; }");
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.4.2
    #[test]
    fn t_metadata_4_2_an_empty_path_is_rejected() {
        let error = default_expression("/flake", &Target::FlakeParts, &[]).unwrap_err();
        assert_eq!(error, "empty option path");
    }

    // INVENTORY: metadata.6.1
    #[test]
    fn t_metadata_6_1_a_nix_eval_failure_surfaces_the_stderr() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("eval-fail");
        failing_nix_stub(&dir, "error: attribute 'nope' missing");
        let _path = PathGuard::prepend(&dir);
        let error = eval_script(std::path::Path::new("/tmp/x.nix"), "f: f", &[]).unwrap_err();
        assert_eq!(error, "nix eval failed: error: attribute 'nope' missing");
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.6.2
    #[test]
    fn t_metadata_6_2_a_missing_nix_binary_surfaces_failed_to() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("no-nix");
        let _path = PathGuard::only(&dir);
        let error = eval_script(std::path::Path::new("/tmp/x.nix"), "f: f", &[]).unwrap_err();
        assert!(error.starts_with("failed to run nix: "), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.6.3
    #[test]
    fn t_metadata_6_3_output_that_is_not_utf_8_is() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("bad-utf8");
        write_script(&dir, "nix", "#!/bin/sh\nprintf '\\377\\376'\n");
        let _path = PathGuard::prepend(&dir);
        let error = eval_script(std::path::Path::new("/tmp/x.nix"), "f: f", &[]).unwrap_err();
        assert!(error.starts_with("nix output was not utf8: "), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.7.1
    #[test]
    fn t_metadata_7_1_the_registry_extractor_reads_dux_plugin_registry() {
        let extractor = include_str!("nix/dms-plugins-to-json.nix");
        let dux = extractor.find("\"dux-plugin-registry\"").unwrap();
        let legacy = extractor.find("\"dms-plugin-registry\"").unwrap();
        let plugins = extractor.find("\"dms-plugins\"").unwrap();
        assert!(dux < legacy && legacy < plugins);
    }

    // INVENTORY: metadata.7.2
    #[test]
    fn t_metadata_7_2_the_legacy_dms_plugin_registry_and_dms() {
        let extractor = include_str!("nix/dms-plugins-to-json.nix");
        assert!(extractor.contains("\"dms-plugin-registry\""));
        assert!(extractor.contains("\"dms-plugins\""));
        assert!(extractor.contains("if found == [] then null else builtins.head found"));
    }

    // INVENTORY: metadata.7.3
    #[test]
    fn t_metadata_7_3_each_plugin_carries_its_id_and_optional() {
        let payload: PluginsPayload = serde_json::from_str(
            r#"{"plugins":[{"id":"bar","name":"Bar","description":"d","category":"c",
                "repo":"r","settings":"Settings.qml"},{"id":"bare"}]}"#,
        )
        .unwrap();
        assert_eq!(payload.plugins[0].id, "bar");
        assert_eq!(payload.plugins[0].name.as_deref(), Some("Bar"));
        assert_eq!(payload.plugins[0].settings.as_deref(), Some("Settings.qml"));
        assert_eq!(payload.plugins[1].id, "bare");
        assert!(payload.plugins[1].name.is_none());
    }

    // INVENTORY: metadata.7.4
    #[test]
    fn t_metadata_7_4_a_flake_with_no_shell_input_yields() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("no-shell");
        nix_stub(&dir, r#"{"plugins":[]}"#);
        let _path = PathGuard::prepend(&dir);
        assert!(dms_plugins("/flake").unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.8.1
    #[test]
    fn t_metadata_8_1_the_wallpaper_set_parses_directory_selected_default() {
        let set: WallpaperSet = serde_json::from_str(
            r#"{"directory":"/walls","selected":"a.png","default":"d.png",
                "storePath":"/nix/store/x","drvPath":"/nix/store/x.drv",
                "presets":[{"name":"p","label":"P","path":"/p.png"}],
                "user":[{"name":"u","label":"U","path":"/u.png"}]}"#,
        )
        .unwrap();
        assert_eq!(set.directory, "/walls");
        assert_eq!(set.selected, "a.png");
        assert_eq!(set.default_path, "d.png");
        assert_eq!(set.store_path, "/nix/store/x");
        assert_eq!(set.drv_path, "/nix/store/x.drv");
        assert_eq!(set.presets[0].name, "p");
        assert_eq!(set.user[0].name, "u");
    }

    // INVENTORY: metadata.8.2
    #[test]
    fn t_metadata_8_2_a_store_path_that_already_exists_is() {
        assert_eq!(realize_wallpapers("/tmp", ""), None);
        assert_eq!(realize_wallpapers("/tmp", "/nix/store/x.drv"), None);
    }

    // INVENTORY: metadata.8.3
    #[test]
    fn t_metadata_8_3_an_empty_output_path_or_drv_path() {
        assert_eq!(realize_wallpapers("", ""), None);
        assert_eq!(realize_wallpapers("", "/nix/store/x.drv"), None);
        assert_eq!(realize_wallpapers("/nix/store/missing-nsg", ""), None);
    }

    // INVENTORY: metadata.8.4
    #[test]
    fn t_metadata_8_4_a_failing_nix_store_realise_is_ignored() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("nix-store");
        write_script(&dir, "nix-store", "#!/bin/sh\necho boom >&2\nexit 1\n");
        let _path = PathGuard::prepend(&dir);
        let warning =
            realize_wallpapers("/nix/store/missing-nsg-wall", "/nix/store/x.drv").unwrap();
        assert!(warning.contains("could not be built"), "{warning}");
        assert!(warning.contains("boom"), "{warning}");
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.8.5
    #[test]
    fn t_metadata_8_5_a_raw_fallback_set_leaves_the_generated() {
        let set: WallpaperSet = serde_json::from_str("{}").unwrap();
        assert!(set.directory.is_empty());
        assert!(set.store_path.is_empty());
        assert!(set.drv_path.is_empty());
        assert!(set.presets.is_empty());
        assert!(set.user.is_empty());
        assert!(set.warning.is_empty());
    }

    // INVENTORY: metadata.9.1
    #[test]
    fn t_metadata_9_1_the_plugin_settings_extractor_returns_the_settings() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("settings");
        nix_stub(
            &dir,
            r#"{"id":"p","settings":"Item { settingKey: \"x\" }"}"#,
        );
        let _path = PathGuard::prepend(&dir);
        let qml = dms_plugin_settings("/flake", "p").unwrap().unwrap();
        assert!(qml.contains("settingKey"));
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.9.2
    #[test]
    fn t_metadata_9_2_a_plugin_without_a_settings_file_returns() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("no-settings");
        nix_stub(&dir, r#"{"id":"p"}"#);
        let _path = PathGuard::prepend(&dir);
        assert!(dms_plugin_settings("/flake", "p").unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    // INVENTORY: metadata.9.4
    #[test]
    fn t_metadata_9_4_a_parse_failure_is_reported_rather_than() {
        let _lock = crate::TEST_PATH_LOCK.lock().unwrap();
        let dir = stub_dir("bad-settings");
        nix_stub(&dir, "not json");
        let _path = PathGuard::prepend(&dir);
        let error = dms_plugin_settings("/flake", "p").unwrap_err();
        assert!(error.starts_with("cannot parse nix output"), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
