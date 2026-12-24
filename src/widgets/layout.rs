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
const MAX_WINDOWS: usize = 6;
const TRANSITION_MS: f64 = 450.0;
const HOLD_MS: f64 = 850.0;
const GAP: f64 = 0.025;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LayoutRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayoutFrame {
    pub(crate) windows: Vec<LayoutRect>,
    pub(crate) bars: Vec<LayoutRect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ItemKey {
    Window(usize),
    Bar(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PreviewItem {
    key: ItemKey,
    rect: LayoutRect,
    alpha: f64,
    bar: bool,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> LayoutRect {
    LayoutRect { x, y, w, h }
}

fn area() -> LayoutRect {
    rect(0.0, 0.0, 1.0, 1.0)
}

fn shrink(rect: LayoutRect, factor: f64) -> LayoutRect {
    LayoutRect {
        x: rect.x + rect.w * (1.0 - factor) / 2.0,
        y: rect.y + rect.h * (1.0 - factor) / 2.0,
        w: rect.w * factor,
        h: rect.h * factor,
    }
}

fn split_cols(area: LayoutRect, count: usize) -> Vec<LayoutRect> {
    let count = count.max(1);
    let cell = (area.w - GAP * (count as f64 - 1.0)) / count as f64;
    (0..count)
        .map(|index| {
            rect(
                area.x + index as f64 * (cell + GAP),
                area.y,
                cell,
                area.h,
            )
        })
        .collect()
}

fn split_rows(area: LayoutRect, count: usize) -> Vec<LayoutRect> {
    let count = count.max(1);
    let cell = (area.h - GAP * (count as f64 - 1.0)) / count as f64;
    (0..count)
        .map(|index| {
            rect(
                area.x,
                area.y + index as f64 * (cell + GAP),
                area.w,
                cell,
            )
        })
        .collect()
}

fn tile_windows(area: LayoutRect, count: usize, stack_on_left: bool) -> Vec<LayoutRect> {
    if count <= 1 {
        return vec![area];
    }
    let half = (area.w - GAP) / 2.0;
    let (master_x, stack_x) = if stack_on_left {
        (area.x + half + GAP, area.x)
    } else {
        (area.x, area.x + half + GAP)
    };
    let master = rect(master_x, area.y, half, area.h);
    let stack = rect(stack_x, area.y, half, area.h);
    let slots = split_rows(stack, count - 1);
    let mut out = vec![area; count];
    for id in 0..count - 1 {
        out[id] = slots[count - 2 - id];
    }
    out[count - 1] = master;
    out
}

fn center_tile_windows(area: LayoutRect, count: usize) -> Vec<LayoutRect> {
    if count <= 1 {
        return vec![area];
    }
    let center_w = (area.w - 2.0 * GAP) * 0.5;
    let side_w = (area.w - center_w - 2.0 * GAP) / 2.0;
    let center = rect(area.x + side_w + GAP, area.y, center_w, area.h);
    let left = rect(area.x, area.y, side_w, area.h);
    let right = rect(area.x + side_w + GAP + center_w + GAP, area.y, side_w, area.h);
    let older = count - 1;
    let left_count = older / 2;
    let right_count = older - left_count;
    let left_slots = split_rows(left, left_count);
    let right_slots = split_rows(right, right_count);
    let mut slots = Vec::with_capacity(older);
    for index in 0..left_count.max(right_count) {
        if let Some(slot) = left_slots.get(index) {
            slots.push(*slot);
        }
        if let Some(slot) = right_slots.get(index) {
            slots.push(*slot);
        }
    }
    let mut out = vec![area; count];
    for id in 0..older {
        out[id] = slots[older - 1 - id];
    }
    out[count - 1] = center;
    out
}

fn dwindle_windows(area: LayoutRect, count: usize) -> Vec<LayoutRect> {
    let mut rects = vec![area];
    for step in 1..count {
        let Some(last) = rects.pop() else {
            break;
        };
        let pair = if step % 2 == 1 {
            let half = (last.w - GAP) / 2.0;
            vec![
                rect(last.x, last.y, half, last.h),
                rect(last.x + half + GAP, last.y, half, last.h),
            ]
        } else {
            let half = (last.h - GAP) / 2.0;
            vec![
                rect(last.x, last.y, last.w, half),
                rect(last.x, last.y + half + GAP, last.w, half),
            ]
        };
        rects.extend(pair);
    }
    rects
}

fn scroller_windows(area: LayoutRect, count: usize) -> Vec<LayoutRect> {
    if count <= 1 {
        return vec![area];
    }
    let col_w = area.w * 0.46;
    let total = count as f64 * col_w + (count as f64 - 1.0) * GAP;
    let start = if total <= area.w {
        area.x + (area.w - total) / 2.0
    } else {
        area.x + area.w - total
    };
    (0..count)
        .map(|index| {
            rect(
                start + index as f64 * (col_w + GAP),
                area.y,
                col_w,
                area.h,
            )
        })
        .collect()
}

fn grid_windows(area: LayoutRect, count: usize, rows_first: bool) -> Vec<LayoutRect> {
    if count <= 1 {
        return vec![area];
    }
    let root = (count as f64).sqrt().ceil().max(1.0) as usize;
    let (cols, rows) = if rows_first {
        let rows = root;
        let cols = (count + rows - 1) / rows;
        (cols, rows)
    } else {
        let cols = root;
        let rows = (count + cols - 1) / cols;
        (cols, rows)
    };
    let cell_w = (area.w - GAP * (cols as f64 - 1.0)) / cols as f64;
    let cell_h = (area.h - GAP * (rows as f64 - 1.0)) / rows as f64;
    (0..count)
        .map(|index| {
            let row = index / cols;
            let col = index % cols;
            rect(
                area.x + col as f64 * (cell_w + GAP),
                area.y + row as f64 * (cell_h + GAP),
                cell_w,
                cell_h,
            )
        })
        .collect()
}

fn fair_windows(area: LayoutRect, count: usize) -> Vec<LayoutRect> {
    if count <= 1 {
        return vec![area];
    }
    let cols = (count as f64).sqrt().ceil().max(1.0) as usize;
    let base_rows = count / cols;
    let remainder = count % cols;
    let first_group_cols = cols - remainder;
    let first_group_count = first_group_cols * base_rows;
    let max_rows = base_rows + if remainder > 0 { 1 } else { 0 };
    let col_w = (area.w - GAP * (cols as f64 - 1.0)) / cols as f64;
    let base_h = if base_rows > 0 {
        (area.h - GAP * (base_rows as f64 - 1.0)) / base_rows as f64
    } else {
        0.0
    };
    let max_h = if max_rows > 0 {
        (area.h - GAP * (max_rows as f64 - 1.0)) / max_rows as f64
    } else {
        0.0
    };
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let (col_idx, row_idx, row_h) = if index < first_group_count {
            (index / base_rows, index % base_rows, base_h)
        } else {
            let offset = index - first_group_count;
            (
                first_group_cols + offset / max_rows,
                offset % max_rows,
                max_h,
            )
        };
        out.push(rect(
            area.x + col_idx as f64 * (col_w + GAP),
            area.y + row_idx as f64 * (row_h + GAP),
            col_w,
            row_h,
        ));
    }
    out
}

fn transpose_rect(rect: LayoutRect) -> LayoutRect {
    LayoutRect {
        x: rect.y,
        y: rect.x,
        w: rect.h,
        h: rect.w,
    }
}

fn transpose_frame(frame: LayoutFrame) -> LayoutFrame {
    LayoutFrame {
        windows: frame.windows.into_iter().map(transpose_rect).collect(),
        bars: frame.bars.into_iter().map(transpose_rect).collect(),
    }
}

fn monocle_frame(area: LayoutRect, count: usize) -> LayoutFrame {
    let count = count.max(1);
    let bar_h = 0.07;
    let bar = rect(area.x, area.y, area.w, bar_h);
    let window = rect(
        area.x,
        area.y + bar_h + GAP,
        area.w,
        area.h - bar_h - GAP,
    );
    LayoutFrame {
        windows: vec![window; count],
        bars: split_cols(bar, count),
    }
}

fn deck_frame(area: LayoutRect, count: usize) -> LayoutFrame {
    if count <= 1 {
        return LayoutFrame {
            windows: vec![area],
            bars: Vec::new(),
        };
    }
    let half = (area.w - GAP) / 2.0;
    let master = rect(area.x, area.y, half, area.h);
    let stack_area = rect(area.x + half + GAP, area.y, half, area.h);
    let bar_h = 0.07;
    let bar = rect(stack_area.x, stack_area.y, stack_area.w, bar_h);
    let stack_window = rect(
        stack_area.x,
        stack_area.y + bar_h + GAP,
        stack_area.w,
        stack_area.h - bar_h - GAP,
    );
    let stack_count = count - 1;
    let mut windows = vec![stack_window; stack_count];
    windows.push(master);
    LayoutFrame {
        windows,
        bars: split_cols(bar, stack_count),
    }
}

pub(crate) fn layout_frame(layout: &str, count: usize) -> LayoutFrame {
    let count = count.max(1);
    let key = layout.trim().trim_matches('"').to_lowercase();
    let (base, vertical) = match key.strip_prefix("vertical_") {
        Some(rest) => (rest.to_string(), true),
        None => (key, false),
    };
    let frame = match base.as_str() {
        "tile" => LayoutFrame {
            windows: tile_windows(area(), count, false),
            bars: Vec::new(),
        },
        "right_tile" => LayoutFrame {
            windows: tile_windows(area(), count, true),
            bars: Vec::new(),
        },
        "center_tile" => LayoutFrame {
            windows: center_tile_windows(area(), count),
            bars: Vec::new(),
        },
        "dwindle" => LayoutFrame {
            windows: dwindle_windows(area(), count),
            bars: Vec::new(),
        },
        "scroller" => LayoutFrame {
            windows: scroller_windows(area(), count),
            bars: Vec::new(),
        },
        "monocle" => monocle_frame(area(), count),
        "deck" => deck_frame(area(), count),
        "grid" => LayoutFrame {
            windows: grid_windows(area(), count, false),
            bars: Vec::new(),
        },
        "fair" => LayoutFrame {
            windows: fair_windows(area(), count),
            bars: Vec::new(),
        },
        _ => LayoutFrame {
            windows: tile_windows(area(), count, false),
            bars: Vec::new(),
        },
    };
    if vertical {
        transpose_frame(frame)
    } else {
        frame
    }
}

fn items_for(layout: &str, count: usize) -> Vec<PreviewItem> {
    let frame = layout_frame(layout, count);
    let mut items: Vec<PreviewItem> = frame
        .windows
        .into_iter()
        .enumerate()
        .map(|(index, rect)| PreviewItem {
            key: ItemKey::Window(index),
            rect,
            alpha: 1.0,
            bar: false,
        })
        .collect();
    items.extend(
        frame
            .bars
            .into_iter()
            .enumerate()
            .map(|(index, rect)| PreviewItem {
                key: ItemKey::Bar(index),
                rect,
                alpha: 1.0,
                bar: true,
            }),
    );
    items
}

fn interpolate_rect(from: LayoutRect, to: LayoutRect, t: f64) -> LayoutRect {
    LayoutRect {
        x: from.x + (to.x - from.x) * t,
        y: from.y + (to.y - from.y) * t,
        w: from.w + (to.w - from.w) * t,
        h: from.h + (to.h - from.h) * t,
    }
}

struct LayoutAnimator {
    layout: String,
    count: usize,
    from: Vec<PreviewItem>,
    to: Vec<PreviewItem>,
    transition_started: Option<Instant>,
    hold_started: Option<Instant>,
}

impl LayoutAnimator {
    fn new(layout: String) -> Self {
        let items = items_for(&layout, 1);
        Self {
            layout,
            count: 1,
            from: items.clone(),
            to: items,
            transition_started: None,
            hold_started: Some(Instant::now()),
        }
    }

    fn progress(&self) -> Option<f64> {
        self.transition_started.map(|started| {
            (started.elapsed().as_secs_f64() * 1000.0 / TRANSITION_MS).clamp(0.0, 1.0)
        })
    }

    fn displayed(&self) -> Vec<PreviewItem> {
        match self.progress() {
            Some(t) => {
                let eased = 1.0 - (1.0 - t).powi(3);
                self.from
                    .iter()
                    .zip(self.to.iter())
                    .map(|(from, to)| PreviewItem {
                        key: to.key,
                        rect: interpolate_rect(from.rect, to.rect, eased),
                        alpha: from.alpha + (to.alpha - from.alpha) * eased,
                        bar: to.bar,
                    })
                    .collect()
            }
            None => self.to.clone(),
        }
    }

    fn start_transition(&mut self, from: Vec<PreviewItem>, to: Vec<PreviewItem>) {
        let old: std::collections::HashMap<ItemKey, PreviewItem> =
            from.iter().map(|item| (item.key, *item)).collect();
        let target: std::collections::HashMap<ItemKey, PreviewItem> =
            to.iter().map(|item| (item.key, *item)).collect();
        let mut keys: Vec<ItemKey> = to.iter().map(|item| item.key).collect();
        for item in &from {
            if !target.contains_key(&item.key) {
                keys.push(item.key);
            }
        }
        let mut pair_from = Vec::with_capacity(keys.len());
        let mut pair_to = Vec::with_capacity(keys.len());
        for key in keys {
            let old_item = old.get(&key).copied();
            let new_item = target.get(&key).copied();
            let from_item = match old_item {
                Some(item) => item,
                None => {
                    let Some(target) = new_item else { continue };
                    PreviewItem {
                        key,
                        rect: shrink(target.rect, 0.86),
                        alpha: 0.0,
                        bar: target.bar,
                    }
                }
            };
            let to_item = match new_item {
                Some(item) => item,
                None => {
                    let Some(item) = old_item else { continue };
                    PreviewItem {
                        alpha: 0.0,
                        ..item
                    }
                }
            };
            pair_from.push(from_item);
            pair_to.push(to_item);
        }
        self.from = pair_from;
        self.to = pair_to;
        self.transition_started = Some(Instant::now());
        self.hold_started = None;
    }

    fn set_layout(&mut self, layout: String) {
        let current = self.displayed();
        self.layout = layout;
        self.count = 1;
        let target = items_for(&self.layout, 1);
        self.start_transition(current, target);
    }

    fn start_count(&mut self, count: usize) {
        let current = self.displayed();
        let target = items_for(&self.layout, count);
        self.count = count;
        self.start_transition(current, target);
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if let Some(started) = self.transition_started {
            if started.elapsed().as_secs_f64() * 1000.0 >= TRANSITION_MS {
                self.from = self.to.clone();
                self.transition_started = None;
                self.hold_started = Some(now);
            }
            return;
        }
        if let Some(held) = self.hold_started {
            if held.elapsed().as_secs_f64() * 1000.0 < HOLD_MS {
                return;
            }
            let next = if self.count >= MAX_WINDOWS {
                1
            } else {
                self.count + 1
            };
            self.start_count(next);
        }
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
    items: &[PreviewItem],
) {
    let style = area.style_context();
    let bg = style_color(
        &style,
        &["window_bg_color", "theme_bg_color"],
        (0.08, 0.08, 0.10),
    );
    let card = style_color(
        &style,
        &["card_bg_color", "theme_base_color"],
        (0.14, 0.14, 0.17),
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
    rounded_rect(
        cr,
        screen_x - 3.0,
        screen_y - 3.0,
        screen_w + 6.0,
        screen_h + 6.0,
        6.0,
    );
    cr.fill().ok();

    set_rgba(cr, &bg, 1.0);
    rounded_rect(cr, screen_x, screen_y, screen_w, screen_h, 4.0);
    cr.fill_preserve().ok();
    set_rgba(cr, &fg, 0.35);
    cr.set_line_width(1.0);
    cr.stroke().ok();

    cr.save().ok();
    cr.rectangle(screen_x, screen_y, screen_w, screen_h);
    cr.clip();
    for item in items {
        if item.alpha <= 0.01 {
            continue;
        }
        let x = screen_x + item.rect.x * screen_w;
        let y = screen_y + item.rect.y * screen_h;
        let w = item.rect.w * screen_w;
        let h = item.rect.h * screen_h;
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        if item.bar {
            set_rgba(cr, &accent, 0.45 * item.alpha);
            rounded_rect(cr, x, y, w, h, 2.0);
            cr.fill_preserve().ok();
            set_rgba(cr, &accent, 0.95 * item.alpha);
            cr.set_line_width(1.1);
            cr.stroke().ok();
            set_rgba(cr, &fg, 0.35 * item.alpha);
            cr.rectangle(
                x + 3.0,
                y + h / 2.0,
                (w - 6.0).max(1.0),
                1.0,
            );
            cr.fill().ok();
        } else {
            set_rgba(cr, &card, 0.95 * item.alpha);
            rounded_rect(cr, x, y, w, h, 2.5);
            cr.fill_preserve().ok();
            set_rgba(cr, &accent, 0.85 * item.alpha);
            cr.set_line_width(1.2);
            cr.stroke().ok();
            set_rgba(cr, &fg, 0.18 * item.alpha);
            cr.rectangle(x + 3.0, y + 3.0, (w - 6.0).max(1.0), 1.0);
            cr.fill().ok();
        }
    }
    cr.restore().ok();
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
    let animator = Rc::new(RefCell::new(LayoutAnimator::new(initial)));

    let area = gtk::DrawingArea::builder()
        .content_width(PREVIEW_WIDTH)
        .content_height(PREVIEW_HEIGHT)
        .build();
    area.set_size_request(PREVIEW_WIDTH, PREVIEW_HEIGHT);
    area.set_halign(gtk::Align::Start);
    area.set_hexpand(false);

    {
        let animator = animator.clone();
        area.set_draw_func(move |area, cr, width, height| {
            let items = animator.borrow().displayed();
            draw_preview(area, cr, width as f64, height as f64, &items);
        });
    }

    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    {
        let animator = animator.clone();
        let timer = timer.clone();
        let area_weak = area.downgrade();
        area.connect_map(move |_| {
            if timer.borrow().is_some() {
                return;
            }
            let animator = animator.clone();
            let weak = area_weak.clone();
            let id = glib::timeout_add_local(Duration::from_millis(16), move || {
                let Some(area) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                animator.borrow_mut().tick();
                area.queue_draw();
                glib::ControlFlow::Continue
            });
            *timer.borrow_mut() = Some(id);
        });
    }
    {
        let timer = timer.clone();
        area.connect_unmap(move |_| {
            if let Some(id) = timer.borrow_mut().take() {
                id.remove();
            }
        });
    }
    {
        let animator = animator.clone();
        let area = area.clone();
        let literals = literals.clone();
        combo.connect_selected_notify(move |combo| {
            let Some(literal) = literals.get(combo.selected() as usize) else {
                return;
            };
            animator.borrow_mut().set_layout(entry_text(literal));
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

    fn in_bounds(rect: LayoutRect) -> bool {
        rect.x >= -1e-9
            && rect.y >= -1e-9
            && rect.x + rect.w <= 1.0001
            && rect.y + rect.h <= 1.0001
            && rect.w > 0.0
            && rect.h > 0.0
    }

    #[test]
    fn every_layout_stays_in_bounds_for_every_window_count() {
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
            for count in 1..=MAX_WINDOWS {
                let frame = layout_frame(layout, count);
                assert!(!frame.windows.is_empty(), "no windows for {layout} x{count}");
                let scrolling = layout.contains("scroller");
                for window in &frame.windows {
                    assert!(
                        window.w > 0.0
                            && window.h > 0.0
                            && window.x.is_finite()
                            && window.y.is_finite(),
                        "invalid window in {layout} x{count}: {window:?}"
                    );
                    if !scrolling {
                        assert!(
                            in_bounds(*window),
                            "out of bounds window in {layout} x{count}: {window:?}"
                        );
                    }
                }
                if scrolling {
                    assert!(
                        frame
                            .windows
                            .iter()
                            .any(|window| window.x < 1.0 && window.x + window.w > 0.0),
                        "no visible window in {layout} x{count}"
                    );
                }
                assert!(
                    frame.bars.iter().all(|bar| in_bounds(*bar)),
                    "out of bounds bar in {layout} x{count}"
                );
            }
        }
    }

    #[test]
    fn tile_right_tile_center_tile_and_vertical_versions_match_their_sides() {
        let tile = layout_frame("tile", 3).windows;
        assert_eq!(tile.len(), 3);
        assert!(tile[2].x == 0.0 && tile[2].w < 0.5);
        assert!(tile[0].x > 0.5 && tile[1].x > 0.5);
        assert!(tile[1].y < tile[0].y);

        let right = layout_frame("right_tile", 3).windows;
        assert!(right[2].x > 0.5);
        assert!(right[0].x < 0.5 && right[1].x < 0.5);
        assert!(right[1].y < right[0].y);

        let center = layout_frame("center_tile", 4).windows;
        assert_eq!(center.len(), 4);
        assert!(center[3].x > 0.0 && center[3].x + center[3].w < 1.0);
        assert!(center.iter().take(3).any(|window| window.x < 0.25));
        assert!(center.iter().take(3).any(|window| window.x > 0.75));

        let vertical = layout_frame("vertical_tile", 3).windows;
        assert!(vertical[2].y == 0.0 && vertical[2].h < 0.5);
        assert!(vertical[0].y > 0.5 && vertical[1].y > 0.5);
        assert!(vertical[1].x < vertical[0].x);
    }

    #[test]
    fn master_stack_layouts_focus_the_new_window_and_push_others_down() {
        let tile_two = layout_frame("tile", 2).windows;
        let tile_three = layout_frame("tile", 3).windows;
        assert_eq!(tile_three[2], tile_two[1]);
        assert!(tile_three[1].x > 0.5);

        let deck_two = layout_frame("deck", 2).windows;
        let deck_three = layout_frame("deck", 3).windows;
        assert_eq!(deck_three[2], deck_two[1]);
        assert_eq!(deck_three[1], deck_two[0]);

        let monocle_two = layout_frame("monocle", 2);
        let monocle_three = layout_frame("monocle", 3);
        assert_eq!(monocle_two.windows[0], monocle_two.windows[1]);
        assert_eq!(monocle_three.windows.len(), 3);
        assert_eq!(monocle_three.bars.len(), 3);
    }

    #[test]
    fn dwindle_scroller_grid_fair_monocle_and_deck_differ_as_expected() {
        let dwindle = layout_frame("dwindle", 4).windows;
        assert_eq!(dwindle.len(), 4);
        assert!(dwindle[2].w < dwindle[0].w);

        let scroller = layout_frame("scroller", 3).windows;
        assert_eq!(scroller.len(), 3);
        assert!(scroller[0].x < 0.0);
        assert!(scroller[2].x + scroller[2].w <= 1.0001);

        let grid = layout_frame("grid", 4).windows;
        assert_eq!(grid.len(), 4);
        for window in &grid {
            assert!((window.w - grid[0].w).abs() < 1e-9);
            assert!((window.h - grid[0].h).abs() < 1e-9);
        }

        let fair = layout_frame("fair", 5).windows;
        assert_eq!(fair.len(), 5);
        assert!(fair.iter().any(|window| (window.w - fair[0].w).abs() < 1e-9));
        assert!(fair.iter().any(|window| (window.h - fair[0].h).abs() > 0.05));

        let monocle = layout_frame("monocle", 3);
        assert_eq!(monocle.windows.len(), 3);
        assert_eq!(monocle.bars.len(), 3);
        assert!(monocle.windows[0].y > monocle.bars[0].y);

        let deck = layout_frame("deck", 3);
        assert_eq!(deck.windows.len(), 3);
        assert_eq!(deck.bars.len(), 2);
        assert!(deck.windows[2].x < deck.windows[1].x);

        let vertical_scroller = layout_frame("vertical_scroller", 3).windows;
        assert!(vertical_scroller[0].y < 0.0);
    }

    #[test]
    fn preview_item_counts_grow_with_window_count() {
        let first = items_for("tile", 1).iter().filter(|item| !item.bar).count();
        let later = items_for("tile", 4).iter().filter(|item| !item.bar).count();
        assert_eq!(first, 1);
        assert_eq!(later, 4);

        let mono_first = items_for("monocle", 1).iter().filter(|item| item.bar).count();
        let mono_later = items_for("monocle", 4).iter().filter(|item| item.bar).count();
        assert_eq!(mono_first, 1);
        assert_eq!(mono_later, 4);
    }

    #[test]
    fn transition_interpolates_items_and_alpha() {
        let from = vec![PreviewItem {
            key: ItemKey::Window(0),
            rect: rect(0.0, 0.0, 1.0, 1.0),
            alpha: 1.0,
            bar: false,
        }];
        let to = vec![PreviewItem {
            key: ItemKey::Window(0),
            rect: rect(0.0, 0.0, 0.5, 0.5),
            alpha: 1.0,
            bar: false,
        }];
        let mid = interpolate_rect(from[0].rect, to[0].rect, 0.5);
        assert!((mid.w - 0.75).abs() < 1e-9);
        assert!((mid.h - 0.75).abs() < 1e-9);
    }
}
