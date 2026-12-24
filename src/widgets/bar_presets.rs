use super::basic::build_dropdown;
use super::editor::Editor;
use super::nix::entry_text;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const PREVIEW_WIDTH: i32 = 256;
const PREVIEW_HEIGHT: i32 = 144;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BarRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
    pub(crate) radius: f64,
    pub(crate) goth: bool,
}

fn bar(x: f64, y: f64, w: f64, h: f64, radius: f64) -> BarRect {
    BarRect {
        x,
        y,
        w,
        h,
        radius,
        goth: false,
    }
}

fn goth_bar(x: f64, y: f64, w: f64, h: f64) -> BarRect {
    BarRect {
        x,
        y,
        w,
        h,
        radius: 0.02,
        goth: true,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BarPreview {
    Shapes(Vec<BarRect>),
    QuestionMark,
}

pub(crate) fn bar_preview(preset: &str) -> BarPreview {
    let key = preset.trim().trim_matches('"').to_lowercase();
    match key.as_str() {
        "default" => BarPreview::Shapes(vec![
            bar(0.0, 0.0, 0.2, 0.05, 0.0),
            bar(0.8, 0.0, 0.2, 0.05, 0.0),
            bar(0.34, 0.02, 0.32, 0.05, 0.025),
        ]),
        "taskbar" => BarPreview::Shapes(vec![bar(0.0, 0.9, 1.0, 0.1, 0.0)]),
        "status" => BarPreview::Shapes(vec![bar(0.0, 0.0, 1.0, 0.05, 0.0)]),
        "sidebar-left" => BarPreview::Shapes(vec![bar(0.0, 0.0, 0.1, 1.0, 0.0)]),
        "sidebar-right" => BarPreview::Shapes(vec![bar(0.9, 0.0, 0.1, 1.0, 0.0)]),
        "caelestia" => BarPreview::Shapes(vec![
            bar(0.0, 0.0, 0.1, 1.0, 0.0),
            bar(0.1, 0.0, 0.9, 0.035, 0.0),
            bar(0.965, 0.035, 0.035, 0.93, 0.0),
            bar(0.1, 0.965, 0.9, 0.035, 0.0),
        ]),
        "goth" => BarPreview::Shapes(vec![
            goth_bar(0.0, 0.0, 0.2, 0.05),
            goth_bar(0.8, 0.0, 0.2, 0.05),
        ]),
        "simple-island" => BarPreview::Shapes(vec![bar(0.34, 0.02, 0.32, 0.05, 0.025)]),
        "simple-bar" => BarPreview::Shapes(vec![bar(0.0, 0.0, 1.0, 0.05, 0.0)]),
        "none" => BarPreview::Shapes(Vec::new()),
        "custom" => BarPreview::QuestionMark,
        _ => BarPreview::QuestionMark,
    }
}

fn set_rgba(cr: &gtk::cairo::Context, color: &gtk::gdk::RGBA, alpha: f64) {
    cr.set_source_rgba(
        color.red() as f64,
        color.green() as f64,
        color.blue() as f64,
        color.alpha() as f64 * alpha,
    );
}

fn style_color(style: &gtk::StyleContext, names: &[&str], fallback: (f32, f32, f32)) -> gtk::gdk::RGBA {
    names
        .iter()
        .find_map(|name| style.lookup_color(name))
        .unwrap_or_else(|| gtk::gdk::RGBA::new(fallback.0, fallback.1, fallback.2, 1.0))
}

fn rounded_rect(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64) {
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -pi / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, pi / 2.0);
    cr.arc(x + r, y + h - r, r, pi / 2.0, pi);
    cr.arc(x + r, y + r, r, pi, 3.0 * pi / 2.0);
    cr.close_path();
}

fn goth_path(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w).min(h).max(0.0);
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.move_to(x, y);
    cr.line_to(x + w, y);
    cr.line_to(x + w, y + h - r);
    cr.arc_negative(x + w - r, y + h - r, r, 0.0, pi / 2.0);
    cr.line_to(x + r, y + h);
    cr.arc(x + r, y + h - r, r, pi / 2.0, 0.0);
    cr.line_to(x, y);
    cr.close_path();
}

fn draw_question_mark(cr: &gtk::cairo::Context, color: &gtk::gdk::RGBA, x: f64, y: f64, w: f64, h: f64) {
    cr.save().ok();
    let size = h * 0.55;
    cr.set_font_size(size);
    set_rgba(cr, color, 0.85);
    if let Ok(extents) = cr.text_extents("?") {
        let text_x = x + (w - extents.width()) / 2.0 - extents.x_bearing();
        let text_y = y + (h - extents.height()) / 2.0 - extents.y_bearing();
        cr.move_to(text_x, text_y);
        let _ = cr.show_text("?");
    }
    cr.restore().ok();
}

