//! A small app-driven spinner. GTK's own `GtkSpinner` renders an animated SVG
//! that only advances while its paintable holds a live frame clock, so on some
//! GTK builds it renders the normal icon and stays still. The busy indicators
//! draw an arc and advance it from a GLib timeout instead, which only needs the
//! main loop.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;

const FRAME: Duration = Duration::from_millis(50);
const STEP: f64 = 0.28;
const SWEEP: f64 = 1.6 * std::f64::consts::PI;

/// Build a rotating arc. `white` forces the colour used over the dark scrim.
pub(super) fn ring(size: i32, white: bool) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);

    let angle = Rc::new(Cell::new(0.0_f64));

    area.set_draw_func({
        let angle = angle.clone();
        move |area, cr, width, height| {
            let radius = (width.min(height) as f64 / 2.0) - 2.0;

            if radius <= 0.0 {
                return;
            }

            let color = area.color();
            let (red, green, blue, alpha) = if white {
                (1.0, 1.0, 1.0, 1.0)
            } else {
                (
                    f64::from(color.red()),
                    f64::from(color.green()),
                    f64::from(color.blue()),
                    f64::from(color.alpha()),
                )
            };

            let start = angle.get();
            cr.set_line_width(2.0);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.set_source_rgba(red, green, blue, alpha);
            cr.arc(
                width as f64 / 2.0,
                height as f64 / 2.0,
                radius,
                start,
                start + SWEEP,
            );
            let _ = cr.stroke();
        }
    });

    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));

    area.connect_map({
        let angle = angle.clone();
        let timer = timer.clone();
        let area = area.downgrade();
        move |_| {
            if timer.borrow().is_some() {
                return;
            }

            let angle = angle.clone();
            let area = area.clone();
            let id = glib::timeout_add_local(FRAME, move || {
                let Some(area) = area.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                angle.set(angle.get() + STEP);
                area.queue_draw();
                glib::ControlFlow::Continue
            });
            *timer.borrow_mut() = Some(id);
        }
    });

    area.connect_unmap({
        let timer = timer.clone();
        move |_| {
            if let Some(id) = timer.borrow_mut().take() {
                id.remove();
            }
        }
    });

    area
}
