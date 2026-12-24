use super::basic::build_dropdown;
use super::editor::Editor;
use super::nix::entry_text;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const PREVIEW_WIDTH: i32 = 256;
const PREVIEW_HEIGHT: i32 = 144;
const ANIMATION_MS: f64 = 350.0;
const GAP: f64 = 0.025;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LayoutRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> LayoutRect {
    LayoutRect { x, y, w, h }
}

fn split_cols(x: f64, y: f64, w: f64, h: f64, count: usize) -> Vec<LayoutRect> {
    let count = count.max(1);
    let cell = (w - GAP * (count as f64 - 1.0)) / count as f64;
    (0..count)
        .map(|index| rect(x + index as f64 * (cell + GAP), y, cell, h))
        .collect()
}

fn split_rows(x: f64, y: f64, w: f64, h: f64, count: usize) -> Vec<LayoutRect> {
    let count = count.max(1);
    let cell = (h - GAP * (count as f64 - 1.0)) / count as f64;
    (0..count)
        .map(|index| rect(x, y + index as f64 * (cell + GAP), w, cell))
        .collect()
}

fn tile_windows(reversed: bool) -> Vec<LayoutRect> {
    let half = (1.0 - GAP) / 2.0;
    let master = if reversed {
        rect(half + GAP, 0.0, half, 1.0)
    } else {
        rect(0.0, 0.0, half, 1.0)
    };
    let stack_x = if reversed { 0.0 } else { half + GAP };
    let mut out = vec![master];
    out.extend(split_rows(stack_x, 0.0, half, 1.0, 3));
    out
}

fn vertical_tile_windows(reversed: bool) -> Vec<LayoutRect> {
    let half = (1.0 - GAP) / 2.0;
    let master_y = if reversed { half + GAP } else { 0.0 };
    let stack_y = if reversed { 0.0 } else { half + GAP };
    let mut out = vec![rect(0.0, master_y, 1.0, half)];
    out.extend(split_cols(0.0, stack_y, 1.0, half, 3));
    out
}

pub(crate) fn layout_windows(layout: &str) -> Vec<LayoutRect> {
    let key = layout.trim().trim_matches('"').to_lowercase();
    match key.as_str() {
        "tile" => tile_windows(false),
        "right_tile" => tile_windows(true),
        "dwindle" => {
            let half = (1.0 - GAP) / 2.0;
            let mut out = vec![rect(0.0, 0.0, half, 1.0)];
            out.push(rect(half + GAP, 0.0, half, half));
            out.extend(split_cols(half + GAP, half + GAP, half, half, 2));
            out
        }
        "scroller" => split_cols(0.0, 0.0, 1.0, 1.0, 4),
        "monocle" => vec![rect(0.0, 0.0, 1.0, 1.0)],
        "deck" => {
            let half = (1.0 - GAP) / 2.0;
            let mut out = split_rows(0.0, 0.0, half, 1.0, 2);
            out.push(rect(half + GAP, 0.0, half, 1.0));
            out
        }
        "grid" | "vertical_grid" => {
            let rows = split_rows(0.0, 0.0, 1.0, 1.0, 2);
            let mut out = Vec::new();
            for row in rows {
                out.extend(split_cols(row.x, row.y, row.w, row.h, 2));
            }
            out
        }
        "fair" | "vertical_fair" => split_cols(0.0, 0.0, 1.0, 1.0, 3),
        "vertical_tile" => vertical_tile_windows(false),
        "vertical_scroller" => split_rows(0.0, 0.0, 1.0, 1.0, 4),
        "vertical_deck" => {
            let half = (1.0 - GAP) / 2.0;
            let mut out = split_cols(0.0, 0.0, 1.0, half, 2);
            out.push(rect(0.0, half + GAP, 1.0, half));
            out
        }
        "center_tile" => {
            let side = 0.24;
            let middle = 1.0 - 2.0 * side - 2.0 * GAP;
            let top = (1.0 - GAP) / 2.0;
            let mut out = vec![
                rect(0.0, 0.0, side, top),
                rect(0.0, top + GAP, side, top),
                rect(side + GAP, 0.0, middle, 1.0),
                rect(side + GAP + middle + GAP, 0.0, side, top),
                rect(side + GAP + middle + GAP, top + GAP, side, top),
            ];
            out.truncate(5);
            out
        }
        _ => tile_windows(false),
    }
}

fn interpolate(from: &LayoutRect, to: &LayoutRect, t: f64) -> LayoutRect {
    LayoutRect {
        x: from.x + (to.x - from.x) * t,
        y: from.y + (to.y - from.y) * t,
        w: from.w + (to.w - from.w) * t,
        h: from.h + (to.h - from.h) * t,
    }
}

fn interpolated_windows(from: &[LayoutRect], to: &[LayoutRect], t: f64) -> Vec<LayoutRect> {
    let count = to.len().max(from.len());
    (0..count)
        .filter_map(|index| match (from.get(index), to.get(index)) {
            (Some(a), Some(b)) => Some(interpolate(a, b, t)),
            (None, Some(b)) => Some(*b),
            (Some(a), None) => Some(*a),
            (None, None) => None,
        })
        .collect()
}

struct LayoutPreview {
    current: String,
    from: Vec<LayoutRect>,
    to: Vec<LayoutRect>,
    started: Option<Instant>,
}

