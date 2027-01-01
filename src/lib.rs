//! Reusable engine for comment-driven Nix settings applications.
//!
//! This library exposes the scanner, model, metadata, flake input, and edit
//! layers. The GTK application shell stays in the binary target.

// GTK 4.10 deprecated the dialog and style-context APIs this shell still uses.
// The binary target already allows them; keep the library target consistent so
// the deprecation noise does not hide real warnings.
#![allow(deprecated)]

pub mod apply;
pub mod config;
pub mod descriptors;
pub mod dsl;
pub mod edit;
pub mod error_dialog;
pub mod flake_inputs;
pub mod flake_lock;
pub mod flake_ref;
pub mod flake_update;
pub mod headless;
pub mod icon_fallback;
pub mod metadata;
mod monitor_identify;
pub mod model;
pub mod monitor_detect;
pub mod mounts;
pub mod nixd;
pub mod nixpkgs;
#[cfg(feature = "ojuny-widgets")]
pub mod plugin_list;
#[cfg(feature = "ojuny-widgets")]
pub mod plugin_schema;
pub mod ref_suggest;
pub mod revision;
pub mod scan;
pub mod secureboot;
pub mod security_status;
pub mod templates;
pub mod timing;
pub mod value;

#[cfg(test)]
pub(crate) static TEST_PATH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(test)]
mod flake_contract_tests;
pub mod widgets;
