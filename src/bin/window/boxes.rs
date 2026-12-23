//! The page where a material is put together from boxes and wires. What the boxes mean is in
//! `texmaker::blueprint`; here is how they look and how the mouse works on them.

use crate::parts::*;
use eframe::egui::{self, Align, Align2, Color32, FontId, Frame, Id, Layout, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, Vec2, pos2, vec2};
use egui::emath::TSTransform;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use texmaker::blueprint::{Block, Board, Edit, HEAD, In, KINDS, Kind, NARROWEST, OUT, PIC, ROW, Type, WIDE, WIDEST, Written, kind};
use texmaker::materials::{self, Entry, Material, Values};

/// A wire in the hand: the end that is fixed, and whether that is an output.
#[derive(Clone)]
struct Pull { end: (u32, String), out: bool }

struct Menu { at: Pos2, spot: Pos2, text: String, link: Option<Pull>, kinds: Vec<&'static Kind>, found: Option<(String, Vec<Entry>)>, new: bool }

/// Move the view to the boxes.
#[derive(PartialEq, Clone, Copy)]
pub enum Fit { No, /// As much as can still be read.
    Open, All,
    /// Only as far as needed to see this box.
    One(u32) }

#[derive(PartialEq, Clone, Copy)]
pub enum Change { No, /// Boxes only lie elsewhere.
    Moved, Look }

/// What the page asks the window to do.
pub enum Act { Say(String), Pick(u32), Paint(u32) }

pub struct Desk {
    pub board: Board,
    pub written: Written,
    /// The material that these boxes stand for.
    pub source: String,
    /// The settings, if this is only a box around a texture of the library.
    pub around: Option<Values>,
    pub changed: Change,
    pub fit: Fit,
    pub pics: HashMap<u32, (TextureHandle, Color32)>,
    pub chosen: HashSet<u32>,
    view: TSTransform,
    area: Rect,
    /// Which box lies on top of which.
    order: Vec<u32>,
    pull: Option<Pull>,
    menu: Option<Menu>,
    band: Option<Pos2>,
    /// The number that is being typed: box, value, text.
    typing: Option<(u32, String, String)>,
    /// How far the mouse is from the edge that it pulls, how the box lay when that began, and where all of them began.
    grip: (Vec2, Rect, Vec<(u32, Pos2)>),
}

/// What the page needs from the library.
pub struct Shelf<'a> { pub list: &'a [Arc<Material>], pub picture: &'a dyn Fn(&Material, usize) -> Option<(egui::TextureId, Rect)>, pub tint: Color32 }

const DARK: Color32 = Color32::from_rgb(0x3f, 0x3f, 0x3d);
const MIDDLE: Color32 = Color32::from_rgb(0x5b, 0x5b, 0x58);
const LIGHT: Color32 = Color32::from_rgb(0xb7, 0xb7, 0xb4);
const BODY: Color32 = Color32::from_rgb(0xdf, 0xdf, 0xde);
const GROUND: Color32 = Color32::from_rgb(0xbd, 0xbd, 0xbb);

/// Where on the bar a value stands, 0 to 1.
fn to_bar(x: f64, lo: f64, hi: f64, fine: bool) -> f64 {
    let t = if !fine { (x - lo) / (hi - lo) } else if lo > 0.0 { (x.max(lo) / lo).ln() / (hi / lo).ln() } else { ((x - lo) / (hi - lo)).max(0.0).cbrt() };
    t.clamp(0.0, 1.0)
}

fn from_bar(t: f64, lo: f64, hi: f64, fine: bool, step: f64) -> f64 {
    let x = if !fine { lo + (hi - lo) * t } else if lo > 0.0 { lo * (hi / lo).powf(t) } else { lo + (hi - lo) * t * t * t };
    if step > 0.0 { return ((x / step).round() * step).clamp((lo / step).ceil() * step, hi) }
    // No more digits than show a difference.
    let unit = if !fine { 10f64.powi(((hi - lo).log10().round() as i32) - 2) } else if x > 0.0 { 10f64.powi(x.log10().floor() as i32 - 1) } else { 1.0 };
    let x = (x / unit).round() * unit;
    ((x * 1e7).round() / 1e7).clamp(lo, hi)
}

fn shown(x: f64, percent: bool, step: f64) -> String {
    if step > 0.0 { return format!("{}", x.round()) }
    let x = if percent { x * 100.0 } else { x };
    let digits = if x == 0.0 || x.abs() >= 10.0 { 0 } else if x.abs() >= 1.0 { 1 } else { 2 };
    let s = format!("{x:.digits$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    format!("{}{}", s, if percent { "%" } else { "" })
}

impl Desk {
    pub fn new(board: Board, source: &str, around: Option<Values>) -> Desk {
        Desk {
            written: board.write(None), board, source: source.into(), around, changed: Change::No, fit: Fit::Open, pics: HashMap::new(), chosen: HashSet::new(), view: TSTransform::IDENTITY, area: Rect::ZERO,
            order: vec![], pull: None, menu: None, band: None, typing: None, grip: (Vec2::ZERO, Rect::ZERO, vec![]),
        }
    }

    /// Other boxes, seen from the same place.
    pub fn instead(&mut self, board: Board, source: &str, around: Option<Values>, fit: Fit) {
        let (view, area, pics, chosen) = (self.view, self.area, std::mem::take(&mut self.pics), std::mem::take(&mut self.chosen));
        *self = Desk { fit, view, area, pics, ..Desk::new(board, source, around) };
        self.chosen = chosen.into_iter().filter(|id| self.board.block(*id).is_some()).collect();
    }

    /// Where a new box fits when nothing says where it should go.
    pub fn free_spot(&self) -> [f32; 2] {
        let mid = self.view.inverse() * self.area.center() - vec2(WIDE / 2.0, 80.0);
        let mut p = mid;
        for _ in 0..40 {
            let r = Rect::from_min_size(p, vec2(WIDE, 220.0));
            let Some(b) = self.board.blocks.iter().find(|b| self.rect(b).expand(10.0).intersects(r)) else { break };
            p.y = self.rect(b).bottom() + 24.0;
        }
        [p.x, p.y]
    }

    /// Add a texture of the library as a box. The first one goes straight to the finished texture.
    pub fn add_texture(&mut self, name: &str, controls: &Values) {
        let id = self.board.add_texture(name, controls, self.free_spot());
        self.settled(id);
    }

    pub fn add_picture(&mut self, file: Option<&str>) -> u32 {
        // One that still waits for its picture gets it.
        if let Some(b) = self.board.blocks.iter_mut().find(|b| b.kind == "picture" && b.text("file").is_empty()) {
            let id = b.id;
            if let Some(f) = file { b.set("file", json!(f)); self.changed = Change::Look }
            self.chosen = HashSet::from([id]);
            self.fit = Fit::One(id);
            return id;
        }
        let id = self.board.add("picture", self.free_spot());
        if let Some(f) = file { self.board.block_mut(id).unwrap().set("file", json!(f)) }
        self.settled(id);
        id
    }

    fn settled(&mut self, id: u32) {
        let end = self.board.blocks.iter().find(|b| b.kind == "result").map(|b| b.id).unwrap_or(1);
        if !self.board.wires.iter().any(|w| w.to.0 == end) {
            let outs = &self.board.block(id).unwrap().kind().outs;
            for o in outs { if self.board.connect((id, o.name), (end, "surface")).is_ok() { break } }
        }
        self.chosen = HashSet::from([id]);
        self.changed = Change::Look;
        self.fit = Fit::One(id);
    }

    /// Lay a texture over what is there: in patches that grow by themselves, or where somebody
    /// paints it. Gives the box to paint in.
    pub fn lay_over(&mut self, name: &str, controls: &Values, paint: bool) -> Option<u32> {
        let end = self.board.blocks.iter().find(|b| b.kind == "result").map_or(1, |b| b.id);
        let Some(under) = self.board.wire_to(end, "surface").map(|w| w.from.clone()) else { self.add_texture(name, controls); return None };
        let at = Vec2::from(self.board.block(end).unwrap().at);
        let step = WIDE + 64.0;
        // The finished texture moves aside to make room.
        self.board.block_mut(end).unwrap().at = [at.x + step, at.y];
        let low = self.board.blocks.iter().filter(|b| b.at[0] < at.x + WIDE && b.at[0] + b.wide() > at.x - 2.0 * step && b.id != end).map(|b| self.rect(b).bottom()).fold(at.y, f32::max) + 30.0;
        let layer = self.board.add("layer", at.into());
        let over = self.board.add_texture(name, controls, [at.x - step, low]);
        let low = low + self.board.size(over)[1] + 26.0;
        let mask = self.board.add(if paint { "paint" } else { "cover" }, [at.x - step, low]);
        let mut wires = vec![((under.0, under.1.as_str()), (layer, "under")), ((over, "surface"), (layer, "over")), ((mask, "value"), (layer, "mask")), ((layer, "surface"), (end, "surface"))];
        if !paint {
            let clouds = self.board.add("noise", [at.x - 2.0 * step, low]);
            self.board.block_mut(clouds).unwrap().set("across", json!(4));
            wires.push(((clouds, "value"), (mask, "x")));
        }
        for (a, b) in wires { let _ = self.board.connect(a, b); }
        self.chosen = HashSet::from([over]);
        self.changed = Change::Look;
        self.fit = Fit::Open;
        paint.then_some(mask)
    }

    /// Stick something see-through on what is there. Gives the box that says where.
    pub fn stick_on(&mut self, name: &str, controls: &Values) -> Option<u32> {
        let end = self.board.blocks.iter().find(|b| b.kind == "result").map_or(1, |b| b.id);
        let Some(under) = self.board.wire_to(end, "surface").map(|w| w.from.clone()) else { self.add_texture(name, controls); return None };
        let at = Vec2::from(self.board.block(end).unwrap().at);
        let step = WIDE + 64.0;
        self.board.block_mut(end).unwrap().at = [at.x + step, at.y];
        let low = self.board.blocks.iter().filter(|b| b.at[0] < at.x + WIDE && b.at[0] + b.wide() > at.x - step && b.id != end).map(|b| self.rect(b).bottom()).fold(at.y, f32::max) + 30.0;
        let stick = self.board.add("stick", at.into());
        self.board.block_mut(stick).unwrap().set("places", serde_json::json!(""));
        let sticker = self.board.add_texture(name, controls, [at.x - step, low]);
        for (a, b) in [((under.0, under.1.as_str()), (stick, "under")), ((sticker, "surface"), (stick, "sticker")), ((stick, "surface"), (end, "surface"))] { let _ = self.board.connect(a, b); }
        self.chosen = HashSet::from([stick]);
        self.changed = Change::Look;
        self.fit = Fit::Open;
        Some(stick)
    }

    fn rect(&self, b: &Block) -> Rect { Rect::from_min_size(b.at.into(), self.board.size(b.id).into()) }

    /// Where a socket sits.
    fn socket(&self, b: &Block, name: &str, out: bool) -> Option<Pos2> {
        let at = Pos2::from(b.at);
        if out {
            let k = b.kind().outs.iter().position(|o| o.name == name)?;
            return Some(at + vec2(b.wide(), HEAD + 4.0 + (k as f32 + 0.5) * OUT));
        }
        let k = self.board.rows(b).0.iter().position(|i| i.name == name)?;
        Some(at + vec2(0.0, HEAD + self.board.top(b) + (k as f32 + 0.5) * ROW))
    }

    fn wire_color(&self, id: u32, give: Type) -> Option<Color32> {
        matches!(give, Type::Color | Type::Surface).then(|| self.board.block(id).filter(|b| matches!(b.kind, "color" | "tint")).and_then(|b| hex(&b.text("color"))).or_else(|| Some(self.pics.get(&id)?.1)).unwrap_or(Color32::from_gray(140)))
    }

    fn draw_wire(&self, p: &egui::Painter, a: Pos2, b: Pos2, id: u32, give: Type, faint: bool) {
        let far = ((b.x - a.x).abs() * 0.5).clamp(36.0, 160.0).max(if b.x < a.x { 90.0 } else { 0.0 });
        let (c, d) = (a + vec2(far, 0.0), b - vec2(far, 0.0));
        let points: Vec<Pos2> = (0..=28).map(|k| {
            let t = k as f32 / 28.0;
            let s = 1.0 - t;
            (a.to_vec2() * s * s * s + c.to_vec2() * 3.0 * s * s * t + d.to_vec2() * 3.0 * s * t * t + b.to_vec2() * t * t * t).to_pos2()
        }).collect();
        let ink = if faint { MIDDLE } else { INK };
        match (give, self.wire_color(id, give)) {
            (_, Some(c)) => {
                let w = if give == Type::Surface { 7.0 } else { 4.5 };
                p.add(Shape::line(points.clone(), Stroke::new(w, ink)));
                p.add(Shape::line(points, Stroke::new(w - 2.0, c)));
            }
            (Type::Place, _) => { p.extend(Shape::dashed_line(&points, Stroke::new(2.0, ink), 8.0, 5.0)); }
            (Type::Pieces, _) => { p.extend(Shape::dashed_line(&points, Stroke::new(3.0, ink), 2.5, 4.0)); }
            _ => { p.add(Shape::line(points, Stroke::new(if give == Type::Number { 1.3 } else { 2.2 }, ink))); }
        }
    }

    fn draw_socket(&self, p: &egui::Painter, at: Pos2, kind: Type, id: Option<u32>, full: bool, big: bool) {
        let r = if big { 7.5 } else { 5.5 };
        let line = Stroke::new(1.6, INK);
        let fill = if !full { BODY } else { id.and_then(|i| self.wire_color(i, kind)).unwrap_or(INK) };
        match kind {
            Type::Surface | Type::All => { p.rect(Rect::from_center_size(at, Vec2::splat(r * 2.0)), 2.5, fill, line, StrokeKind::Middle); }
            Type::Place => { p.add(Shape::convex_polygon(vec![at - vec2(0.0, r + 1.5), at + vec2(r + 1.5, 0.0), at + vec2(0.0, r + 1.5), at - vec2(r + 1.5, 0.0)], fill, line)); }
            Type::Pieces => { p.add(Shape::convex_polygon((0..6).map(|k| at + Vec2::angled(k as f32 * std::f32::consts::TAU / 6.0) * (r + 0.5)).collect(), fill, line)); }
            Type::Number => { p.circle(at, r - 1.5, fill, line); }
            _ => { p.circle(at, r, fill, line); }
        }
    }

    // ------------------------------------------------------------------ the page

    pub fn show(&mut self, ui: &mut Ui, shelf: &Shelf) -> Vec<Act> {
        let mut acts = vec![];
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        // A window of another size still shows the same boxes in the middle.
        if self.area.width() > 50.0 { self.view.translation += (area.center() - self.area.center()).round() }
        self.area = area;
        if self.fit != Fit::No && area.width() > 50.0 { self.fit_view(); self.fit = Fit::No }
        self.order.retain(|id| self.board.block(*id).is_some());
        for b in &self.board.blocks { if !self.order.contains(&b.id) { self.order.push(b.id) } }

        ui.painter().rect_filled(area, 0.0, GROUND);
        let layer = egui::LayerId::new(ui.layer_id().order, ui.scope_id().with("board"));
        ui.ctx().set_sublayer(ui.layer_id(), layer);
        let shift = ui.input(|i| i.modifiers.shift);
        let seen = self.view.inverse() * area;
        let mut inner = ui.new_child(UiBuilder::new().layer_id(layer).max_rect(seen));
        inner.set_clip_rect(seen.intersect(self.view.inverse() * ui.clip_rect()));
        inner.ctx().set_transform_layer(layer, self.view);
        let mut back = inner.interact(seen, Id::unique("board"), Sense::click_and_drag());
        let mut buttons = egui::DragPanButtons::SECONDARY | egui::DragPanButtons::MIDDLE;
        if !shift && self.band.is_none() { buttons |= egui::DragPanButtons::PRIMARY }
        egui::Scene::new().zoom_range(0.15..=2.5).scroll_zooms(true).drag_pan_buttons(buttons).register_pan_and_zoom(&inner, &mut back, &mut self.view);
        // Nobody gets lost: a part of the boxes always stays in view.
        if let Some(all) = self.board.blocks.iter().map(|b| self.rect(b)).reduce(|a, b| a.union(b)) {
            let (r, a) = (self.view * all, area.shrink2(area.size().min(vec2(200.0, 200.0)) / 2.0));
            self.view.translation += vec2((a.left() - r.right()).max(0.0) - (r.left() - a.right()).max(0.0), (a.top() - r.bottom()).max(0.0) - (r.top() - a.bottom()).max(0.0));
        }
        let view = self.view;
        inner.set_clip_rect(view.inverse() * area.intersect(ui.clip_rect()));
        inner.ctx().set_transform_layer(layer, view);
        let ui = &mut inner;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        let mouse = ui.ctx().pointer_latest_pos().map(|p| view.inverse() * p);

        self.grid(ui);
        self.keys(ui);

        // Wires lie under the boxes, those in use darker than the rest.
        let used = self.board.used();
        for w in &self.board.wires {
            let (Some(a), Some(b)) = (self.board.block(w.from.0), self.board.block(w.to.0)) else { continue };
            let (Some(p), Some(q)) = (self.socket(a, &w.from.1, true), self.socket(b, &w.to.1, false)) else { continue };
            self.draw_wire(ui.painter(), p, q, a.id, self.board.gives(a.id, &w.from.1).unwrap_or(Type::Grey), !used.contains(&b.id));
        }
        for id in self.order.clone() { if let Some(b) = self.board.block(id).cloned() { self.block(ui, &b, used.contains(&id), shelf, &mut acts) } }

        // A wire in the hand.
        if let (Some(pull), Some(m)) = (self.pull.clone(), mouse) {
            if let Some(b) = self.board.block(pull.end.0) && let Some(p) = self.socket(b, &pull.end.1, pull.out) {
                let give = if pull.out { self.board.gives(b.id, &pull.end.1) } else { b.ins().iter().find(|i| i.name == pull.end.1).and_then(|i| i.kind) }.unwrap_or(Type::Grey);
                let (from, to) = if pull.out { (p, m) } else { (m, p) };
                self.draw_wire(ui.painter(), from, to, b.id, if pull.out { give } else { Type::Grey }, false);
            }
            if !ui.input(|i| i.pointer.any_down()) { self.pull = None; self.let_go(pull, m, &mut acts) }
        }

        // Shift and drag puts a frame around boxes.
        if back.drag_started_by(egui::PointerButton::Primary) && shift { self.band = mouse }
        if let (Some(a), Some(b)) = (self.band, mouse) {
            let r = Rect::from_two_pos(a, b);
            ui.painter().rect(r, 2.0, Color32::from_black_alpha(20), Stroke::new(1.5 / view.scaling, INK), StrokeKind::Middle);
            self.chosen = self.board.blocks.iter().filter(|x| self.rect(x).intersects(r)).map(|b| b.id).collect();
            if !ui.input(|i| i.pointer.any_down()) { self.band = None }
        } else if back.clicked() { self.chosen.clear(); ui.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f) }) }
        if (back.secondary_clicked() || back.double_clicked()) && let Some(m) = mouse { self.open_menu(m, None) }
        let ctx = ui.ctx().clone();
        self.menu(&ctx, shelf);
        acts
    }

    fn grid(&self, ui: &Ui) {
        let r = ui.clip_rect();
        let step = if self.view.scaling < 0.45 { 160.0 } else { 40.0 };
        let line = Stroke::new(1.0 / self.view.scaling, Color32::from_black_alpha(14));
        let mut x = (r.left() / step).ceil() * step;
        while x < r.right() { ui.painter().vline(x, r.y_range(), line); x += step }
        let mut y = (r.top() / step).ceil() * step;
        while y < r.bottom() { ui.painter().hline(r.x_range(), y, line); y += step }
    }

    fn keys(&mut self, ui: &Ui) {
        if self.menu.is_some() || ui.ctx().text_edit_focused() || !ui.input(|i| i.pointer.hover_pos().is_some_and(|p| self.area.contains(p))) && self.chosen.is_empty() { return }
        use egui::{Event, Key, Modifiers};
        let press = |m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
        if press(Modifiers::NONE, Key::Delete) || press(Modifiers::NONE, Key::Backspace) { self.remove_chosen() }
        if press(Modifiers::COMMAND, Key::D) { self.double_chosen() }
        if press(Modifiers::COMMAND, Key::A) { self.chosen = self.board.blocks.iter().map(|b| b.id).collect() }
        if press(Modifiers::NONE, Key::F) { self.fit = Fit::All }
        let events: Vec<Event> = ui.input(|i| i.events.iter().filter(|e| matches!(e, Event::Copy | Event::Cut | Event::Paste(_))).cloned().collect());
        for e in events {
            match e {
                Event::Copy if !self.chosen.is_empty() => ui.ctx().copy_text(self.board.copy(&self.chosen)),
                Event::Cut if !self.chosen.is_empty() => { ui.ctx().copy_text(self.board.copy(&self.chosen)); self.remove_chosen() }
                Event::Paste(text) => if let Some(part) = Board::from_copy(&text) {
                    let first = part.blocks.iter().filter(|b| b.kind != "result").map(|b| Vec2::from(b.at)).reduce(|a, b| a.min(b)).unwrap_or_default();
                    let to = ui.ctx().pointer_latest_pos().filter(|p| self.area.contains(*p)).map_or(self.free_spot().into(), |p| self.view.inverse() * p);
                    let by = to.to_vec2() - first;
                    self.chosen = self.board.paste(&part, [by.x, by.y]);
                    self.changed = Change::Look;
                },
                _ => {}
            }
        }
    }

    fn remove_chosen(&mut self) { if !self.chosen.is_empty() { self.board.remove(&self.chosen); self.chosen.clear(); self.changed = Change::Look } }
    fn double_chosen(&mut self) { if !self.chosen.is_empty() { self.chosen = self.board.double(&self.chosen); self.changed = Change::Look } }

    pub fn tidy(&mut self) { self.board.tidy(); self.changed = Change::Moved; self.fit = Fit::Open }

    fn fit_view(&mut self) {
        if let Fit::One(id) = self.fit {
            let Some(b) = self.board.block(id) else { return };
            let (r, a) = (self.view * self.rect(b), self.area.shrink(24.0));
            let by = |lo: f32, hi: f32, a: f32, b: f32| if lo < a { a - lo } else if hi > b { (b - hi).max(a - lo) } else { 0.0 };
            self.view.translation += vec2(by(r.left(), r.right(), a.left(), a.right()), by(r.top(), r.bottom(), a.top(), a.bottom()));
            return;
        }
        let all = self.board.blocks.iter().map(|b| self.rect(b)).reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO).expand(36.0);
        let least = if self.fit == Fit::All { 0.15 } else { 0.5 };
        let k = (self.area.size() / all.size()).min_elem().clamp(least, 1.0);
        // What does not fit is cut off on the far side of the finished texture.
        let mid = pos2(all.center().x.max(all.right() - self.area.width() / 2.0 / k), all.center().y.min(all.top() + self.area.height() / 2.0 / k));
        self.view = TSTransform::new(self.area.center().to_vec2() - mid.to_vec2() * k, k);
    }

    // ------------------------------------------------------------------- wires

    /// Where a wire is let go: on a socket, on a box, or on nothing.
    fn let_go(&mut self, pull: Pull, at: Pos2, acts: &mut Vec<Act>) {
        let Some(id) = self.order.iter().rev().copied().find(|id| self.board.block(*id).is_some_and(|b| self.rect(b).expand2(vec2(14.0, 0.0)).contains(at))) else { return self.open_menu(at, Some(pull)) };
        if id == pull.end.0 { return }
        let b = self.board.block(id).unwrap().clone();
        let (from, to) = if pull.out {
            // The row under the mouse, else the first free socket that takes it.
            let y = at.y - b.at[1] - HEAD - self.board.top(&b);
            let row = if y >= 0.0 { self.board.rows(&b).0.get((y / ROW) as usize).filter(|i| i.kind.is_some()).map(|i| i.name.to_string()) } else { None };
            let Some(to) = row.or_else(|| self.board.open_input((pull.end.0, &pull.end.1), id)) else {
                let give = self.board.gives(pull.end.0, &pull.end.1).unwrap_or(Type::Grey);
                return acts.push(Act::Say(format!("{} has nothing that takes {}.", b.title(), give.name())));
            };
            (pull.end, (id, to))
        } else {
            let outs = &b.kind().outs;
            let k = ((at.y - b.at[1] - HEAD - 4.0) / OUT).floor();
            let under = if k >= 0.0 { outs.get(k as usize) } else { None };
            let fits = |o: &&texmaker::blueprint::Out| self.board.fits((id, o.name), (pull.end.0, &pull.end.1)).is_ok();
            let Some(o) = under.filter(|_| at.x > b.at[0] + b.wide() * 0.4).or_else(|| outs.iter().find(fits)).or(outs.first()) else { return acts.push(Act::Say(format!("{} gives nothing.", b.title()))) };
            ((id, o.name.to_string()), pull.end)
        };
        self.connect(&from, &to, acts);
    }

    fn connect(&mut self, from: &(u32, String), to: &(u32, String), acts: &mut Vec<Act>) {
        let before = self.board.clone();
        if let Err(e) = self.board.connect((from.0, &from.1), (to.0, &to.1)) { return acts.push(Act::Say(e)) }
        // Some settings of a texture must be one number. The code itself knows which.
        let w = self.board.write(None);
        if let Ok(m) = Material::new("board", &w.source) && let Ok(c) = m.resolve(&w.controls) && let Err(f) = m.check(&c) && let Some((id, text)) = self.board.explain(&w, &f) && id == to.0 {
            self.board = before;
            return acts.push(Act::Say(text));
        }
        self.changed = Change::Look;
    }

    // ------------------------------------------------------------------- a box

    fn block(&mut self, ui: &mut Ui, b: &Block, used: bool, shelf: &Shelf, acts: &mut Vec<Act>) {
        let r = self.rect(b);
        if !ui.clip_rect().intersects(r.expand(24.0)) && !self.chosen.contains(&b.id) { return }
        let id = Id::unique(("box", b.id));
        let title = b.title();
        let hit = ui.interact(r, id, Sense::click_and_drag());
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, &title));
        if hit.is_pointer_button_down_on() || hit.clicked() || hit.drag_started() { self.order.retain(|x| *x != b.id); self.order.push(b.id) }
        if hit.clicked() || hit.drag_started() || hit.secondary_clicked() {
            let more = ui.input(|i| i.modifiers.shift || i.modifiers.command);
            if more && hit.clicked() { if !self.chosen.remove(&b.id) { self.chosen.insert(b.id); } } else if !self.chosen.contains(&b.id) { self.chosen = HashSet::from([b.id]) }
        }
        if hit.dragged_by(egui::PointerButton::Primary) {
            let d = hit.drag_delta();
            for x in self.chosen.clone() { if let Some(x) = self.board.block_mut(x) { x.at = [x.at[0] + d.x, x.at[1] + d.y] } }
            if d != Vec2::ZERO && self.changed == Change::No { self.changed = Change::Moved }
        }
        hit.context_menu(|ui| {
            if b.kind != "result" {
                if ui.button("Copy it beside").clicked() { self.double_chosen() }
                if ui.button("Remove").clicked() { self.remove_chosen() }
            }
            if self.board.wires.iter().any(|w| w.from.0 == b.id || w.to.0 == b.id) && ui.button("Take off all wires").clicked() { self.board.wires.retain(|w| w.from.0 != b.id && w.to.0 != b.id); self.changed = Change::Look }
            if ui.button(if b.open == 0 { "Unfold" } else { "Fold up" }).clicked() { self.open(b, if b.open == 0 { 1 } else { 0 }) }
            if b.size != [0.0; 2] && ui.button("Back to its usual size").clicked() { self.resize(b.id, [0.0; 2]) }
        });
        let wide = b.wide();
        let pulled = self.edges(ui, b, r, &title);

        // The card.
        let chosen = self.chosen.contains(&b.id);
        let p = ui.painter();
        p.rect_filled(r.translate(vec2(0.0, 3.0)).expand(1.0), 7.0, Color32::from_black_alpha(34));
        p.rect_filled(r, 6.0, if b.kind == "note" { FIELD } else { BODY });
        let (fill, on) = match (b.kind, b.kind().group) { ("result", _) => (INK, Color32::WHITE), (_, "Surfaces") => (DARK, Color32::WHITE), (_, "Patterns") => (MIDDLE, Color32::WHITE), (_, "Settings") => (FIELD, INK), _ => (LIGHT, INK) };
        let top = Rect::from_min_size(r.min, vec2(wide, HEAD));
        p.rect_filled(top, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, fill);
        let name = p.layout(title.clone(), head(15.5), on, f32::INFINITY);
        p.with_clip_rect(Rect::from_min_max(top.min, top.max - vec2(30.0, 0.0)).intersect(ui.clip_rect())).galley(pos2(top.left() + 11.0, top.center().y - name.size().y / 2.0), name, on);
        let wrong = self.written.wrong.iter().find(|w| w.0 == b.id).map(|w| w.1.clone());
        p.rect_stroke(r, 6.0, if wrong.is_some() { Stroke::new(2.5, BAD) } else if chosen { Stroke::new(2.5, INK) } else { Stroke::new(1.0, Color32::from_black_alpha(90)) }, StrokeKind::Outside);

        // Folding.
        let arrow = Rect::from_center_size(pos2(top.right() - 16.0, top.center().y), Vec2::splat(24.0));
        let fold = ui.interact(arrow, id.with("fold"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if b.open == 0 { "Unfold" } else { "Fold up" });
        fold.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Fold {title}")));
        let c = arrow.center();
        let points = if b.open == 0 { vec![c + vec2(-3.0, -5.0), c + vec2(4.0, 0.0), c + vec2(-3.0, 5.0)] } else { vec![c + vec2(-5.0, -3.0), c + vec2(5.0, -3.0), c + vec2(0.0, 4.0)] };
        ui.painter().add(Shape::convex_polygon(points, if fold.hovered() { on } else { on.gamma_multiply(0.7) }, Stroke::NONE));
        if fold.clicked() { self.open(b, if b.open == 0 { 1 } else { 0 }) }
        if hit.hovered() && ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| top.contains(self.view.inverse() * p)) { hit.clone().on_hover_text_at_pointer(b.material().and_then(Result::ok).map_or(b.kind().about.to_string(), |m| m.program.about.clone())); }

        // The corner that makes it larger.
        if b.open > 0 {
            let c = r.max - vec2(4.0, 4.0);
            for k in [4.0, 8.0] { ui.painter().line_segment([c - vec2(k, 0.0), c - vec2(0.0, k)], Stroke::new(1.5, if pulled { INK } else if hit.hovered() || chosen { SOFT } else { LINE })); }
        }
        if pulled { ui.painter().rect_stroke(r, 6.0, Stroke::new(2.0, INK), StrokeKind::Outside); }

        if b.kind == "note" { if b.open > 0 { self.note(ui, b, r) } return }

        // What it gives, with a picture of it.
        if Board::has_picture(b) {
            let pic = Rect::from_min_size(r.min + vec2(11.0, HEAD + 8.0), Vec2::splat(b.pic()));
            if let Some((t, _)) = self.pics.get(&b.id) { crate::stick::squares(ui.painter(), pic, pic.width() / 8.0); egui::Image::from_texture(egui::load::SizedTexture::new(t.id(), pic.size())).corner_radius(3).paint_at(ui, pic) } else { ui.painter().rect_filled(pic, 3.0, LIGHT); }
            ui.painter().rect_stroke(pic, 3.0, Stroke::new(1.0, Color32::from_black_alpha(70)), StrokeKind::Inside);
        }
        for o in &b.kind().outs {
            let at = self.socket(b, o.name, true).unwrap();
            let give = self.board.gives(b.id, o.name).unwrap_or(o.kind);
            ui.painter().text(at - vec2(14.0, 0.0), Align2::RIGHT_CENTER, o.title, FontId::proportional(13.0), if used { INK } else { SOFT });
            self.plug(ui, b, o.name, true, give, at, o.title);
        }

        // What goes in.
        let (rows, hidden) = self.board.rows(b);
        for (k, i) in rows.iter().enumerate() {
            let row = Rect::from_min_size(pos2(r.left(), r.top() + HEAD + self.board.top(b) + k as f32 * ROW), vec2(wide, ROW));
            let wire = self.board.wire_to(b.id, &i.name).cloned();
            self.row(ui, b, i, row, wire.is_some(), shelf, acts);
            if let Some(kind) = i.kind {
                let kind = wire.and_then(|w| self.board.gives(w.from.0, &w.from.1)).filter(|g| kind == Type::Any || kind == Type::All || *g == kind).unwrap_or(kind);
                self.plug(ui, b, &i.name, false, kind, pos2(row.left(), row.center().y), &i.title);
            }
        }
        if hidden || b.open == 2 && b.ins().iter().any(|i| i.more) {
            let row = Rect::from_min_size(pos2(r.left() + 11.0, r.bottom() - 6.0 - ROW), vec2(wide - 22.0, ROW));
            if b.open == 1 {
                let n = b.ins().len() - rows.len();
                let more = ui.interact(row, id.with("more"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{n} more settings of {title}")));
                ui.painter().text(row.center(), Align2::CENTER_CENTER, format!("{n} more"), FontId::proportional(12.5), if more.hovered() { INK } else { SOFT });
                if more.clicked() { self.open(b, 2) }
            } else if hidden {
                let less = ui.interact(row, id.with("less"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                less.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Fewer settings of {title}")));
                ui.painter().text(row.center(), Align2::CENTER_CENTER, "Fewer", FontId::proportional(12.5), if less.hovered() { INK } else { SOFT });
                if less.clicked() { self.open(b, 1) }
            }
        }
        if let Some(e) = wrong {
            let text = ui.painter().layout(e, FontId::proportional(13.0), Color32::WHITE, wide - 20.0);
            let at = r.left_bottom() + vec2(0.0, 6.0);
            ui.painter().rect_filled(Rect::from_min_size(at, vec2(wide, text.size().y + 12.0)), 4.0, BAD);
            ui.painter().galley(at + vec2(10.0, 6.0), text, Color32::WHITE);
        }
    }

    fn open(&mut self, b: &Block, how: u8) { if let Some(b) = self.board.block_mut(b.id) { b.open = how; if self.changed == Change::No { self.changed = Change::Moved } } }

    fn resize(&mut self, id: u32, size: [f32; 2]) {
        let Some(b) = self.board.block_mut(id) else { return };
        if b.size != size { b.size = size; if self.changed == Change::No { self.changed = Change::Moved } }
    }

    /// The right edge makes a box wider, the corner below also its picture larger. Says whether the mouse is there.
    fn edges(&mut self, ui: &mut Ui, b: &Block, r: Rect, title: &str) -> bool {
        let mut at_work = false;
        let picture = Board::has_picture(b) || b.kind == "note" && b.open > 0;
        for corner in [false, true] {
            if corner && b.open == 0 { continue }
            let zone = if corner { Rect::from_min_max(r.max - Vec2::splat(13.0), r.max + Vec2::splat(6.0)) } else { Rect::from_min_max(pos2(r.right() - 5.0, r.top() + HEAD), pos2(r.right() + 6.0, r.bottom())) };
            if zone.height() < 1.0 { continue }
            let hit = ui.interact(zone, Id::unique(("edge", b.id, corner)), Sense::click_and_drag()).on_hover_cursor(if corner { egui::CursorIcon::ResizeNwSe } else { egui::CursorIcon::ResizeHorizontal });
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, format!("{} of {title}", if corner { "Size" } else { "Width" })));
            at_work |= hit.hovered() || hit.dragged();
            if hit.double_clicked() { self.resize(b.id, [0.0; 2]); continue }
            let Some(m) = hit.interact_pointer_pos() else { continue };
            if hit.drag_started_by(egui::PointerButton::Primary) { let first = ui.input(|i| i.pointer.press_origin()).map_or(m, |p| self.view.inverse() * p); self.grip = (r.max - first, r, self.board.blocks.iter().filter(|x| x.id != b.id).map(|x| (x.id, x.at.into())).collect()) }
            if hit.dragged_by(egui::PointerButton::Primary) {
                let to = m + self.grip.0 - r.min;
                let w = to.x.clamp(NARROWEST, WIDEST).round();
                // What is not picture or text keeps its height.
                let rest = r.height() - if b.kind == "note" { b.text_height() } else { b.pic() };
                let h = if corner && picture { (to.y - rest).clamp(if b.kind == "note" { ROW } else { PIC / 2.0 }, WIDEST).round() } else { b.size[1] };
                // Beside the names there is a little room to spare, that is not yet a larger picture.
                let h = if corner && b.kind != "note" && h > PIC && h + 14.0 < b.kind().outs.len() as f32 * OUT + 9.0 { PIC } else { h };
                // Pulled down only, a picture still needs its room to the side.

                let w = if corner && b.kind != "note" && picture { w.max((h + WIDE - PIC).min(WIDEST)) } else { w };
                self.resize(b.id, [w, h]);
                self.make_room(b.id);
            }
        }
        at_work
    }

    /// What lies to the right of a box that grows moves on, and so does what lies below it. It comes
    /// back as far as it was if the box shrinks again before the mouse lets go.
    fn make_room(&mut self, id: u32) {
        let Some(new) = self.board.block(id).map(|b| self.rect(b)) else { return };
        let (_, old, starts) = &self.grip;
        let rects: Vec<(u32, Rect)> = starts.iter().filter_map(|(x, at)| Some((*x, Rect::from_min_size(*at, self.board.block(*x).map(|b| self.rect(b).size())?)))).collect();
        let need = |gap: f32, from: f32, to: f32| (to + gap.clamp(0.0, 40.0) - from - gap).max(0.0);
        let right = rects.iter().filter(|(_, r)| r.left() >= old.right() && r.top() < new.bottom() && r.bottom() > new.top()).map(|(_, r)| need(r.left() - old.right(), old.right(), new.right())).fold(0.0, f32::max);
        let below = rects.iter().filter(|(_, r)| r.top() >= old.bottom() && r.left() < new.right() && r.right() > new.left() && r.left() < old.right()).map(|(_, r)| need(r.top() - old.bottom(), old.bottom(), new.bottom())).fold(0.0, f32::max);
        for (x, r) in rects {
            let mut at = r.min;
            if r.left() >= old.right() { at.x += right } else if r.top() >= old.bottom() && r.right() > new.left() { at.y += below }
            if let Some(b) = self.board.block_mut(x) { b.at = at.round().into() }
        }
    }


    /// How many pixels the pictures in the boxes need.
    pub fn pixels(&self) -> usize {
        let most = self.board.blocks.iter().filter(|b| Board::has_picture(b)).map(Block::pic).fold(0.0, f32::max);
        if most > 300.0 { 512 } else if most > 140.0 { 256 } else { 128 }
    }

    fn note(&mut self, ui: &mut Ui, b: &Block, r: Rect) {

        let mut text = b.values.get("text").and_then(Value::as_str).unwrap_or_default().to_string();
        let inside = Rect::from_min_max(r.min + vec2(8.0, HEAD + 4.0), r.max - vec2(8.0, 6.0));
        ui.scope_builder(UiBuilder::new().max_rect(inside).id_salt(("note", b.id)), |ui| {
            let e = ui.add_sized(inside.size(), egui::TextEdit::multiline(&mut text).hint_text("Write something").font(FontId::proportional(14.0)).frame(Frame::NONE).char_limit(300));
            if e.changed() { self.board.block_mut(b.id).unwrap().set("text", json!(text)); if self.changed == Change::No { self.changed = Change::Moved } }
        });
    }

    /// A socket: drag from it to connect.
    fn plug(&mut self, ui: &mut Ui, b: &Block, name: &str, out: bool, kind: Type, at: Pos2, title: &str) {
        let hit = ui.interact(Rect::from_center_size(at, vec2(26.0, 22.0)), Id::unique(("plug", b.id, name, out)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Crosshair);
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {title} of {}", if out { "Output" } else { "Input" }, b.title())));
        let wire = if out { None } else { self.board.wire_to(b.id, name).cloned() };
        let full = wire.is_some() || out && self.board.wires.iter().any(|w| w.from.0 == b.id && w.from.1 == name);
        if hit.drag_started_by(egui::PointerButton::Primary) {
            if let Some(w) = &wire { self.pull = Some(Pull { end: w.from.clone(), out: true }); self.board.wires.retain(|x| x != w); self.board.check(); self.changed = Change::Look }
            else { self.pull = Some(Pull { end: (b.id, name.into()), out }) }
        }
        hit.context_menu(|ui| {
            if full && ui.button(if out { "Take off its wires" } else { "Take off the wire" }).clicked() {
                self.board.wires.retain(|w| if out { !(w.from.0 == b.id && w.from.1 == name) } else { !(w.to.0 == b.id && w.to.1 == name) });
                self.board.check();
                self.changed = Change::Look;
            }
            if !out && !full && let Some(i) = b.ins().iter().find(|i| i.name == name) { self.promote_button(ui, b, i) }
        });
        // While a wire is in the hand, the sockets that take it stand out.
        let fits = self.pull.as_ref().is_some_and(|p| p.out != out && p.end.0 != b.id && if out { self.board.fits((b.id, name), (p.end.0, &p.end.1)) } else { self.board.fits((p.end.0, &p.end.1), (b.id, name)) }.is_ok());
        if fits { ui.painter().circle_filled(at, 11.0, Color32::from_white_alpha(200)); }
        let from = if out { Some(b.id) } else { wire.map(|w| w.from.0) };
        self.draw_socket(ui.painter(), at, kind, from, full, fits || hit.hovered());
        if self.pull.is_none() { hit.on_hover_text(format!("{title}: {}", if out { format!("gives {}", kind.name()) } else { format!("takes {}", kind.name()) })); }
    }

    /// Make a slider for the Settings page out of a value.
    fn promote_button(&mut self, ui: &mut Ui, b: &Block, i: &In) {
        if i.kind.is_none() || matches!(i.edit, Edit::Nothing) || !ui.button("Make it a setting").on_hover_text("Adds a box with its own slider on the Settings page").clicked() { return }
        let at = [b.at[0] - WIDE - 70.0, b.at[1] + HEAD];
        let (kind, sets): (&'static str, Vec<(&str, Value)>) = match &i.edit {
            Edit::Color { .. } => ("tint", vec![("color", json!(b.text(&i.name)))]),
            Edit::Bar { lo, hi, step, .. } if *step >= 1.0 => ("whole", vec![("lo", json!(lo)), ("hi", json!(hi)), ("value", json!(b.number(&i.name)))]),
            Edit::Bar { lo, hi, .. } => {
                // Room around the present value, so that the whole length of the slider is of use.
                let x = b.number(&i.name);
                let hi = if hi - lo <= 1.001 && *hi >= 0.99 || x <= *lo { *hi } else { (x * 2.5).min(*hi) };
                ("slider", vec![("lo", json!(lo)), ("hi", json!(hi)), ("value", json!((((x - lo) / (hi - lo)).clamp(0.0, 1.0) * 1000.0).round() / 1000.0))])
            }
            _ => return,
        };
        let id = self.board.add(kind, at);
        let n = self.board.block_mut(id).unwrap();
        n.set("name", json!(if b.kind == "library" { i.title.to_string() } else { format!("{} {}", b.title(), i.title.to_lowercase()) }));
        for (k, v) in sets { n.set(k, v) }
        let out = n.kind().outs[0].name;
        let _ = self.board.connect((id, out), (b.id, &i.name));
        self.chosen = HashSet::from([id]);
        self.changed = Change::Look;
    }

    /// One line of a box: a value to set, or just its name.
    fn row(&mut self, ui: &mut Ui, b: &Block, i: &In, row: Rect, wired: bool, shelf: &Shelf, acts: &mut Vec<Act>) {
        let r = row.shrink2(vec2(11.0, 2.0));
        let font = FontId::proportional(13.0);
        let id = Id::unique(("value", b.id, i.name.to_string()));
        let mut new = None;
        let name = |ui: &Ui, wide: f32| { ui.painter().with_clip_rect(Rect::from_min_size(r.min, vec2(wide, r.height())).intersect(ui.clip_rect())).text(pos2(r.left() + 3.0, r.center().y), Align2::LEFT_CENTER, &i.title, font.clone(), INK); };
        if wired || i.edit == Edit::Nothing {
            name(ui, r.width());
            if !i.about.is_empty() { ui.interact(r, id, Sense::hover()).on_hover_text(&*i.about); }
            return;
        }
        match &i.edit {
            Edit::Nothing => {}
            Edit::Bar { lo, hi, step, fine, percent, .. } => {
                let x = b.number(&i.name);
                if self.typing.as_ref().is_some_and(|t| t.0 == b.id && t.1 == i.name) { new = self.type_number(ui, r, id, *percent, if b.kind == "slider" && i.name != "value" { (f64::MIN, f64::MAX) } else { (*lo, *hi) }, *step); }
                else {
                    let hit = ui.interact(r, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                    hit.widget_info(|| egui::WidgetInfo::slider(true, x, &*i.title));
                    let p = ui.painter();
                    p.rect_filled(r, 4.0, FIELD);
                    let t = to_bar(x, *lo, *hi, *fine) as f32;
                    // A bar that can go below 0 grows from where 0 is.
                    let zero = if *lo < 0.0 { to_bar(0.0, *lo, *hi, *fine) as f32 } else { 0.0 };
                    let (a, c) = (zero.min(t), zero.max(t));
                    if c > a { p.rect_filled(Rect::from_min_max(pos2(r.left() + a * r.width(), r.top()), pos2(r.left() + c * r.width(), r.bottom())), 4.0, shelf.tint.lerp_to_gamma(FIELD, 0.55)); }
                    p.vline(r.left() + t.clamp(0.005, 0.995) * r.width(), r.y_range(), Stroke::new(2.0, INK));
                    p.rect_stroke(r, 4.0, Stroke::new(if hit.has_focus() { 2.0 } else { 1.0 }, if hit.hovered() || hit.has_focus() { INK } else { LINE }), StrokeKind::Inside);
                    p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, &i.title, font.clone(), INK);
                    p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, shown(x, *percent, *step), font.clone(), INK);
                    if (hit.dragged_by(egui::PointerButton::Primary) || hit.clicked()) && let Some(m) = hit.interact_pointer_pos() { new = Some(json!(from_bar(((m.x - r.left()) / r.width()).clamp(0.0, 1.0) as f64, *lo, *hi, *fine, *step))) }
                    if hit.has_focus() {
                        ui.memory_mut(|m| m.set_focus_lock_filter(hit.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
                        let by = ui.input(|k| k.num_presses(egui::Key::ArrowRight) as f64 - k.num_presses(egui::Key::ArrowLeft) as f64);
                        if by != 0.0 { new = Some(json!(if *step > 0.0 { (x + by * step).clamp(*lo, *hi) } else { from_bar((to_bar(x, *lo, *hi, *fine) + by * 0.02).clamp(0.0, 1.0), *lo, *hi, *fine, *step) })) }
                    }
                    if hit.double_clicked() || hit.has_focus() && ui.input(|k| k.key_pressed(egui::Key::Enter)) { self.typing = Some((b.id, i.name.to_string(), shown(x, *percent, *step).trim_end_matches('%').into())); new = None }
                    hit.context_menu(|ui| {
                        if ui.button("Type a number").clicked() { self.typing = Some((b.id, i.name.to_string(), shown(x, *percent, *step).trim_end_matches('%').into())) }
                        if b.values.contains_key(&*i.name) && ui.button("Back to how it was").clicked() { self.board.block_mut(b.id).unwrap().values.remove(&*i.name); self.changed = Change::Look }
                        self.promote_button(ui, b, i);
                    });
                    if !hit.dragged() { hit.on_hover_text(format!("{}{}Double-click to type a number, right-click for more.", i.about, if i.about.is_empty() { "" } else if i.about.ends_with('.') { " " } else { ". " })); }
                }
            }
            Edit::Color { .. } => {
                name(ui, r.width() - 84.0);
                let now = b.text(&i.name);
                let mut c = hex(&now).map_or([128; 3], |c| [c.r(), c.g(), c.b()]);
                let well = Rect::from_min_max(pos2(r.right() - 78.0, r.top()), r.max);
                let changed = ui.scope_builder(UiBuilder::new().max_rect(well).id_salt(id), |ui| color(ui, &i.title, &mut c, well.size())).inner;
                if changed { new = Some(json!(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))) }
            }
            Edit::Choice { options } => {
                name(ui, 84.0);
                let now = b.text(&i.name);
                let at = Rect::from_min_max(pos2(r.left() + 78.0, r.top()), r.max);
                let labels: Vec<String> = options.iter().map(|o| nice(o)).collect();
                let mut k = options.iter().position(|o| **o == *now).unwrap_or(0);
                let was = k;
                ui.scope_builder(UiBuilder::new().max_rect(at).layout(Layout::left_to_right(Align::Center)).id_salt(id), |ui| {
                    ui.spacing_mut().interact_size.y = at.height();
                    ui.spacing_mut().button_padding = vec2(8.0, 2.0);
                    ui.style_mut().override_font_id = Some(font.clone());
                    egui::ComboBox::from_id_salt(id).width(at.width()).show_index(ui, &mut k, options.len(), |k| labels[k].clone()).on_hover_text(&*i.about);
                });
                if k != was { new = Some(json!(&*options[k])) }
            }
            Edit::Text { .. } => {
                name(ui, 60.0);
                let at = Rect::from_min_max(pos2(r.left() + 56.0, r.top()), r.max);
                let mut text = b.text(&i.name);
                ui.scope_builder(UiBuilder::new().max_rect(at).id_salt(id), |ui| {
                    let e = ui.add_sized(at.size(), egui::TextEdit::singleline(&mut text).font(font.clone()).margin(Margin::symmetric(7, 3)).char_limit(40));
                    e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &*i.title));
                    if e.changed() { new = Some(json!(text)) }
                });
            }
            Edit::Strokes | Edit::Stamps => {
                let text = b.text(&i.name);
                let text = if let Edit::Stamps = i.edit { match texmaker::stamps::read(&text).map_or(0, |s| s.len()) { 0 => "Click where it goes".into(), 1 => "Move it, or add more".into(), n => format!("Place ({n} of them)") } }
                    else { match text.matches(':').count() { 0 => "Start painting".into(), 1 => "Paint (1 stroke)".into(), n => format!("Paint ({n} strokes)") } };
                let hit = ui.scope_builder(UiBuilder::new().max_rect(r).id_salt(id), |ui| { ui.spacing_mut().interact_size.y = r.height(); ui.spacing_mut().button_padding = vec2(8.0, 1.0); ui.add_sized(r.size(), egui::Button::new(RichText::new(text).font(font.clone()).color(Color32::WHITE)).fill(INK)) }).inner;
                if hit.on_hover_text(&*i.about).clicked() { acts.push(Act::Paint(b.id)) }
            }
            Edit::File => {
                let file = b.text(&i.name);
                let text = if file.is_empty() { "Choose a picture".into() } else { std::path::Path::new(&file).file_name().unwrap_or_default().to_string_lossy().into_owned() };
                ui.scope_builder(UiBuilder::new().max_rect(r).id_salt(id), |ui| if { ui.spacing_mut().interact_size.y = r.height(); ui.spacing_mut().button_padding = vec2(8.0, 1.0); ui.add_sized(r.size(), egui::Button::new(RichText::new(text).font(font.clone())).truncate()) }.on_hover_text(if file.is_empty() { i.about.to_string() } else { file.clone() }).clicked() { acts.push(Act::Pick(b.id)) });
            }
        }
        if let Some(v) = new && let Some(b) = self.board.block_mut(b.id) {
            let before = b.values.clone();
            b.set(&i.name, v);
            if b.values != before { self.changed = Change::Look }
        }
    }

    fn type_number(&mut self, ui: &mut Ui, r: Rect, id: Id, percent: bool, (lo, hi): (f64, f64), step: f64) -> Option<Value> {
        let (.., text) = self.typing.as_mut()?;
        let edit = id.with("type");
        let first = !ui.memory(|m| m.has_focus(edit)) && ui.data(|d| d.get_temp::<bool>(edit)).is_none();
        let e = ui.scope_builder(UiBuilder::new().max_rect(r).id_salt(id), |ui| ui.add_sized(r.size(), egui::TextEdit::singleline(text).id(edit).font(FontId::proportional(13.0)).margin(Margin::symmetric(7, 3)).char_limit(12))).inner;
        if first {
            e.request_focus();
            ui.data_mut(|d| d.insert_temp(edit, true));
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), edit).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
            state.store(ui.ctx(), edit);
            return None;
        }
        if !e.lost_focus() { return None }
        let x = text.trim().trim_end_matches('%').trim().replace(',', ".").parse::<f64>().ok().filter(|x| x.is_finite());
        let stop = ui.input(|i| i.key_pressed(egui::Key::Escape));
        self.typing = None;
        ui.data_mut(|d| d.remove::<bool>(edit));
        let x = x.filter(|_| !stop)? / if percent { 100.0 } else { 1.0 };
        let x = if step > 0.0 { (x / step).round() * step } else { x };
        Some(json!(x.clamp(lo, hi)))
    }

    // ------------------------------------------------------------ the menu of boxes

    /// The menu under the button of the page.
    pub fn menu_from_button(&mut self, at: Pos2) {
        let spot = self.free_spot();
        self.open_menu(spot.into(), None);
        if let Some(m) = &mut self.menu { m.at = at }
    }

    fn open_menu(&mut self, spot: Pos2, link: Option<Pull>) {
        // With a wire in the hand, only boxes that it fits into.
        let kinds = KINDS.iter().filter(|k| k.name != "result").filter(|k| k.name != "library" || link.is_some()).filter(|k| {
            let Some(l) = &link else { return true };
            let mut b = self.board.clone();
            let id = if k.name == "library" { b.add_texture("cobblestone", &Values::new(), [0.0; 2]) } else { b.add(k.name, [0.0; 2]) };
            if l.out { b.open_input((l.end.0, &l.end.1), id).is_some() } else { k.outs.iter().any(|o| b.fits((id, o.name), (l.end.0, &l.end.1)).is_ok()) }
        }).collect();
        self.menu = Some(Menu { at: self.view * spot, spot, text: String::new(), link, kinds, found: None, new: true });
    }

    fn menu(&mut self, ctx: &egui::Context, shelf: &Shelf) {
        let Some(mut m) = self.menu.take() else { return };
        enum Pick { Kind(&'static Kind), Texture(Entry) }
        let mut picked: Option<Pick> = None;
        let words = m.text.trim().to_lowercase();
        let textures = m.kinds.iter().any(|k| k.name == "library") || m.link.is_none();
        if textures && words.len() > 1 && m.found.as_ref().is_none_or(|f| f.0 != words) {
            let list: Vec<Arc<Material>> = shelf.list.iter().filter(|m| m.name != "from_photo").cloned().collect();
            m.found = Some((words.clone(), materials::search(&list, &words).into_iter().take(12).collect()));
        }
        let fits = |k: &Kind| { let all = format!("{} {} {} {}", k.title, k.also, k.group, k.name).to_lowercase(); words.split_whitespace().all(|w| all.contains(w)) };
        let area = egui::Area::new(Id::unique("add box")).order(egui::Order::Foreground).fixed_pos(m.at).constrain_to(ctx.content_rect().shrink(8.0)).show(ctx, |ui| {
            Frame::popup(ui.style()).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_width(270.0);
                let e = ui.add(egui::TextEdit::singleline(&mut m.text).hint_text(if textures { "Search boxes and textures" } else { "Search boxes that fit" }).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
                e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search boxes and textures"));
                if m.new { e.request_focus() }
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.spacing_mut().interact_size.y = 24.0;
                ui.spacing_mut().button_padding = vec2(8.0, 3.0);
                egui::ScrollArea::vertical().max_height(400.0).id_salt(&words).show(ui, |ui| {
                    ui.set_width(258.0);
                    let mut any = false;
                    let mut group = "";
                    for k in m.kinds.iter().filter(|k| k.name != "library" && fits(k)) {
                        if k.group != group { group = k.group; ui.add_space(6.0); ui.label(RichText::new(group).font(head(14.0)).color(SOFT)); }
                        if ui.add(egui::Button::selectable(false, k.title).min_size(vec2(258.0, 24.0))).on_hover_text(k.about).clicked() || enter && !any { picked = Some(Pick::Kind(k)) }
                        any = true;
                    }
                    let found = m.found.iter().filter(|_| words.len() > 1).flat_map(|f| &f.1);
                    for (n, (t, k)) in found.enumerate() {
                        if n == 0 { ui.add_space(6.0); ui.label(RichText::new("Textures of the library").font(head(14.0)).color(SOFT)); }
                        let text = t.look_name(*k).map_or(nice(&t.name), |l| format!("{}: {l}", nice(&t.name)));
                        let (r, hit) = ui.allocate_exact_size(vec2(258.0, 34.0), Sense::click());
                        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
                        if hit.hovered() || hit.has_focus() { ui.painter().rect_filled(r, 4.0, Color32::from_black_alpha(18)); }
                        let ball = Rect::from_min_size(r.min + vec2(4.0, 2.0), Vec2::splat(30.0));
                        if let Some((id, part)) = (shelf.picture)(t, *k) { egui::Image::from_texture(egui::load::SizedTexture::new(id, ball.size())).uv(part.shrink2(part.size() * 0.035)).corner_radius(15).paint_at(ui, ball) }
                        ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(14.0), INK);
                        if hit.clicked() || enter && !any { picked = Some(Pick::Texture((t.clone(), *k))) }
                        any = true;
                    }
                    if !any { ui.add_space(6.0); ui.label("Nothing by that name."); }
                    else if words.is_empty() && textures { ui.add_space(8.0); ui.label(RichText::new("Type a word to find textures too, such as moss.").small().color(SOFT)); }
                });
            });
        });
        let outside = !m.new && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        m.new = false;
        if let Some(pick) = picked {
            let at = [m.spot.x - if m.link.as_ref().is_some_and(|l| !l.out) { WIDE } else { 0.0 }, m.spot.y - HEAD];
            let id = match pick {
                Pick::Kind(k) => self.board.add(k.name, at),
                Pick::Texture((t, k)) => self.board.add_texture(&t.name, &t.entry(k).unwrap_or_default(), at),
            };
            match &m.link {
                Some(l) if l.out => { if let Some(to) = self.board.open_input((l.end.0, &l.end.1), id) { let _ = self.board.connect((l.end.0, &l.end.1), (id, &to)); } }
                Some(l) => { let outs = &kind(self.board.block(id).unwrap().kind).unwrap().outs; for o in outs { if self.board.connect((id, o.name), (l.end.0, &l.end.1)).is_ok() { break } } }
                None => {}
            }
            self.chosen = HashSet::from([id]);
            self.changed = Change::Look;
            self.fit = Fit::One(id);
            return;
        }
        if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) { return }
        self.menu = Some(m);
    }
}

