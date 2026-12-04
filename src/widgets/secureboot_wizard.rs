//! Guided Secure Boot setup. The dialog always derives the next stage from live
//! state, so it can be reopened after a reboot or a firmware change.

use adw::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::context::BuildContext;
use super::secureboot::{badge, StatusView};
use crate::model::Record;
use crate::secureboot::{self, KeyAction, SecureBootState, SetupOptions, SetupStage};

const STAGES: [SetupStage; 8] = [
    SetupStage::Keys,
    SetupStage::Config,
    SetupStage::Rebuild,
    SetupStage::ClearKeys,
    SetupStage::Enroll,
    SetupStage::EnableSecureBoot,
    SetupStage::Verify,
    SetupStage::Done,
];

fn key_action(index: u32) -> KeyAction {
    match index {
        1 => KeyAction::Create,
        2 => KeyAction::Migrate,
        _ => KeyAction::Keep,
    }
}

fn stage_position(stage: SetupStage) -> usize {
    STAGES.iter().position(|item| *item == stage).unwrap_or(0)
}

pub(crate) fn wizard_stage(state: &SecureBootState, configured: bool) -> SetupStage {
    secureboot::stage(state, configured)
}

fn enrollment_allowed(state: &SecureBootState) -> bool {
    state.in_setup_mode()
}

