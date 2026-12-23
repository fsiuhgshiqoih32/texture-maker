//! How the window is divided. Every part can be pulled wider, the preview can leave its place,
//! and everything together can be shown larger or smaller.

use crate::parts::*;
use eframe::egui::{self, Color32, CursorIcon, Frame, Id, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Map, Value, json};

/// The library is at least this wide: three pictures side by side.
pub const SHELF: f32 = 292.0;
/// The strip between two parts, where they are pulled.
pub const GAP: f32 = 7.0;
/// What the middle keeps, whatever the sides want.
const MIDDLE: f32 = 280.0;
/// The right side on the pages Settings, Blueprint and Code: as it comes, and at least.
const RIGHT: [(f32, f32); 3] = [(340.0, 300.0), (372.0, 300.0), (540.0, 340.0)];
/// How large everything can be shown, and the least room that the window needs for its contents.
pub const ZOOMS: [f32; 7] = [0.8, 0.9, 1.0, 1.15, 1.3, 1.5, 1.75];
const LEAST: Vec2 = vec2(900.0, 560.0);

#[derive(Clone, PartialEq, Debug)]
pub struct Room {
    pub zoom: f32,
    /// How wide the library is, by itself and beside the boxes.
    pub shelf: [f32; 2],
    pub right: [f32; 3],
    /// How high the part above the save button is, if it was pulled.
    pub tray: Option<f32>,
    /// The library on the right, the settings on the left.
    pub swap: bool,
    /// The preview of the Blueprint page in a window of its own, and where that is.
    pub loose: bool,
    pub at: [f32; 4],
}

impl Default for Room {
    fn default() -> Room { Room { zoom: 1.0, shelf: [380.0, SHELF], right: RIGHT.map(|r| r.0), tray: None, swap: false, loose: false, at: [0.0; 4] } }
}

impl Room {
    pub fn read(was: &Map<String, Value>) -> Room {
        let d = Room::default();
        let v = was.get("room").cloned().unwrap_or(Value::Null);
        let number = |x: Option<&Value>, or: f32, lo: f32, hi: f32| x.and_then(Value::as_f64).filter(|x| x.is_finite()).map_or(or, |x| (x as f32).clamp(lo, hi));
        let yes = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        let list = |k: &str, i: usize| v.get(k).and_then(|l| l.get(i));
        Room {
            zoom: number(v.get("zoom"), 1.0, ZOOMS[0], ZOOMS[6]),
            // Up to version 1.4 only this one could be pulled.
            shelf: [number(list("shelf", 0).or(was.get("shelf")), d.shelf[0], SHELF, 2000.0), number(list("shelf", 1), d.shelf[1], SHELF, 2000.0)],
            right: std::array::from_fn(|i| number(list("right", i), RIGHT[i].0, RIGHT[i].1, 2000.0)),
            tray: v.get("tray").and_then(Value::as_f64).filter(|x| x.is_finite()).map(|x| (x as f32).clamp(0.0, 2000.0)),
            swap: yes("swap"), loose: yes("loose"),
            at: std::array::from_fn(|i| number(list("at", i), 0.0, 0.0, 8000.0)),
        }
    }

    pub fn json(&self) -> Value { json!({ "zoom": self.zoom, "shelf": self.shelf, "right": self.right, "tray": self.tray, "swap": self.swap, "loose": self.loose, "at": self.at }) }

    /// Is anything not as it comes? The library beside the pictures does not count, it never did.
    pub fn changed(&self) -> bool { Room { shelf: [0.0, self.shelf[1]], at: [0.0; 4], ..self.clone() } != Room { shelf: [0.0, SHELF], ..Room::default() } }

    /// How wide both sides are in a window that is `all` wide. The page is 0 to 2, `with` says
    /// whether the library is in view. What was wished stays, for when there is more room again.
    pub fn sides(&self, all: f32, page: usize, with: bool) -> [f32; 2] {
        let least = RIGHT[page].1;
        let shelf = if with { self.shelf[(page == 1) as usize].min(all - least - MIDDLE - 2.0 * GAP).max(SHELF) } else { 0.0 };
        [shelf, self.right[page].min(all - shelf - MIDDLE - 2.0 * GAP).max(least)]
    }

    /// The largest zoom at which a window of this size still has room for everything.
    pub fn most(window: Vec2) -> f32 { (window / LEAST).min_elem().clamp(1.0, ZOOMS[6]) }

    /// The keys Ctrl and + - 0, as in a browser, and the zoom that follows from the size of the window.
    /// Says whether it changed.
    pub fn zoom(&mut self, ctx: &egui::Context) -> bool {
        use egui::{Key::*, Modifiers};
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let now = ctx.zoom_factor();
        let window = ctx.content_rect().size() * now;
        if !(window.x > 100.0 && window.x < 1e5) { return false }
        let most = Room::most(window);
        let press = |k| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, k));
        let is = self.zoom.min(most);
        if press(Plus) | press(Equals) { self.zoom = ZOOMS.iter().copied().find(|z| *z > is + 0.01 && *z <= most + 0.001).unwrap_or(is) }
        if press(Minus) { self.zoom = ZOOMS.iter().rev().copied().find(|z| *z < is - 0.01).unwrap_or(is) }
        if press(Num0) { self.zoom = 1.0 }
        let to = self.zoom.min(most);
        let new = (to - now).abs() > 0.001;
        if new { ctx.set_zoom_factor(to) }
        new

    }
}

