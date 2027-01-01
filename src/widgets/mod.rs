#[cfg(feature = "ojuny-widgets")]
mod bar;
mod bar_presets;
mod basic;
#[allow(dead_code)]
pub(crate) mod category_icon;
mod context;
mod cursor_theme;
mod details;
mod dispatch;
#[cfg(feature = "ojuny-widgets")]
mod dms_catalog;
mod docker;
mod editor;
mod facter;
pub mod facter_detect;
mod fields;
mod file;
mod font;
mod grid;
pub(crate) mod grid_catalog;
mod grid_details;
mod grid_gestures;
mod grid_layout;
mod icon;
mod icon_theme;
mod keybinds;
mod layout;
#[cfg(feature = "ojuny-widgets")]
mod menu;
pub(crate) mod menu_icon;
mod module_list;
pub(crate) mod monitor_features;
mod monitor_geometry;
mod monitor_picker;
mod monitors;
mod mounts;
pub(crate) mod names;
pub(crate) mod nix;
mod popout;
mod secureboot;
mod secureboot_wizard;
mod security_status;
pub(crate) mod server_modules;
pub mod style_catalog;
mod style_choice;
mod submodule;
#[cfg(feature = "ojuny-widgets")]
mod sysmon;
mod table;
mod theme;
mod theme_catalog;
#[cfg(feature = "ojuny-widgets")]
mod tile;
#[cfg(feature = "ojuny-widgets")]
mod tile_list;
#[cfg(feature = "ojuny-widgets")]
mod tile_nix;
mod users;
mod wallpaper;
mod xcursor;

pub(crate) use basic::{build_entry, build_spin, build_switch};
pub use context::BuildContext;
#[allow(unused_imports)]
pub(crate) use context::{
    ApplyHook, ChangeHook, FileActions, HasStagedEdits, IconActions, PackageSearch,
    PasswordPromptHook, PluginRegistryHook, PluginSettingsHook, SecureBootExec, SecureBootRebuild,
    SecureBootRun, SecureBootStatus, SecureBootWrite, SecurityStatus, ServerModulesExec,
    ServerModulesReload, WallpaperActions, WallpaperRequest, WallpaperSetHook,
};
pub(crate) use details::InfoDetails;
pub use dispatch::build;
#[allow(unused_imports)]
pub(crate) use dispatch::is_package;
pub use editor::Editor;
#[allow(unused_imports)]
#[cfg(feature = "ojuny-widgets")]
pub(crate) use grid::is_dashboard_card_id;
#[allow(unused_imports)]
pub(crate) use nix::{attr_key, literal_for_widget};
pub(crate) use submodule::{build_bespoke_child, hook_notify, scan_children};