pub(crate) fn next_label(stage: SetupStage, options: &SetupOptions) -> &'static str {
    match stage {
        SetupStage::NotUefi => "UEFI required",
        SetupStage::Keys => options.key_action.label(),
        SetupStage::Config => "Write configuration",
        SetupStage::Rebuild => "Rebuild now",
        SetupStage::ClearKeys | SetupStage::EnableSecureBoot => "Reboot to firmware",
        SetupStage::Enroll => "Enroll keys",
        SetupStage::Verify => "Rebuild and re-check",
        SetupStage::Done => "Close",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepairAction {
    NotUefi,
    NoBundle,
    AlreadyActive,
    Reenroll,
    FirmwareInstructions,
}

pub(crate) fn repair_action(state: &SecureBootState) -> RepairAction {
    if !state.efi {
        return RepairAction::NotUefi;
    }
    if !state.keys_present {
        return RepairAction::NoBundle;
    }
    if state.secure_boot_enabled() {
        return RepairAction::AlreadyActive;
    }
    if state.in_setup_mode() {
        RepairAction::Reenroll
    } else {
        RepairAction::FirmwareInstructions
    }
}

pub(crate) fn open(
    parent: Option<&gtk::Window>,
    record: Record,
    ctx: &BuildContext,
    configured: bool,
    on_done: Rc<dyn Fn()>,
) {
    let dialog = gtk::Dialog::builder()
        .title("Secure Boot setup")
        .modal(true)
        .default_width(760)
        .default_height(780)
        .build();
    if let Some(parent) = parent {
        dialog.set_transient_for(Some(parent));
    }
    dialog.add_button("Close", gtk::ResponseType::Close);

    let scrolled = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    scrolled.set_child(Some(&content));
    dialog.content_area().append(&scrolled);

    let stage_title = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-2"])
        .label("Checking state...")
        .build();
    content.append(&stage_title);
    let stage_detail = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    content.append(&stage_detail);

    let checklist = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let mut stage_rows: Vec<(SetupStage, gtk::Image, gtk::Label)> = Vec::new();
    for stage in STAGES {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let icon = gtk::Image::from_icon_name("radio-symbolic");
        icon.set_pixel_size(16);
        let label = gtk::Label::builder()
            .label(stage.title())
            .xalign(0.0)
            .css_classes(["caption"])
            .build();
        row.append(&icon);
        row.append(&label);
        checklist.append(&row);
        stage_rows.push((stage, icon, label));
    }
    content.append(&checklist);

    let status = StatusView::new();

    let options_group = adw::PreferencesGroup::new();
    options_group.set_title("Setup options");

    let key_drop = gtk::DropDown::from_strings(&[
        KeyAction::Keep.label(),
        KeyAction::Create.label(),
        KeyAction::Migrate.label(),
    ]);
    key_drop.set_selected(0);
    let key_row = adw::ActionRow::new();
    key_row.set_title("Keys");
    key_row.set_subtitle("Existing keys are never overwritten");
    key_drop.set_valign(gtk::Align::Center);
    key_row.add_suffix(&key_drop);
    options_group.add(&key_row);

    let microsoft = adw::SwitchRow::new();
    microsoft.set_title("Include Microsoft keys");
    microsoft.set_subtitle("Keeps Windows and vendor option ROMs bootable");
    microsoft.set_active(true);
    options_group.add(&microsoft);

    let firmware_builtin = adw::SwitchRow::new();
    firmware_builtin.set_title("Include firmware built-in keys");
    firmware_builtin.set_subtitle("Framework and other vendors that need their own certificates");
    options_group.add(&firmware_builtin);

    content.append(&options_group);

    let log = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .selectable(true)
        .css_classes(["caption"])
        .build();
    content.append(&log);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let refresh_btn = gtk::Button::with_label("Refresh");
    let apply_btn = gtk::Button::with_label("Write configuration");
    let reboot_btn = gtk::Button::with_label("Reboot now");
    let next_btn = gtk::Button::with_label("Next step");
    next_btn.add_css_class("suggested-action");
    buttons.append(&refresh_btn);
    buttons.append(&apply_btn);
    buttons.append(&reboot_btn);
    buttons.append(&next_btn);
    content.append(&buttons);

    content.append(&status.group);

    let state: Rc<RefCell<Option<SecureBootState>>> = Rc::new(RefCell::new(None));
    let configured = Rc::new(Cell::new(configured));
    let written = Rc::new(Cell::new(false));

    let options_for: Rc<dyn Fn() -> SetupOptions> = {
        let key_drop = key_drop.clone();
        let microsoft = microsoft.clone();
        let firmware_builtin = firmware_builtin.clone();
        Rc::new(move || SetupOptions {
            key_action: key_action(key_drop.selected()),
            include_microsoft: microsoft.is_active(),
            include_firmware_builtin: firmware_builtin.is_active(),
        })
    };

    let update_ui: Rc<dyn Fn()> = {
        let state = state.clone();
        let configured = configured.clone();
        let stage_title = stage_title.clone();
        let stage_detail = stage_detail.clone();
        let stage_rows = stage_rows.clone();
        let key_drop = key_drop.clone();
        let apply_btn = apply_btn.clone();
        let reboot_btn = reboot_btn.clone();
        let next_btn = next_btn.clone();
        let log = log.clone();
        let options_for = options_for.clone();
        Rc::new(move || {
            let Some(state) = state.borrow().clone() else {
                return;
            };
            if !state.keys_present && key_action(key_drop.selected()) == KeyAction::Keep {
                key_drop.set_selected(1);
            }
            if state.keys_present && key_action(key_drop.selected()) == KeyAction::Create {
                key_drop.set_selected(0);
            }

            let current = wizard_stage(&state, configured.get());
            stage_title.set_text(current.title());
            stage_detail.set_text(current.detail());
            let position = stage_position(current);
            for (stage, icon, label) in &stage_rows {
                let index = stage_position(*stage);
                if *stage == current {
                    icon.set_icon_name(Some("go-next-symbolic"));
                    label.add_css_class("accent");
                } else {
                    label.remove_css_class("accent");
                    if index < position {
                        icon.set_icon_name(Some("emblem-ok-symbolic"));
                    } else {
                        icon.set_icon_name(Some("radio-symbolic"));
                    }
                }
            }

            let options = options_for();
            let label = next_label(current, &options);
            next_btn.set_label(label);
            next_btn.set_visible(current != SetupStage::Done);
            next_btn.set_sensitive(current != SetupStage::NotUefi);
            apply_btn.set_visible(current != SetupStage::Config && current != SetupStage::Done);
            reboot_btn.set_visible(current == SetupStage::Rebuild);
            log.set_text(&format!(
                "{} · {}",
                badge(&state, configured.get()),
                stage_detail.text()
            ));
            if let Some(error) = options.validation_error(&state) {
                log.set_text(&error);
            }
        })
    };

    let refresh: Rc<dyn Fn()> = {
        let hook = ctx.secureboot_status.clone();
        let state = state.clone();
        let status = status.clone();
        let update_ui = update_ui.clone();
        let configured = configured.clone();
        let log = log.clone();
        Rc::new(move || {
            let Some(hook) = hook.clone() else {
                log.set_text("Secure Boot support is not available");
                return;
            };
            status.set_checking();
            let state = state.clone();
            let status = status.clone();
            let update_ui = update_ui.clone();
            let configured = configured.clone();
            let log = log.clone();
            hook(
                true,
                Box::new(move |result| {
                    status.update(&result, configured.get());
                    match result {
                        Ok(value) => {
                            *state.borrow_mut() = Some(value);
                        }
                        Err(error) => log.set_text(&error),
                    }
                    update_ui();
                }),
            );
        })
    };

    let write: Rc<dyn Fn()> = {
        let ctx = ctx.clone();
        let record = record.clone();
        let options_for = options_for.clone();
        let configured = configured.clone();
        let log = log.clone();
        let refresh = refresh.clone();
        let on_done = on_done.clone();
        let written = written.clone();
        let apply_btn = apply_btn.clone();
        Rc::new(move || {
            if written.get() {
                log.set_text("Configuration already written. Reopen the dialog to change it.");
                return;
            }
            let options = options_for();
            let Some(write) = ctx.secureboot_write.clone() else {
                log.set_text("Cannot write the configuration");
                return;
            };
            match write(record.clone(), options) {
                Ok(summary) => {
                    configured.set(true);
                    written.set(true);
                    apply_btn.set_sensitive(false);
                    log.set_text(&summary);
                    refresh();
                    on_done();
                }
                Err(error) => log.set_text(&error),
            }
        })
    };

    {
        let refresh = refresh.clone();
        refresh_btn.connect_clicked(move |_| refresh());
    }
    {
        let write = write.clone();
        apply_btn.connect_clicked(move |_| write());
    }
    {
        let ctx = ctx.clone();
        let log = log.clone();
        let on_done = on_done.clone();
        let dialog = dialog.clone();
        reboot_btn.connect_clicked(move |_| confirm_reboot(&dialog, &ctx, &log, &on_done));
    }
    {
        let ctx = ctx.clone();
        let state = state.clone();
        let configured = configured.clone();
        let options_for = options_for.clone();
        let log = log.clone();
        let refresh = refresh.clone();
        let write = write.clone();
        let on_done = on_done.clone();
        let dialog = dialog.clone();
        next_btn.connect_clicked(move |_| {
            let Some(current) = state.borrow().clone() else {
                return;
            };
            let options = options_for();
            if let Some(error) = options.validation_error(&current) {
                log.set_text(&error);
                return;
            }
            match wizard_stage(&current, configured.get()) {
                SetupStage::Keys => {
                    let commands = secureboot::setup_commands(&options, &current);
                    run_commands(&ctx, &commands, &log, &on_done);
                }
                SetupStage::Config => write(),
                SetupStage::Rebuild => {
                    if let Some(rebuild) = &ctx.secureboot_rebuild {
                        rebuild();
                        log.set_text(
                            "Rebuild started in the terminal. Use Reboot now when it finishes.",
                        );
                        on_done();
                    } else {
                        log.set_text("No rebuild command is configured");
                    }
                }
                SetupStage::ClearKeys | SetupStage::EnableSecureBoot => {
                    let stage = wizard_stage(&current, configured.get());
                    let log = log.clone();
                    let on_done = on_done.clone();
                    open_firmware_instructions(&dialog, &ctx, stage, &log, &on_done);
                }
                SetupStage::Enroll => {
                    if !enrollment_allowed(&current) {
                        log.set_text(
                            "The firmware is not in Setup Mode. Reboot into firmware and reset it before enrolling.",
                        );
                        return;
                    }
                    let commands = match secureboot::enrollment_marker_command() {
                        Ok(marker) => {
                            let enroll =
                                secureboot::setup_commands(&options, &current).join(" && ");
                            vec![format!("{enroll} && {marker}")]
                        }
                        Err(error) => {
                            log.set_text(&error);
                            return;
                        }
                    };
                    run_commands(&ctx, &commands, &log, &on_done);
                }
                SetupStage::Verify => {
                    if let Some(rebuild) = &ctx.secureboot_rebuild {
                        rebuild();
                        log.set_text("Rebuild started in the terminal. Refresh when it finishes.");
                        on_done();
                    } else {
                        refresh();
                    }
                }
                SetupStage::Done => {
                    dialog.response(gtk::ResponseType::Close);
                }
                SetupStage::NotUefi => {}
            }
        });
    }

    dialog.connect_response(|dialog, _| dialog.close());
    refresh();
    dialog.present();
}

fn confirm_reboot(
    parent: &gtk::Dialog,
    ctx: &BuildContext,
    log: &gtk::Label,
    on_done: &Rc<dyn Fn()>,
) {
    let dialog = adw::MessageDialog::builder()
        .transient_for(parent)
        .modal(true)
        .heading("Reboot to activate the new generation")
        .body(
            "The rebuild uses nixos-rebuild boot, so the Lanzaboote generation is only \
             active after a reboot.",
        )
        .build();
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("reboot", "Reboot");
    dialog.set_response_appearance("reboot", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let ctx = ctx.clone();
    let log = log.clone();
    let on_done = on_done.clone();
    dialog.connect_response(None, move |dialog, response| {
        if response == "reboot" {
            let commands = vec!["systemctl reboot".to_string()];
            run_commands(&ctx, &commands, &log, &on_done);
        }
        dialog.close();
    });
    dialog.present();
}

pub(crate) fn open_repair(
    parent: Option<&gtk::Window>,
    state: SecureBootState,
    ctx: &BuildContext,
    on_done: Rc<dyn Fn()>,
) {
    match repair_action(&state) {
        RepairAction::NotUefi => {
            show_message(
                parent,
                "UEFI required",
                "Secure Boot repair needs a UEFI boot.",
            );
            return;
        }
        RepairAction::NoBundle => {
            show_message(
                parent,
                "No key bundle",
                "There is no key bundle in /var/lib/sbctl. Run Set up Secure Boot first.",
            );
            return;
        }
        RepairAction::AlreadyActive => {
            show_message(
                parent,
                "Secure Boot is already active",
                "Disable Secure Boot in firmware before repairing the keys.",
            );
            return;
        }
        RepairAction::Reenroll | RepairAction::FirmwareInstructions => {}
    }

    let parent_owned = parent.map(|window| window.clone());
    if state.in_setup_mode() {
        let dialog = adw::MessageDialog::builder()
            .modal(true)
            .heading("Re-enroll Secure Boot keys")
            .body(
                "The firmware is in Setup Mode. Re-enroll the current /var/lib/sbctl bundle, \
                 including the Microsoft certificates for Windows. Confirm the BitLocker recovery \
                 key in Windows first.",
            )
            .build();
        if let Some(parent) = parent {
            dialog.set_transient_for(Some(parent));
        }
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("repair", "Re-enroll keys");
        dialog.set_response_appearance("repair", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let ctx = ctx.clone();
        let on_done = on_done.clone();
        let parent = parent_owned.clone();
        dialog.connect_response(None, move |dialog, response| {
            if response == "repair" {
                let marker = match secureboot::enrollment_marker_command() {
                    Ok(marker) => marker,
                    Err(error) => {
                        show_message(parent.as_ref(), "Cannot record enrollment", &error);
                        dialog.close();
                        return;
                    }
                };
                let commands = vec![format!("sbctl enroll-keys --microsoft && {marker}")];
                let log = gtk::Label::new(None);
                run_commands(&ctx, &commands, &log, &on_done);
            }
            dialog.close();
        });
        dialog.present();
        return;
    }

    let dialog = adw::MessageDialog::builder()
        .modal(true)
        .heading("Firmware is not in Setup Mode")
        .body(
            "The firmware still holds a different key bundle. Enter firmware settings, open \
             Security > Secure Boot > Key Management, and select Reset to Setup Mode or delete \
             the Platform Key. Do not select Clear All Secure Boot Keys if a reset option exists; \
             it can drop the Forbidden Signature Database. Save and exit, boot back into NixOS, \
             then run Repair Secure Boot keys again.",
        )
        .build();
    if let Some(parent) = parent {
        dialog.set_transient_for(Some(parent));
    }
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("reboot", "Reboot to firmware");
    dialog.set_response_appearance("reboot", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let ctx = ctx.clone();
    let on_done = on_done.clone();
    dialog.connect_response(None, move |dialog, response| {
        if response == "reboot" {
            let commands = vec!["systemctl reboot --firmware-setup".to_string()];
            let log = gtk::Label::new(None);
            run_commands(&ctx, &commands, &log, &on_done);
        }
        dialog.close();
    });
    dialog.present();
}

fn show_message(parent: Option<&gtk::Window>, heading: &str, body: &str) {
    let dialog = adw::MessageDialog::builder()
        .modal(true)
        .heading(heading)
        .body(body)
        .build();
    if let Some(parent) = parent {
        dialog.set_transient_for(Some(parent));
    }
    dialog.add_response("close", "Close");
    dialog.set_close_response("close");
    dialog.connect_response(None, |dialog, _| dialog.close());
    dialog.present();
}

fn open_firmware_instructions(
    parent: &gtk::Dialog,
    ctx: &BuildContext,
    stage: SetupStage,
    log: &gtk::Label,
    on_done: &Rc<dyn Fn()>,
) {
    let (heading, body) = match stage {
        SetupStage::ClearKeys => (
            "Clear Secure Boot keys in firmware",
            "The firmware still holds a different key bundle. Enter firmware settings, open \
             Security > Secure Boot > Key Management, and select Reset to Setup Mode or delete \
             the Platform Key. Do not select Clear All Secure Boot Keys if a reset option exists; \
             it can drop the Forbidden Signature Database. Save and exit, then boot back into \
             NixOS.",
        ),
        SetupStage::EnableSecureBoot => (
            "Enable Secure Boot in firmware",
            "The keys are enrolled. Enter firmware settings, open Security > Secure Boot, and \
             enable Secure Boot. Do not reset to Setup Mode; that clears the enrolled keys. Save \
             and exit.",
        ),
        _ => return,
    };
    let dialog = adw::MessageDialog::builder()
        .transient_for(parent)
        .modal(true)
        .heading(heading)
        .body(body)
        .build();
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("reboot", "Reboot to firmware");
    dialog.set_response_appearance("reboot", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let ctx = ctx.clone();
    let log = log.clone();
    let on_done = on_done.clone();
    dialog.connect_response(None, move |dialog, response| {
        if response == "reboot" {
            let commands = vec!["systemctl reboot --firmware-setup".to_string()];
            run_commands(&ctx, &commands, &log, &on_done);
        }
        dialog.close();
    });
    dialog.present();
}

fn run_commands(ctx: &BuildContext, commands: &[String], log: &gtk::Label, on_done: &Rc<dyn Fn()>) {
    if commands.is_empty() {
        log.set_text("There is no privileged action left for this step");
        return;
    }
    let Some(run) = ctx.secureboot_run.clone() else {
        log.set_text("Cannot run privileged commands");
        return;
    };
    match run(commands) {
        Ok(()) => {
            log.set_text(
                "Command started in the terminal. Refresh when it finishes, or reboot if the flow asks for it.",
            );
            on_done();
        }
        Err(error) => log.set_text(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secureboot::FirmwareMode;

    fn base() -> SecureBootState {
        SecureBootState {
            efi: true,
            key_bundle: "/var/lib/sbctl".to_string(),
            ..SecureBootState::default()
        }
    }

    fn staged(keys: bool, lanzaboote: bool, mode: FirmwareMode) -> SecureBootState {
        SecureBootState {
            keys_present: keys,
            lanzaboote_active: lanzaboote,
            firmware_mode: mode,
            ..base()
        }
    }

    #[test]
    // INVENTORY: secureboot.5.1
    fn the_setup_dialog_opens_at_the_stage_derived_from_live_state() {
        let mut machine = base();
        assert_eq!(wizard_stage(&machine, false), SetupStage::Keys);
        machine.keys_present = true;
        assert_eq!(wizard_stage(&machine, false), SetupStage::Config);
        machine.lanzaboote_active = true;
        assert_eq!(wizard_stage(&machine, true), SetupStage::ClearKeys);
    }

    #[test]
    // INVENTORY: secureboot.5.2
    fn enrollment_is_not_offered_unless_the_firmware_reports_setup_mode() {
        let user = staged(true, true, FirmwareMode::User);
        assert!(!enrollment_allowed(&user));
        assert_eq!(wizard_stage(&user, true), SetupStage::Done);

        let mut setup = staged(true, true, FirmwareMode::Setup);
        setup.setup_mode_enabled = Some(true);
        assert!(enrollment_allowed(&setup));
        assert_eq!(wizard_stage(&setup, true), SetupStage::Enroll);
    }

    #[test]
    // INVENTORY: secureboot.5.3
    fn a_user_mode_firmware_with_foreign_keys_offers_only_the_firmware_reset_step() {
        let mut machine = staged(true, true, FirmwareMode::Disabled);
        machine.keys_enrolled = Some(false);
        assert_eq!(wizard_stage(&machine, true), SetupStage::ClearKeys);
        assert_eq!(
            next_label(SetupStage::ClearKeys, &SetupOptions::default()),
            "Reboot to firmware"
        );
        assert_eq!(repair_action(&machine), RepairAction::FirmwareInstructions);
    }

    #[test]
    // INVENTORY: secureboot.5.4
    fn after_enrollment_the_flow_offers_enabling_secure_boot_not_a_key_reset() {
        let mut machine = staged(true, true, FirmwareMode::Disabled);
        machine.keys_enrolled = Some(true);
        assert_eq!(wizard_stage(&machine, true), SetupStage::EnableSecureBoot);
        assert_eq!(
            next_label(SetupStage::EnableSecureBoot, &SetupOptions::default()),
            "Reboot to firmware"
        );
        assert_eq!(repair_action(&machine), RepairAction::FirmwareInstructions);
    }

    #[test]
    // INVENTORY: secureboot.5.5
    fn verification_is_offered_when_secure_boot_is_enforced_and_unsigned_files_exist() {
        let mut machine = staged(true, true, FirmwareMode::User);
        machine.keys_enrolled = Some(true);
        machine.unsigned_files = 2;
        assert_eq!(wizard_stage(&machine, true), SetupStage::Verify);
        assert_eq!(
            next_label(SetupStage::Verify, &SetupOptions::default()),
            "Rebuild and re-check"
        );
        machine.unsigned_files = 0;
        assert_eq!(wizard_stage(&machine, true), SetupStage::Done);
    }

    #[test]
    // INVENTORY: secureboot.5.6
    fn the_done_stage_appears_when_boot_files_are_signed_and_enforcement_is_on() {
        let mut machine = staged(true, true, FirmwareMode::User);
        machine.keys_enrolled = Some(true);
        machine.signed_files = 3;
        machine.unsigned_files = 0;
        assert_eq!(wizard_stage(&machine, true), SetupStage::Done);
        assert_eq!(
            next_label(SetupStage::Done, &SetupOptions::default()),
            "Close"
        );
    }

    #[test]
    // INVENTORY: secureboot.5.7
    fn repair_re_enrolls_in_setup_mode_and_otherwise_shows_the_firmware_instructions() {
        let mut machine = base();
        machine.efi = false;
        assert_eq!(repair_action(&machine), RepairAction::NotUefi);

        let mut machine = base();
        assert_eq!(repair_action(&machine), RepairAction::NoBundle);

        let mut machine = base();
        machine.keys_present = true;
        machine.firmware_mode = FirmwareMode::User;
        assert_eq!(repair_action(&machine), RepairAction::AlreadyActive);

        let mut machine = base();
        machine.keys_present = true;
        machine.setup_mode_enabled = Some(true);
        assert_eq!(repair_action(&machine), RepairAction::Reenroll);

        let mut machine = base();
        machine.keys_present = true;
        machine.setup_mode_enabled = Some(false);
        assert_eq!(repair_action(&machine), RepairAction::FirmwareInstructions);
    }
}