impl LayoutPreview {
    fn new(layout: String) -> Self {
        let windows = layout_windows(&layout);
        Self {
            current: layout,
            from: windows.clone(),
            to: windows,
            started: None,
        }
    }

    fn progress(&self) -> Option<f64> {
        self.started
            .map(|started| (started.elapsed().as_secs_f64() * 1000.0 / ANIMATION_MS).clamp(0.0, 1.0))
    }

    fn displayed(&self) -> Vec<LayoutRect> {
        match self.progress() {
            Some(t) => {
                let eased = 1.0 - (1.0 - t).powi(3);
                interpolated_windows(&self.from, &self.to, eased)
            }
            None => self.to.clone(),
        }
    }

    fn transition_to(&mut self, layout: String) {
        let from = self.displayed();
        self.current = layout.clone();
        self.from = from;
        self.to = layout_windows(&layout);
        self.started = Some(Instant::now());
    }

    fn finish(&mut self) {
        self.from = self.to.clone();
        self.started = None;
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

fn draw_preview(
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    width: f64,
    height: f64,
    windows: &[LayoutRect],
) {
    let style = area.style_context();
    let bg = style_color(&style, &["window_bg_color", "theme_bg_color"], (0.08, 0.08, 0.10));
    let card = style_color(&style, &["card_bg_color", "theme_base_color"], (0.14, 0.14, 0.17));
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

    for window in windows {
        let x = screen_x + window.x * screen_w;
        let y = screen_y + window.y * screen_h;
        let w = window.w * screen_w;
        let h = window.h * screen_h;
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        set_rgba(cr, &card, 0.95);
        rounded_rect(cr, x, y, w, h, 2.5);
        cr.fill_preserve().ok();
        set_rgba(cr, &accent, 0.85);
        cr.set_line_width(1.2);
        cr.stroke().ok();
        set_rgba(cr, &fg, 0.18);
        cr.rectangle(x + 3.0, y + 3.0, (w - 6.0).max(1.0), 1.0);
        cr.fill().ok();
    }
}

pub(crate) fn build_layout(value_text: &str, choices: &[String]) -> Editor {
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
    let preview = Rc::new(RefCell::new(LayoutPreview::new(initial)));
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));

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
            let windows = preview.borrow().displayed();
            draw_preview(area, cr, width as f64, height as f64, &windows);
        });
    }

    {
        let preview = preview.clone();
        let timer = timer.clone();
        let area = area.clone();
        let literals = literals.clone();
        combo.connect_selected_notify(move |combo| {
            let Some(literal) = literals.get(combo.selected() as usize) else {
                return;
            };
            let target = entry_text(literal);
            preview.borrow_mut().transition_to(target);
            if let Some(id) = timer.borrow_mut().take() {
                id.remove();
            }
            let tick_preview = preview.clone();
            let tick_timer = timer.clone();
            let weak_area = area.downgrade();
            let id = glib::timeout_add_local(Duration::from_millis(16), move || {
                let Some(area) = weak_area.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                let done = tick_preview
                    .borrow()
                    .progress()
                    .map(|progress| progress >= 1.0)
                    .unwrap_or(true);
                if done {
                    tick_preview.borrow_mut().finish();
                    tick_timer.borrow_mut().take();
                    area.queue_draw();
                    return glib::ControlFlow::Break;
                }
                area.queue_draw();
                glib::ControlFlow::Continue
            });
            *timer.borrow_mut() = Some(id);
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

    #[test]
    fn known_layouts_have_fake_windows_inside_the_screen() {
        for layout in [
            "tile",
            "dwindle",
            "scroller",
            "monocle",
            "deck",
            "grid",
            "fair",
            "vertical_scroller",
            "vertical_tile",
            "vertical_fair",
            "vertical_grid",
            "vertical_deck",
            "right_tile",
            "center_tile",
        ] {
            let windows = layout_windows(layout);
            assert!(!windows.is_empty(), "no windows for {layout}");
            for window in windows {
                assert!(
                    window.x >= 0.0
                        && window.y >= 0.0
                        && window.x + window.w <= 1.0001
                        && window.y + window.h <= 1.0001,
                    "out of bounds window in {layout}: {window:?}"
                );
                assert!(window.w > 0.0 && window.h > 0.0, "empty window in {layout}");
            }
        }
    }

    #[test]
    fn shape_distinctions_cover_core_layouts() {
        assert_eq!(layout_windows("monocle").len(), 1);
        assert_eq!(layout_windows("grid").len(), 4);
        assert_eq!(layout_windows("right_tile").len(), 4);
        assert_ne!(layout_windows("tile"), layout_windows("right_tile"));
        assert_ne!(layout_windows("tile"), layout_windows("dwindle"));
        assert_eq!(layout_windows("tile"), layout_windows("tile"));
    }

    #[test]
    fn transition_interpolates_shared_window_count() {
        let from = vec![rect(0.0, 0.0, 1.0, 1.0)];
        let to = vec![rect(0.0, 0.0, 0.5, 0.5)];
        let mid = interpolated_windows(&from, &to, 0.5);
        assert_eq!(mid.len(), 1);
        assert!((mid[0].w - 0.75).abs() < 1e-9);
        assert!((mid[0].h - 0.75).abs() < 1e-9);
    }
}