fn draw_preview(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, width: f64, height: f64, preview: &BarPreview) {
    let style = area.style_context();
    let bg = style_color(&style, &["window_bg_color", "theme_bg_color"], (0.08, 0.08, 0.10));
    let fg = style_color(&style, &["window_fg_color", "theme_fg_color"], (0.92, 0.92, 0.95));
    let accent = style_color(&style, &["accent_bg_color", "theme_selected_bg_color"], (0.27, 0.45, 0.75));

    let pad = 8.0;
    let avail_w = (width - 2.0 * pad).max(1.0);
    let avail_h = (height - 2.0 * pad).max(1.0);
    let screen_w = avail_w.min(avail_h * 16.0 / 9.0);
    let screen_h = screen_w * 9.0 / 16.0;
    let screen_x = (width - screen_w) / 2.0;
    let screen_y = (height - screen_h) / 2.0;

    set_rgba(cr, &fg, 0.12);
    rounded_rect(cr, screen_x - 3.0, screen_y - 3.0, screen_w + 6.0, screen_h + 6.0, 6.0);
    cr.fill().ok();

    set_rgba(cr, &bg, 1.0);
    rounded_rect(cr, screen_x, screen_y, screen_w, screen_h, 4.0);
    cr.fill_preserve().ok();
    set_rgba(cr, &fg, 0.35);
    cr.set_line_width(1.0);
    cr.stroke().ok();

    match preview {
        BarPreview::QuestionMark => {
            draw_question_mark(cr, &fg, screen_x, screen_y, screen_w, screen_h);
        }
        BarPreview::Shapes(shapes) => {
            cr.save().ok();
            cr.rectangle(screen_x, screen_y, screen_w, screen_h);
            cr.clip();
            for shape in shapes {
                let x = screen_x + shape.x * screen_w;
                let y = screen_y + shape.y * screen_h;
                let w = shape.w * screen_w;
                let h = shape.h * screen_h;
                if w <= 0.0 || h <= 0.0 {
                    continue;
                }
                let radius = shape.radius * screen_h.max(screen_w);
                set_rgba(cr, &accent, 0.35);
                if shape.goth {
                    goth_path(cr, x, y, w, h, radius);
                } else {
                    rounded_rect(cr, x, y, w, h, radius);
                }
                cr.fill_preserve().ok();
                set_rgba(cr, &accent, 0.95);
                cr.set_line_width(1.4);
                cr.stroke().ok();
            }
            cr.restore().ok();
        }
    }
}

pub(crate) fn build_bar_presets(value_text: &str, choices: &[String]) -> Editor {
    let editor = build_dropdown(choices, value_text);
    let Editor::Dropdown {
        combo,
        choices: literals,
    } = editor
    else {
        unreachable!("build_dropdown always returns a dropdown");
    };

    let initial = literals
        .get(combo.selected() as usize)
        .map(|literal| entry_text(literal))
        .unwrap_or_else(|| entry_text(value_text));
    let preview = Rc::new(RefCell::new(bar_preview(&initial)));

    let area = gtk::DrawingArea::builder()
        .content_width(PREVIEW_WIDTH)
        .content_height(PREVIEW_HEIGHT)
        .build();
    area.set_size_request(PREVIEW_WIDTH, PREVIEW_HEIGHT);
    area.set_halign(gtk::Align::Start);
    area.set_hexpand(false);

    {
        let preview = preview.clone();
        area.set_draw_func(move |area, cr, width, height| {
            let preview = preview.borrow();
            draw_preview(area, cr, width as f64, height as f64, &preview);
        });
    }

    {
        let preview = preview.clone();
        let area = area.clone();
        let literals = literals.clone();
        combo.connect_selected_notify(move |combo| {
            let Some(literal) = literals.get(combo.selected() as usize) else {
                return;
            };
            *preview.borrow_mut() = bar_preview(&entry_text(literal));
            area.queue_draw();
        });
    }

    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.set_hexpand(true);
    root.append(&combo);
    root.append(&area);

    Editor::PreviewDropdown {
        root,
        combo,
        choices: literals,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes(preset: &str) -> Vec<BarRect> {
        match bar_preview(preset) {
            BarPreview::Shapes(shapes) => shapes,
            BarPreview::QuestionMark => panic!("{preset} is not line art"),
        }
    }

    #[test]
    fn default_preset_has_two_top_corner_bars_and_a_center_island() {
        let bars = shapes("default");
        assert_eq!(bars.len(), 3);
        assert_eq!((bars[0].x, bars[0].y, bars[0].w, bars[0].h), (0.0, 0.0, 0.2, 0.05));
        assert_eq!((bars[1].x, bars[1].y, bars[1].w, bars[1].h), (0.8, 0.0, 0.2, 0.05));
        assert_eq!((bars[2].x, bars[2].w), (0.34, 0.32));
        assert!(bars[2].radius > 0.0);
    }

    #[test]
    fn single_bar_presets_match_their_edges_and_sizes() {
        let taskbar = shapes("taskbar");
        assert_eq!(taskbar.len(), 1);
        assert_eq!((taskbar[0].x, taskbar[0].y, taskbar[0].w, taskbar[0].h), (0.0, 0.9, 1.0, 0.1));

        let status = shapes("status");
        assert_eq!(status, shapes("simple-bar"));
        assert_eq!((status[0].x, status[0].y, status[0].w, status[0].h), (0.0, 0.0, 1.0, 0.05));

        let left = shapes("sidebar-left");
        assert_eq!((left[0].x, left[0].y, left[0].w, left[0].h), (0.0, 0.0, 0.1, 1.0));

        let right = shapes("sidebar-right");
        assert_eq!((right[0].x, right[0].y, right[0].w, right[0].h), (0.9, 0.0, 0.1, 1.0));
    }

    #[test]
    fn frame_goth_island_none_and_custom_are_distinct() {
        let caelestia = shapes("caelestia");
        assert!(caelestia.iter().any(|bar| bar.w == 0.1 && bar.h == 1.0));
        assert!(caelestia.len() >= 4);

        let goth = shapes("goth");
        assert_eq!(goth.len(), 2);
        assert!(goth.iter().all(|bar| bar.goth));
        assert!(goth.iter().all(|bar| (bar.w - 0.2).abs() < 1e-9));
        assert!(goth.iter().all(|bar| (bar.h - 0.05).abs() < 1e-9));

        let island = shapes("simple-island");
        assert_eq!(island.len(), 1);
        assert_eq!(island[0].x, 0.34);

        assert!(shapes("none").is_empty());
        assert_eq!(bar_preview("custom"), BarPreview::QuestionMark);
    }
}
