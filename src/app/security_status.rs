//! Security status integration: evaluate the selected configuration on a
//! worker thread and deliver the rows to the read-only status card.

use std::rc::Rc;

use crate::metadata::Target;
use crate::widgets;

use super::state::{App, Msg};

pub(super) fn status_hook(app: &Rc<App>) -> widgets::SecurityStatus {
    let app = app.clone();
    Rc::new(move |done| {
        app.security_status_pending.borrow_mut().push(done);
        if app.security_status_loading.replace(true) {
            return;
        }
        let base = app.base.borrow().clone();
        let target = {
            let raw = app.target.borrow().clone();
            match Target::parse(&raw) {
                Some(target) => target.wallpaper_arg(&app.current_host.borrow()),
                None => raw,
            }
        };
        let tx = app.tx.clone();
        std::thread::spawn(move || {
            let started = crate::timing::start();
            let result = crate::metadata::security_status(&base, &target);
            crate::timing::report("security_status", started);
            let _ = tx.send_blocking(Msg::SecurityStatus(result));
        });
    })
}
