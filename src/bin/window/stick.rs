//! Sticking things on by hand: a click puts one, and what is there can be moved, turned and resized.
//! The places themselves are in `texmaker::stamps`.

use crate::paint::{Did, Table, side};
use crate::parts::*;
use eframe::egui::{self, Color32, Key, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextureId, Ui, Vec2, vec2};
use texmaker::rng::Rng;
use texmaker::stamps::{self, MOST, SMALLEST, Stamp};

/// How the next one is, whatever it is.
#[derive(Clone, Copy)]
pub struct Hand { pub size: f64, pub turn: f64, pub vary: bool }

impl Default for Hand { fn default() -> Hand { Hand { size: 0.3, turn: 0.0, vary: false } } }

/// Where somebody sticks something on.
pub struct Sticker {
    /// The box that says where.
    pub id: u32,
    table: Table,
    chosen: Option<usize>,
    /// From the mouse to the middle of what is being moved.
    held: Option<[f32; 2]>,
    /// What the next one gets on top, if each is to be a little different.
    luck: (f32, f32),
    rng: Rng,
}

pub struct Scene<'a> { pub places: &'a str, pub used: bool, pub title: String, /// A see-through picture of what is stuck on.
    pub picture: Option<TextureId> }

impl Sticker {
    pub fn new(id: u32) -> Sticker {
        let mut s = Sticker { id, table: Table::default(), chosen: None, held: None, luck: (1.0, 0.0), rng: Rng::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |t| t.subsec_nanos()), "stick") };
        s.roll();
        s
    }

    fn roll(&mut self) { self.luck = (0.75 + 0.5 * self.rng.next() as f32, 360.0 * self.rng.next() as f32) }

    /// How the next one would be.
    fn next(&self, hand: &Hand, at: [f32; 2]) -> Stamp {
        let (size, turn) = if hand.vary { self.luck } else { (1.0, 0.0) };
        Stamp { x: at[0].rem_euclid(1.0), y: at[1].rem_euclid(1.0), size: (hand.size as f32 * size).clamp(SMALLEST, 1.0), turn: (hand.turn as f32 + turn).rem_euclid(360.0) }
    }

    pub fn show(&mut self, ui: &mut Ui, hand: &mut Hand, s: &Scene, sheet: impl FnOnce(&Ui, Rect, Rect)) -> Did {
        let mut list = stamps::read(s.places).unwrap_or_default();
        let before = list.clone();
        if self.chosen.is_some_and(|k| k >= list.len()) { self.chosen = None }
        let mut done = false;
        let mut full = false;
        egui::Panel::top("brush").frame(egui::Frame::new().fill(PAPER).inner_margin(Margin::symmetric(12, 8))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
            if ui.add(egui::Button::new(RichText::new("Done").color(Color32::WHITE)).fill(INK)).on_hover_text("Back to the boxes. Key Esc").clicked() { done = true }
            ui.add_space(4.0);
            // The sliders are for the one that is chosen, else for the next one.
            let (mut size, mut turn) = self.chosen.map_or((hand.size, hand.turn), |k| (list[k].size as f64, list[k].turn as f64));
            let was = (size, turn);
            side(ui, "Size", "Or turn the mouse wheel", &mut size, SMALLEST as f64..=1.0, true);
            side(ui, "Turn", "Or hold Shift and turn the mouse wheel", &mut turn, 0.0..=360.0, false);
            if (size, turn) != was { (hand.size, hand.turn) = (size, turn); if let Some(k) = self.chosen { (list[k].size, list[k].turn) = (size as f32, turn as f32) } }
            ui.add_space(4.0);
            if ui.checkbox(&mut hand.vary, "Each a bit different").on_hover_text("Every new one gets another size and another turn").changed() { self.roll() }
            if ui.add_enabled(self.chosen.is_some(), egui::Button::new("Remove")).on_hover_text("Takes away the one with the frame. Key Del, or a right-click on it").clicked() && let Some(k) = self.chosen.take() { list.remove(k); }
            if ui.add_enabled(!list.is_empty(), egui::Button::new("Clear")).on_hover_text("Takes all of them away").clicked() { list.clear(); self.chosen = None }
        }));
        egui::Panel::bottom("hint").show_separator_line(false).frame(egui::Frame::new().fill(PAPER).inner_margin(Margin::symmetric(14, 6))).show(ui, |ui| {
            let text = if !s.used { "Nothing uses this yet: press Done and connect it, for example to Finished texture." } else { "Click to put one. Drag one to move it, right-click to take it away. The wheel changes its size, Shift and wheel turns it, Ctrl and wheel zooms." };
            ui.add(egui::Label::new(RichText::new(text).small().color(SOFT)).truncate());
        });
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let hit = ui.interact(area, ui.scope_id().with("easel"), Sense::click_and_drag());
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "The texture. Click to put something on it."));
        let mouse = ui.input(|i| i.pointer.latest_pos()).filter(|p| area.contains(*p) || self.held.is_some());
        let shift = ui.input(|i| i.modifiers.shift);
        let wheel = self.table.moved(ui, &hit, area, mouse);
        let tile = self.table.lie(area);
        let place = |p: Pos2| [(p.x - tile.left()) / tile.width(), (p.y - tile.top()) / tile.width()];
        // The one below the mouse: the smallest whose picture is there.
        let round = |d: f32| d - d.round();
        let below = |list: &[Stamp], at: [f32; 2]| {
            (0..list.len()).filter(|k| { let s = &list[*k]; round(at[0] - s.x).hypot(round(at[1] - s.y)) < (s.size * 0.36).max(9.0 / tile.width()) })
                .min_by(|a, b| list[*a].size.total_cmp(&list[*b].size))
        };
        let over = mouse.filter(|_| hit.hovered()).and_then(|m| below(&list, place(m)));

        if wheel != 0.0 && hit.hovered() {
            // It is for the one below the mouse, else for the next one.
            let (mut size, mut turn) = over.map_or((hand.size as f32, hand.turn as f32), |k| (list[k].size, list[k].turn));
            if shift { turn = (turn + wheel * 0.3).rem_euclid(360.0) } else { size = (size * (wheel * 0.004).exp()).clamp(SMALLEST, 1.0) }
            match over { Some(k) => { (list[k].size, list[k].turn) = (size, turn); self.chosen = Some(k) } None => (hand.size, hand.turn) = (size as f64, turn as f64) }
        }
        let (press, remove, up) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.secondary_pressed(), !i.pointer.primary_down()));
        if let Some(m) = mouse.filter(|_| hit.is_pointer_button_down_on() || hit.hovered()) {
            let at = place(m);
            if press && hit.is_pointer_button_down_on() {
                if let Some(k) = over { self.chosen = Some(k); self.held = Some([round(list[k].x - at[0]), round(list[k].y - at[1])]) }
                else if list.len() >= MOST { full = true }
                else { list.push(self.next(hand, at)); self.chosen = Some(list.len() - 1); self.held = Some([0.0; 2]); self.roll() }
            }
            if remove && let Some(k) = over { list.remove(k); self.chosen = None; self.held = None }
        }
        if let (Some(d), Some(k), Some(m)) = (self.held, self.chosen, mouse) {
            let at = place(m);
            if !press { (list[k].x, list[k].y) = ((at[0] + d[0]).rem_euclid(1.0), (at[1] + d[1]).rem_euclid(1.0)) }
            if up { self.held = None }
        }
        if !ui.ctx().text_edit_focused() {
            let (del, esc, left, right, high, low) = ui.input(|i| (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace), i.key_pressed(Key::Escape), i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
            if esc { done = true }
            if let Some(k) = self.chosen {
                let by = |a: bool, b: bool| (b as i32 - a as i32) as f32 * if shift { 0.02 } else { 0.002 };
                (list[k].x, list[k].y) = ((list[k].x + by(left, right)).rem_euclid(1.0), (list[k].y + by(high, low)).rem_euclid(1.0));
                if del { list.remove(k); self.chosen = None; self.held = None }
            }
        }

        // The picture.
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        sheet(ui, area, tile);
        let p = ui.painter();
        p.rect_stroke(tile, 0.0, Stroke::new(3.0, Color32::from_black_alpha(120)), StrokeKind::Outside);
        p.rect_stroke(tile, 0.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Outside);
        p.text(area.min + vec2(18.0, 14.0), egui::Align2::LEFT_TOP, &s.title, head(24.0), INK);
        let corners = |s: &Stamp, middle: Pos2| -> [Pos2; 4] {
            let (sin, cos) = s.turn.to_radians().sin_cos();
            let half = s.size * tile.width() / 2.0;
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y): (f32, f32)| middle + vec2(x * cos - y * sin, x * sin + y * cos) * half)
        };
        let frame = |s: &Stamp, middle: Pos2, strong: bool| {
            let c = corners(s, middle);
            p.add(Shape::closed_line(c.to_vec(), Stroke::new(if strong { 3.0 } else { 2.5 }, Color32::from_black_alpha(if strong { 130 } else { 60 }))));
            p.add(Shape::closed_line(c.to_vec(), Stroke::new(if strong { 1.5 } else { 1.0 }, if strong { Color32::WHITE } else { Color32::from_white_alpha(130) })));
            // This side is up.
            if strong { let up = c[0].lerp(c[1], 0.5); p.circle(up, 4.0, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(160))); }
        };
        let middle = |s: &Stamp| tile.min + vec2(s.x, s.y) * tile.width();
        if hit.hovered() || self.held.is_some() || hit.has_focus() { for (k, s) in list.iter().enumerate() { frame(s, middle(s), self.chosen == Some(k) || over == Some(k)) } }
        if let Some(m) = mouse.filter(|_| hit.hovered() && over.is_none() && self.held.is_none() && list == before && list.len() < MOST) {
            // What a click would put here.
            let next = self.next(hand, place(m));
            let c = corners(&next, m);
            if let Some(t) = s.picture {
                let mut mesh = egui::Mesh::with_texture(t);
                for (c, uv) in c.iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) { mesh.vertices.push(egui::epaint::Vertex { pos: *c, uv: uv.into(), color: Color32::from_white_alpha(210) }) }
                mesh.indices = vec![0, 1, 2, 0, 2, 3];
                p.add(mesh);
            }
            frame(&next, m, false);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        } else if over.is_some() || self.held.is_some() { ui.ctx().set_cursor_icon(egui::CursorIcon::Move) }
        if done { Did::Done } else if full { Did::Full } else if list != before { Did::Changed(stamps::write(&list)) } else { Did::Nothing }
    }
}

/// Squares behind a see-through picture.
pub fn squares(p: &egui::Painter, r: Rect, step: f32) {
    p.rect_filled(r, 3.0, Color32::from_gray(214));
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let n = (r.width() / step).ceil() as i32;
    for y in 0..n { for x in 0..n { if (x + y) % 2 == 1 { p.rect_filled(Rect::from_min_size(r.min + vec2(x as f32, y as f32) * step, Vec2::splat(step)), 0.0, Color32::from_gray(180)); } } }
}