fn hex(s: &str) -> Option<Color32> {
    let s = s.strip_prefix('#').filter(|s| s.len() == 6 && s.is_ascii())?;
    let c = |k: usize| u8::from_str_radix(&s[k..k + 2], 16).ok();
    Some(Color32::from_rgb(c(0)?, c(2)?, c(4)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_give_back_what_they_show() {
        for (lo, hi, fine, step) in [(0.0, 1.0, false, 0.0), (-1.0, 1.0, false, 0.0), (0.0, 0.06, true, 0.0), (0.02, 50.0, true, 0.0), (1.0, 300.0, true, 1.0), (2.0, 24.0, false, 2.0), (-180.0, 180.0, false, 0.0)] {
            assert_eq!(from_bar(0.0, lo, hi, fine, step), lo);
            assert_eq!(from_bar(1.0, lo, hi, fine, step), hi);
            let mut last = f64::MIN;
            for k in 0..=100 {
                let t = k as f64 / 100.0;
                let x = from_bar(t, lo, hi, fine, step);
                assert!(x >= last && (to_bar(x, lo, hi, fine) - t).abs() < if step > 0.0 { 0.16 } else { 0.03 }, "{lo} {hi} {t} {x}");
                last = x;
            }
        }
        assert_eq!([shown(0.35, true, 0.0), shown(0.006, true, 0.0), shown(0.0015, true, 0.0), shown(12.0, false, 1.0), shown(-0.5, true, 0.0), shown(1.0, false, 0.0)], ["35%", "0.6%", "0.15%", "12", "-50%", "1"].map(String::from));
    }

    /// Pulling a corner makes the box larger, its neighbour moves aside and comes back again.
    #[test]
    fn a_box_can_be_pulled_larger() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = egui::Context::default();
        dress(&ctx);
        let list: Vec<Arc<Material>> = materials::built_in().to_vec();
        let mut desk = Desk::new(Board::around("cobblestone", &Values::new()), "", None);
        let id = desk.board.blocks.iter().find(|b| b.kind == "library").unwrap().id;
        let end = desk.board.blocks.iter().find(|b| b.kind == "result").unwrap().id;
        let frame = |desk: &mut Desk, events: Vec<Event>| {

            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0))), events, ..Default::default() };
            let _ = ctx.run_ui(input, |ui| { desk.show(ui, &Shelf { list: &list, picture: &|_, _| None, tint: INK }); });
        };
        frame(&mut desk, vec![]);
        let (old, next) = (desk.rect(desk.board.block(id).unwrap()), desk.rect(desk.board.block(end).unwrap()));
        let press = |at: Pos2, pressed: bool| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let from = desk.view * (old.max - vec2(3.0, 3.0));
        for e in [Event::PointerMoved(from), Event::PointerMoved(from), press(from, true)] { frame(&mut desk, vec![e]) }
        let k = desk.view.scaling;
        for by in [vec2(20.0, 20.0), vec2(150.0, 90.0), vec2(200.0, 160.0)] { frame(&mut desk, vec![Event::PointerMoved(from + by * k)]) }
        let new = desk.rect(desk.board.block(id).unwrap());
        assert!((new.size() - old.size() - vec2(200.0, 160.0)).length() < 3.0, "{old:?} {new:?}");
        assert!(desk.rect(desk.board.block(end).unwrap()).left() >= new.right() + 30.0);
        assert_eq!((desk.changed == Change::Moved, desk.changed == Change::Look, desk.pixels()), (true, false, 256));

        for by in [vec2(80.0, 60.0), vec2(1.0, 0.0)] { frame(&mut desk, vec![Event::PointerMoved(from + by * k)]) }
        assert_eq!(desk.rect(desk.board.block(end).unwrap()), next);
        frame(&mut desk, vec![press(from, false)]);
        assert!((desk.rect(desk.board.block(id).unwrap()).size() - old.size()).length() < 3.0);
    }

    /// Random clicks, drags and keys on boards with every kind of box: nothing may panic, and what

    /// comes out must always be a material that can be drawn.
    #[test]
    fn rough_handling_never_breaks_a_board() {
        use egui::{Event, Key, Modifiers, PointerButton};
        let list: Vec<Arc<Material>> = materials::built_in().to_vec();
        for round in 0..std::env::var("ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(3u64) {
            let ctx = egui::Context::default();
            dress(&ctx);
            let mut board = if round % 2 == 0 { texmaker::blueprint::starters().remove(round as usize % 6).2 } else { Board::empty() };
            for (k, kind) in KINDS.iter().filter(|k| k.name != "result").enumerate() {
                let at = [(k % 7) as f32 * 260.0, 500.0 + (k / 7) as f32 * 420.0];
                let id = if kind.name == "library" { board.add_texture("cobblestone", &Values::new(), at) } else { board.add(kind.name, at) };
                board.block_mut(id).unwrap().open = (k as u64 + round) as u8 % 3;
            }
            let mut desk = Desk::new(board, "", None);
            let mut x = 0x9e37_79b9_u64.wrapping_mul(round + 1) | 1;
            let mut rnd = move |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
            let mut at = pos2(500.0, 400.0);
            let (mut down, mut looks, mut time) = (None, 0, 0.0);
            for frame in 0..2500 {
                let mut events = vec![];
                match rnd(12) {
                    0..=5 => { at = if rnd(2) == 0 {
                        // Mostly where there is something to do: the dots at both sides, and the values between them.
                        let r = desk.rect(&desk.board.blocks[rnd(desk.board.blocks.len() as u64) as usize]);
                        desk.view * pos2([r.left(), r.right(), r.left() + 20.0 + rnd(190) as f32][rnd(3) as usize], r.top() + rnd(r.height() as u64 + 1) as f32)
                    } else { at + vec2(rnd(61) as f32 - 30.0, rnd(61) as f32 - 30.0) }.clamp(Pos2::ZERO, pos2(999.0, 799.0)); events.push(Event::PointerMoved(at)) }
                    6..=8 => {
                        let button = down.unwrap_or(if rnd(6) == 0 { PointerButton::Secondary } else { PointerButton::Primary });
                        events.push(Event::PointerButton { pos: at, button, pressed: down.is_none(), modifiers: Modifiers::NONE });
                        down = if down.is_none() { Some(button) } else { None };
                    }
                    9 => events.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, source: egui::MouseWheelSource::Wheel, delta: vec2(0.0, rnd(200) as f32 - 100.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }),
                    10 => events.push(Event::Text(["7", "-", "moss", "%", "ü\"", "."][rnd(6) as usize].into())),
                    _ => {
                        let (key, modifiers) = [(Key::Enter, Modifiers::NONE), (Key::Escape, Modifiers::NONE), (Key::D, Modifiers::COMMAND), (Key::F, Modifiers::NONE), (Key::Tab, Modifiers::NONE), (Key::ArrowRight, Modifiers::NONE), (Key::Backspace, Modifiers::NONE)][rnd(if frame % 9 == 0 { 7 } else { 6 }) as usize];
                        events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
                    }
                }
                time += 0.05;
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0))), time: Some(time), events, focused: true, ..Default::default() };
                let _ = ctx.run_ui(input, |ui| { desk.show(ui, &Shelf { list: &list, picture: &|_, _| None, tint: Color32::GRAY }); });
                if desk.board.blocks.len() > 90 { let old: HashSet<u32> = desk.board.blocks.iter().map(|b| b.id).filter(|id| *id > 40).collect(); desk.board.remove(&old) }
                if desk.changed == Change::Look {
                    looks += 1;
                    desk.written = desk.board.write(None);
                    let m = Material::new("board", &desk.written.source).unwrap_or_else(|e| panic!("round {round}, frame {frame}: {e}\n{}", desk.written.source));
                    let c = m.resolve(&desk.written.controls).unwrap();
                    m.check(&c).unwrap_or_else(|e| panic!("round {round}, frame {frame}: {e}\n{}", desk.written.source));
                    let (mut again, by_hand) = Board::read(&desk.written.source).unwrap();
                    // Places are rounded when they are written down.
                    for (a, b) in again.blocks.iter_mut().zip(&desk.board.blocks) { if (a.at[0] - b.at[0]).abs() + (a.at[1] - b.at[1]).abs() < 1.1 { a.at = b.at } }
                    for (a, b) in again.blocks.iter().zip(&desk.board.blocks) { assert_eq!(a, b, "round {round}, frame {frame}") }
                    assert!(!by_hand && again == desk.board, "round {round}, frame {frame}: {:?} {:?}", again.wires, desk.board.wires);
                }
                desk.changed = Change::No;
            }
            assert!(looks > 10, "round {round} changed only {looks} times");
        }
    }
}
