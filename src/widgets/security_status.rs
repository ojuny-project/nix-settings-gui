//! The read-only security status card: evaluates the selected NixOS
//! configuration and shows one status row per security topic.

use adw::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use super::context::BuildContext;
use super::editor::Editor;
use crate::model::Record;
use crate::security_status::{StatusRow, StatusState};

pub(crate) const DEFAULT_TITLE: &str = "Security status";

/// Pick the PreferencesGroup title from the option label, with a stable
/// fallback when the annotation has none.
pub(crate) fn card_title(label: Option<&str>) -> &str {
    label
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or(DEFAULT_TITLE)
}

/// Icon name for a status state.
pub(crate) fn state_icon(state: StatusState) -> &'static str {
    state.icon()
}

pub(crate) fn build_security_status(record: &Record, ctx: &BuildContext) -> Editor {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
    root.set_hexpand(true);

    let group = adw::PreferencesGroup::new();
    group.set_title(card_title(record.spec.label.as_deref()));
    group.set_hexpand(true);

    let loading = adw::ActionRow::new();
    loading.set_title("Checking...");
    loading.set_subtitle("Evaluating the configuration");
    group.add(&loading);
    root.append(&group);

    let error = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .css_classes(["error"])
        .build();
    root.append(&error);

    let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::new(RefCell::new(vec![loading]));
    let update: Rc<dyn Fn(Result<Vec<StatusRow>, String>)> = {
        let group = group.clone();
        let error = error.clone();
        let rows = rows.clone();
        Rc::new(move |result| {
            for row in rows.borrow_mut().drain(..) {
                group.remove(&row);
            }
            error.set_visible(false);
            match result {
                Ok(items) => {
                    for item in items {
                        let row = adw::ActionRow::new();
                        row.set_title(&item.label);
                        row.set_subtitle(&item.status);
                        let icon = gtk::Image::from_icon_name(state_icon(item.state));
                        icon.set_pixel_size(16);
                        icon.set_valign(gtk::Align::Center);
                        row.add_prefix(&icon);
                        group.add(&row);
                        rows.borrow_mut().push(row);
                    }
                }
                Err(message) => {
                    error.set_text(&message);
                    error.set_visible(true);
                }
            }
        })
    };

    if let Some(hook) = ctx.security_status.clone() {
        let update = update.clone();
        hook(Box::new(move |result| update(result)));
    } else {
        update(Err("Security status is not available".to_string()));
    }

    Editor::SecurityStatus {
        root,
        original: record.value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::{OptionSpec, WidgetKind};
    use crate::model::Record;
    use crate::widgets::BuildContext;
    use std::cell::Cell;

    fn gtk_ready() -> bool {
        gtk::is_initialized() || gtk::init().is_ok()
    }

    #[test]
    fn title_falls_back_when_the_label_is_blank() {
        assert_eq!(card_title(Some("Security baseline")), "Security baseline");
        assert_eq!(card_title(Some("  ")), DEFAULT_TITLE);
        assert_eq!(card_title(None), DEFAULT_TITLE);
    }

    #[test]
    fn state_icons_follow_the_state() {
        assert_eq!(state_icon(StatusState::Ok), "emblem-ok-symbolic");
        assert_eq!(state_icon(StatusState::Warn), "dialog-warning-symbolic");
        assert_eq!(state_icon(StatusState::Neutral), "dialog-information-symbolic");
        assert_eq!(state_icon(StatusState::Unknown), "dialog-information-symbolic");
    }

    #[test]
    fn read_only_editor_keeps_the_original_value_and_emits_no_edits() {
        if !gtk_ready() {
            return;
        }
        let record = Record {
            value: "\"\"".to_string(),
            file: "/tmp/security.nix".to_string(),
            segments: vec![
                "ojuny".to_string(),
                "security".to_string(),
                "status".to_string(),
            ],
            spec: OptionSpec {
                widget: Some(WidgetKind::SecurityStatus),
                label: Some("Security status".to_string()),
                ..OptionSpec::default()
            },
            ..Record::default()
        };
        let editor = build_security_status(&record, &BuildContext::default());
        assert!(matches!(editor, Editor::SecurityStatus { .. }));
        assert_eq!(editor.to_nix(), "\"\"");
        assert!(editor.unchanged(&record.value));
        assert!(editor.unchanged("true"));
        assert!(editor.edits(&record).is_empty());

        let called = Rc::new(Cell::new(false));
        let flag = called.clone();
        let update: Rc<dyn Fn()> = Rc::new(move || flag.set(true));
        editor.connect_changed(&update);
        assert!(!called.get());
    }
}
