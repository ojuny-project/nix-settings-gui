use std::cell::RefCell;

use gtk::prelude::*;

thread_local! {
    static ERROR_DIALOG: RefCell<Option<gtk::MessageDialog>> = const { RefCell::new(None) };
}

pub(crate) fn show(parent: Option<&gtk::Window>, message: &str) {
    let reused = ERROR_DIALOG.with(|slot| {
        let slot = slot.borrow_mut();
        let Some(dialog) = slot.as_ref().filter(|dialog| dialog.is_visible()) else {
            return false;
        };
        if dialog.text().as_ref().map(|text| text.as_str()) != Some(message) {
            dialog.set_text(Some(message));
            dialog.present();
        }
        true
    });
    if reused {
        return;
    }

    let dialog = gtk::MessageDialog::builder()
        .modal(true)
        .message_type(gtk::MessageType::Error)
        .buttons(gtk::ButtonsType::Close)
        .text(message)
        .build();
    if let Some(parent) = parent {
        dialog.set_transient_for(Some(parent));
    }
    dialog.connect_response(|dialog, _| dialog.close());
    ERROR_DIALOG.with(|slot| *slot.borrow_mut() = Some(dialog.clone()));
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current() -> Option<gtk::MessageDialog> {
        ERROR_DIALOG.with(|slot| slot.borrow().clone())
    }

    fn message(dialog: &gtk::MessageDialog) -> Option<String> {
        dialog.text().as_ref().map(|text| text.as_str().to_string())
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: gui.17.3
    fn reuses_a_visible_dialog_and_replaces_its_text() {
        if gtk::init().is_err() {
            eprintln!("skipping error dialog check: no display");
            return;
        }
        show(None, "first message");
        let first = current().expect("dialog");
        assert!(first.is_visible());
        show(None, "second message");
        let second = current().expect("dialog");
        assert_eq!(first, second);
        assert_eq!(message(&second).as_deref(), Some("second message"));
        second.close();
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: gui.17.4
    fn the_same_message_reuses_the_dialog_without_resetting_it() {
        if gtk::init().is_err() {
            eprintln!("skipping error dialog check: no display");
            return;
        }
        show(None, "same message");
        let first = current().expect("dialog");
        show(None, "same message");
        let second = current().expect("dialog");
        assert_eq!(first, second);
        assert_eq!(message(&second).as_deref(), Some("same message"));
        second.close();
    }

    #[test]
    #[ignore = "needs a display; run with `cargo test -- --ignored`"]
    // INVENTORY: gui.17.5
    fn a_response_closes_the_dialog() {
        if gtk::init().is_err() {
            eprintln!("skipping error dialog check: no display");
            return;
        }
        show(None, "closable message");
        let dialog = current().expect("dialog");
        dialog.response(gtk::ResponseType::Close);
        assert!(!dialog.is_visible());
    }
}
