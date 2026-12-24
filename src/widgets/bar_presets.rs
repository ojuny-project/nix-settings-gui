use super::basic::build_dropdown;
use super::editor::Editor;
use super::nix::entry_text;
use gtk::prelude::*;
use std::cell::RefCell;
use std::f64::consts::PI;
use std::rc::Rc;

const PREVIEW_WIDTH: i32 = 256;
const PREVIEW_HEIGHT: i32 = 144;
const ISLAND_WIDTH: f64 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RoundRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
    pub(crate) tl: f64,
    pub(crate) tr: f64,
    pub(crate) br: f64,
    pub(crate) bl: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameShape {
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) right: f64,
    pub(crate) bottom: f64,
    pub(crate) inner_radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BarShape {
    Rect(RoundRect),
    Goth {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        mirror: bool,
        radius: f64,
    },
    Frame(FrameShape),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BarPreview {
    Shapes(Vec<BarShape>),
    QuestionMark,
}

fn rounded(x: f64, y: f64, w: f64, h: f64, radius: f64) -> BarShape {
    BarShape::Rect(RoundRect {
        x,
        y,
        w,
        h,
        tl: radius,
        tr: radius,
        br: radius,
        bl: radius,
    })
}

fn square(x: f64, y: f64, w: f64, h: f64) -> BarShape {
    rounded(x, y, w, h, 0.0)
}

fn status_bar(y: f64, h: f64) -> BarShape {
    BarShape::Rect(RoundRect {
        x: 0.0,
        y,
        w: 1.0,
        h,
        tl: 0.0,
        tr: 0.0,
        br: h * 0.5,
        bl: h * 0.5,
    })
}

fn island(y: f64) -> BarShape {
    rounded((1.0 - ISLAND_WIDTH) / 2.0, y, ISLAND_WIDTH, 0.05, 0.025)
}

pub(crate) fn bar_preview(preset: &str) -> BarPreview {
    let key = preset.trim().trim_matches('"').to_lowercase();
    match key.as_str() {
        "default" => BarPreview::Shapes(vec![
            rounded(0.0, 0.0, 0.2, 0.05, 0.025),
            rounded(0.8, 0.0, 0.2, 0.05, 0.025),
            island(0.02),
        ]),
        "taskbar" => BarPreview::Shapes(vec![square(0.0, 0.9, 1.0, 0.1)]),
        "status" => BarPreview::Shapes(vec![status_bar(0.0, 0.05)]),
        "sidebar-left" => BarPreview::Shapes(vec![square(0.0, 0.0, 0.1, 1.0)]),
        "sidebar-right" => BarPreview::Shapes(vec![square(0.9, 0.0, 0.1, 1.0)]),
        "caelestia" => BarPreview::Shapes(vec![BarShape::Frame(FrameShape {
            left: 0.1,
            top: 0.035,
            right: 0.035,
            bottom: 0.035,
            inner_radius: 0.045,
        })]),
        "goth" => BarPreview::Shapes(vec![
            BarShape::Goth {
                x: 0.0,
                y: 0.0,
                w: 0.2,
                h: 0.05,
                mirror: false,
                radius: 0.025,
            },
            BarShape::Goth {
                x: 0.8,
                y: 0.0,
                w: 0.2,
                h: 0.05,
                mirror: true,
                radius: 0.025,
            },
        ]),
        "simple-island" => BarPreview::Shapes(vec![island(0.02)]),
        "simple-bar" => BarPreview::Shapes(vec![rounded(0.03, 0.03, 0.94, 0.05, 0.025)]),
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

fn style_color(
    style: &gtk::StyleContext,
    names: &[&str],
    fallback: (f32, f32, f32),
) -> gtk::gdk::RGBA {
    names
        .iter()
        .find_map(|name| style.lookup_color(name))
        .unwrap_or_else(|| gtk::gdk::RGBA::new(fallback.0, fallback.1, fallback.2, 1.0))
}

fn rounded_rect_path(
    cr: &gtk::cairo::Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    tl: f64,
    tr: f64,
    br: f64,
    bl: f64,
) {
    let limit = (w / 2.0).min(h / 2.0).max(0.0);
    let tl = tl.clamp(0.0, limit);
    let tr = tr.clamp(0.0, limit);
    let br = br.clamp(0.0, limit);
    let bl = bl.clamp(0.0, limit);
    cr.new_sub_path();
    cr.move_to(x + tl, y);
    cr.line_to(x + w - tr, y);
    if tr > 0.0 {
        cr.arc(x + w - tr, y + tr, tr, -PI / 2.0, 0.0);
    } else {
        cr.line_to(x + w, y);
    }
    cr.line_to(x + w, y + h - br);
    if br > 0.0 {
        cr.arc(x + w - br, y + h - br, br, 0.0, PI / 2.0);
    } else {
        cr.line_to(x + w, y + h);
    }
    cr.line_to(x + bl, y + h);
    if bl > 0.0 {
        cr.arc(x + bl, y + h - bl, bl, PI / 2.0, PI);
    } else {
        cr.line_to(x, y + h);
    }
    cr.line_to(x, y + tl);
    if tl > 0.0 {
        cr.arc(x + tl, y + tl, tl, PI, 3.0 * PI / 2.0);
    } else {
        cr.line_to(x, y);
    }
    cr.close_path();
}

fn goth_path(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64, mirror: bool) {
    let r = radius.min(w).min(h).max(0.0);
    cr.save().ok();
    if mirror {
        cr.translate(x + w, y);
        cr.scale(-1.0, 1.0);
    } else {
        cr.translate(x, y);
    }
    cr.new_sub_path();
    cr.move_to(0.0, 0.0);
    cr.line_to(w, 0.0);
    cr.line_to(w, h - r);
    if r > 0.0 {
        cr.arc(w - r, h - r, r, 0.0, PI / 2.0);
    } else {
        cr.line_to(w, h);
    }
    cr.line_to(r, h);
    cr.curve_to(r * 0.45, h, 0.0, h + r * 0.45, 0.0, h + r);
    cr.line_to(0.0, 0.0);
    cr.close_path();
    cr.restore().ok();
}

fn draw_question_mark(
    cr: &gtk::cairo::Context,
    color: &gtk::gdk::RGBA,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) {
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

fn draw_frame(
    cr: &gtk::cairo::Context,
    screen: (f64, f64, f64, f64),
    shape: FrameShape,
    accent: &gtk::gdk::RGBA,
) {
    let (sx, sy, sw, sh) = screen;
    let ix = sx + shape.left * sw;
    let iy = sy + shape.top * sh;
    let iw = sw * (1.0 - shape.left - shape.right);
    let ih = sh * (1.0 - shape.top - shape.bottom);
    let radius = shape.inner_radius * sh.min(sw);

    cr.save().ok();
    cr.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
    cr.rectangle(sx, sy, sw, sh);
    rounded_rect_path(cr, ix, iy, iw, ih, radius, radius, radius, radius);
    set_rgba(cr, accent, 0.35);
    cr.fill().ok();
    cr.restore().ok();

    set_rgba(cr, accent, 0.95);
    cr.set_line_width(1.4);
    cr.rectangle(sx, sy, sw, sh);
    cr.stroke().ok();
    rounded_rect_path(cr, ix, iy, iw, ih, radius, radius, radius, radius);
    cr.stroke().ok();
}

fn draw_preview(
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    width: f64,
    height: f64,
    preview: &BarPreview,
) {
    let style = area.style_context();
    let bg = style_color(
        &style,
        &["window_bg_color", "theme_bg_color"],
        (0.08, 0.08, 0.10),
    );
    let fg = style_color(
        &style,
        &["window_fg_color", "theme_fg_color"],
        (0.92, 0.92, 0.95),
    );
    let accent = style_color(
        &style,
        &["accent_bg_color", "theme_selected_bg_color"],
        (0.27, 0.45, 0.75),
    );

    let pad = 8.0;
    let avail_w = (width - 2.0 * pad).max(1.0);
    let avail_h = (height - 2.0 * pad).max(1.0);
    let screen_w = avail_w.min(avail_h * 16.0 / 9.0);
    let screen_h = screen_w * 9.0 / 16.0;
    let screen_x = (width - screen_w) / 2.0;
    let screen_y = (height - screen_h) / 2.0;

    set_rgba(cr, &fg, 0.12);
    rounded_rect_path(
        cr,
        screen_x - 3.0,
        screen_y - 3.0,
        screen_w + 6.0,
        screen_h + 6.0,
        6.0,
        6.0,
        6.0,
        6.0,
    );
    cr.fill().ok();

    set_rgba(cr, &bg, 1.0);
    rounded_rect_path(
        cr,
        screen_x,
        screen_y,
        screen_w,
        screen_h,
        4.0,
        4.0,
        4.0,
        4.0,
    );
    cr.fill_preserve().ok();
    set_rgba(cr, &fg, 0.35);
    cr.set_line_width(1.0);
    cr.stroke().ok();

    match preview {
        BarPreview::QuestionMark => {
            draw_question_mark(cr, &fg, screen_x, screen_y, screen_w, screen_h);
        }
        BarPreview::Shapes(shapes) => {
            for shape in shapes {
                match shape {
                    BarShape::Rect(bar) => {
                        let x = screen_x + bar.x * screen_w;
                        let y = screen_y + bar.y * screen_h;
                        let w = bar.w * screen_w;
                        let h = bar.h * screen_h;
                        if w <= 0.0 || h <= 0.0 {
                            continue;
                        }
                        let scale = screen_h.min(screen_w);
                        set_rgba(cr, &accent, 0.35);
                        rounded_rect_path(
                            cr,
                            x,
                            y,
                            w,
                            h,
                            bar.tl * scale,
                            bar.tr * scale,
                            bar.br * scale,
                            bar.bl * scale,
                        );
                        cr.fill_preserve().ok();
                        set_rgba(cr, &accent, 0.95);
                        cr.set_line_width(1.4);
                        cr.stroke().ok();
                    }
                    BarShape::Goth {
                        x,
                        y,
                        w,
                        h,
                        mirror,
                        radius,
                    } => {
                        let px = screen_x + x * screen_w;
                        let py = screen_y + y * screen_h;
                        let pw = w * screen_w;
                        let ph = h * screen_h;
                        if pw <= 0.0 || ph <= 0.0 {
                            continue;
                        }
                        set_rgba(cr, &accent, 0.35);
                        goth_path(
                            cr,
                            px,
                            py,
                            pw,
                            ph,
                            radius * screen_h.min(screen_w),
                            *mirror,
                        );
                        cr.fill_preserve().ok();
                        set_rgba(cr, &accent, 0.95);
                        cr.set_line_width(1.4);
                        cr.stroke().ok();
                    }
                    BarShape::Frame(frame) => {
                        draw_frame(
                            cr,
                            (screen_x, screen_y, screen_w, screen_h),
                            *frame,
                            &accent,
                        );
                    }
                }
            }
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

    fn shapes(preset: &str) -> Vec<BarShape> {
        match bar_preview(preset) {
            BarPreview::Shapes(shapes) => shapes,
            BarPreview::QuestionMark => panic!("{preset} is not line art"),
        }
    }

    fn rect(shape: BarShape) -> RoundRect {
        match shape {
            BarShape::Rect(bar) => bar,
            other => panic!("expected rect, got {other:?}"),
        }
    }

    #[test]
    fn default_has_rounded_side_bars_and_a_narrower_island() {
        let bars = shapes("default");
        assert_eq!(bars.len(), 3);
        let left = rect(bars[0]);
        let right = rect(bars[1]);
        let center = rect(bars[2]);
        assert_eq!((left.x, left.y, left.w, left.h), (0.0, 0.0, 0.2, 0.05));
        assert_eq!((right.x, right.y, right.w, right.h), (0.8, 0.0, 0.2, 0.05));
        assert!(left.tl > 0.0 && left.tr > 0.0 && left.bl > 0.0 && left.br > 0.0);
        assert!(right.tl > 0.0 && right.tr > 0.0 && right.bl > 0.0 && right.br > 0.0);
        assert!(center.w < 0.32);
    }

    #[test]
    fn status_and_simple_bar_round_the_right_corners() {
        let status = rect(shapes("status")[0]);
        assert_eq!((status.x, status.y, status.w, status.h), (0.0, 0.0, 1.0, 0.05));
        assert_eq!((status.tl, status.tr), (0.0, 0.0));
        assert!(status.bl > 0.0 && status.br > 0.0);

        let simple = rect(shapes("simple-bar")[0]);
        assert!(simple.x > 0.0 && simple.y > 0.0);
        assert!(simple.x + simple.w < 1.0);
        assert!(simple.y + simple.h < 1.0);
        assert!(simple.tl > 0.0 && simple.tr > 0.0 && simple.bl > 0.0 && simple.br > 0.0);
    }

    #[test]
    fn caelestia_is_one_frame_box_with_rounded_inner_corners() {
        let shapes = shapes("caelestia");
        assert_eq!(shapes.len(), 1);
        let BarShape::Frame(frame) = shapes[0] else {
            panic!("expected frame");
        };
        assert_eq!(frame.left, 0.1);
        assert!(frame.left > frame.right);
        assert!(frame.inner_radius > 0.0);
    }

    #[test]
    fn goth_bars_mirror_their_corner_treatment() {
        let bars = shapes("goth");
        assert_eq!(bars.len(), 2);
        let BarShape::Goth {
            x: left_x,
            mirror: left_mirror,
            ..
        } = bars[0]
        else {
            panic!("expected goth bar");
        };
        let BarShape::Goth {
            x: right_x,
            mirror: right_mirror,
            ..
        } = bars[1]
        else {
            panic!("expected goth bar");
        };
        assert_eq!(left_x, 0.0);
        assert_eq!(right_x, 0.8);
        assert!(!left_mirror);
        assert!(right_mirror);
    }

    #[test]
    fn remaining_presets_stay_simple() {
        let taskbar = rect(shapes("taskbar")[0]);
        assert_eq!((taskbar.x, taskbar.y, taskbar.w, taskbar.h), (0.0, 0.9, 1.0, 0.1));

        let left = rect(shapes("sidebar-left")[0]);
        let right = rect(shapes("sidebar-right")[0]);
        assert_eq!((left.x, left.w, left.h), (0.0, 0.1, 1.0));
        assert_eq!((right.x, right.w, right.h), (0.9, 0.1, 1.0));

        let island = shapes("simple-island");
        assert_eq!(island.len(), 1);
        assert!(rect(island[0]).w < 0.32);
        assert!(shapes("none").is_empty());
        assert_eq!(bar_preview("custom"), BarPreview::QuestionMark);
    }
}