/// A strip that can be pulled, between a part and the rest. `edge` is the far side of that part,
/// `x` how large the part is; upright strips lie beside a part, the others above it.
/// Says whether it was moved, or clicked twice, which should bring back the usual size.
pub enum Pulled { No, To(f32), Back }

pub fn pull(ui: &mut Ui, id: &str, name: &str, upright: bool, edge: f32, x: f32) -> Pulled {
    let r = ui.max_rect();
    let hit = ui.interact(r, Id::unique(("pull", id)), Sense::click_and_drag()).on_hover_cursor(if upright { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical });
    hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, format!("Edge of {name}")));
    let on = hit.hovered() || hit.dragged() || hit.has_focus();
    ui.painter().rect_filled(r, 0.0, if on { INK } else { STRIP });
    // Three dots say that this can be pulled.
    for k in -1..=1 {
        let d = k as f32 * 7.0;
        ui.painter().circle_filled(r.center() + if upright { vec2(0.0, d) } else { vec2(d, 0.0) }, 1.5, if on { Color32::WHITE } else { SOFT });
    }
    if hit.double_clicked() { return Pulled::Back }
    let mut to = None;
    if hit.dragged() && let Some(m) = hit.interact_pointer_pos() { to = Some((if upright { m.x } else { m.y } - edge).abs() - GAP / 2.0) }
    if hit.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(hit.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        let (less, more) = if upright { (egui::Key::ArrowLeft, egui::Key::ArrowRight) } else { (egui::Key::ArrowUp, egui::Key::ArrowDown) };
        let by = ui.input(|k| k.num_presses(more) as f32 - k.num_presses(less) as f32) * 16.0;
        if by != 0.0 { to = Some(x + by * if r.center().x > edge && upright { 1.0 } else { -1.0 }) }
    }
    if !hit.dragged() { hit.on_hover_text("Drag to change the size, double-click for the usual one"); }
    to.map_or(Pulled::No, Pulled::To)
}

/// The panel that such a strip lies in.
pub fn strip_panel(p: egui::Panel) -> egui::Panel { p.exact_size(GAP).resizable(false).show_separator_line(false).frame(Frame::new().fill(STRIP)) }

/// A button with two panes on it: takes the preview out of its place.
pub fn out_button(ui: &mut Ui) -> egui::Response {
    let (r, hit) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Take the preview out"));
    let v = ui.style().interact(&hit);
    ui.painter().rect(r, 4.0, v.weak_bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
    let line = Stroke::new(1.5, INK);
    let c = r.center();
    ui.painter().rect_stroke(Rect::from_min_max(c + vec2(-3.0, -7.0), c + vec2(7.0, 2.0)), 1.0, line, egui::StrokeKind::Middle);
    ui.painter().rect(Rect::from_min_max(c + vec2(-7.0, -2.0), c + vec2(3.0, 7.0)), 1.0, v.weak_bg_fill, line, egui::StrokeKind::Middle);
    hit.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Take the preview out: then you can move it and make it any size")
}

/// Where the loose preview begins, if it was never moved: below on the right, where the fewest boxes lie.
pub fn first_place(middle: Rect) -> Rect {
    let side = (middle.size().min_elem() * 0.42).clamp(240.0, 560.0);
    Rect::from_min_size(pos2(middle.right() - side - 20.0, middle.bottom() - side - 74.0), Vec2::splat(side))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_always_keeps_its_room() {
        for all in [900.0, 1040.0, 1420.0, 2560.0f32] {
            for page in 0..3 {
                for with in [false, true] {
                    for wish in [0.0, 300.0, 700.0, 1900.0] {
                        let r = Room { shelf: [wish; 2], right: [wish; 3], ..Room::default() };
                        let [a, b] = r.sides(all, page, with);
                        assert!(all - a - b - 2.0 * GAP >= if page == 2 && all < 1000.0 { 240.0 } else { MIDDLE }, "{all} {page} {with} {wish}: {a} {b}");
                        assert!(b >= RIGHT[page].1 && (a == 0.0) != with && (!with || a >= SHELF));
                    }
                }
            }
        }
        // As it comes, nothing is smaller than it was before all this could be pulled.
        assert_eq!(Room::default().sides(1420.0, 1, true), [292.0, 372.0]);
        assert_eq!(Room::default().sides(1420.0, 0, true), [380.0, 340.0]);
    }

    #[test]
    fn it_is_remembered() {
        let r = Room { zoom: 1.3, shelf: [400.0, 500.0], right: [350.0, 600.0, 700.0], tray: Some(40.0), swap: true, loose: true, at: [10.0, 20.0, 300.0, 400.0] };
        let kept = json!({ "room": r.json() });
        assert_eq!(Room::read(kept.as_object().unwrap()), r);
        // What 1.4 wrote, and nonsense.
        assert_eq!(Room::read(json!({ "shelf": 444.0 }).as_object().unwrap()), Room { shelf: [444.0, SHELF], ..Room::default() });
        let odd = Room::read(json!({ "room": { "zoom": 99, "right": ["a", -5], "tray": "x", "at": 3, "swap": 1 } }).as_object().unwrap());
        assert_eq!(odd, Room { zoom: 1.75, right: [340.0, 300.0, 540.0], ..Room::default() });
        assert!(r.changed() && !Room::default().changed() && !Room { shelf: [600.0, SHELF], ..Room::default() }.changed());
        assert!(Room::most(vec2(1420.0, 880.0)) > 1.5 && Room::most(vec2(700.0, 400.0)) == 1.0);
    }
}
