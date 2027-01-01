#![allow(deprecated)]

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;

mod app;
mod apply;
mod cli;
mod config;
mod descriptors;
mod dsl;
mod edit;
mod error_dialog;
mod flake_inputs;
mod flake_lock;
mod flake_ref;
mod flake_update;
mod icon_fallback;
mod metadata;
#[allow(dead_code)]
mod model;
mod monitor_detect;
mod monitor_identify;
mod mounts;
mod nixd;
mod nixpkgs;
mod passwords;
#[cfg(feature = "ojuny-widgets")]
mod plugin_list;
#[cfg(feature = "ojuny-widgets")]
mod plugin_schema;
mod ref_suggest;
mod revision;
mod scan;
mod secureboot;
#[allow(dead_code)]
mod security_status;
#[allow(dead_code)]
mod templates;
mod timing;
#[allow(dead_code)]
mod value;

#[cfg(test)]
pub(crate) static TEST_PATH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(test)]
mod flake_contract_tests;
mod widgets;

fn main() -> glib::ExitCode {
    glib::set_application_name("nix-settings-gui");
    let args = match cli::LaunchArgs::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("nix-settings-gui: {error}");
            return glib::ExitCode::from(2);
        }
    };
    if args.help {
        println!("{}", cli::HELP);
        return glib::ExitCode::from(0);
    }
    let application = adw::Application::builder()
        .application_id(app::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    application.connect_startup(|_| {
        gtk::Window::set_default_icon_name("preferences-system");
        if let Some(display) = gtk::gdk::Display::default() {
            icon_fallback::install(&display);
        }
    });
    app::run(&application)
}
