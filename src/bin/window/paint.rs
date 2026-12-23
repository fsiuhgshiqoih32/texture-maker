//! Painting by hand: the texture lies flat on the table, and a brush says where something goes.
//! The strokes themselves are in `texmaker::hand`.

use crate::parts::*;
use eframe::egui::{self, Color32, Margin, PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, vec2};
use std::time::{Duration, Instant};
use texmaker::hand;

/// The brush stays as it was set, whatever it paints.
#[derive(Clone, Copy)]
pub struct Brush { pub size: f64, pub soft: f64, pub power: f64 }

impl Default for Brush { fn default() -> Brush { Brush { size: 0.07, soft: 0.6, power: 1.0 } } }

pub const THINNEST: f64 = 0.003;
pub const WIDEST: f64 = 0.4;

struct Now { stroke: hand::Stroke, before: Vec<hand::Stroke>, button: PointerButton, told: usize }

pub struct Easel {
    /// The box that is painted.
    pub id: u32,
    rub: bool,
    /// Lay a veil over everything that is painted.
    veil: bool,
    now: Option<Now>,
    told: Instant,
    /// The strokes as a small picture, and the text it was made from.
    mask: Option<(TextureHandle, String, bool)>,
    /// Where the last stroke ended.
    last: Option<[f32; 2]>,
    table: Table,
}

/// Where the flat texture lies, for everything that is done on it by hand.
pub struct Table { zoom: f32, shift: egui::Vec2 }

impl Default for Table { fn default() -> Table { Table { zoom: 1.0, shift: egui::Vec2::ZERO } } }

impl Table {
    pub fn lie(&self, area: Rect) -> Rect { let w = area.size().min_elem() * 0.8 * self.zoom; Rect::from_center_size(area.center() + self.shift, vec2(w, w)) }

    /// Move and zoom it with the middle button, and with Ctrl and the wheel. Gives what the wheel did besides.
    pub fn moved(&mut self, ui: &Ui, hit: &egui::Response, area: Rect, mouse: Option<Pos2>) -> f32 {
        let mut left = 0.0;
        if hit.hovered() {
            // With Shift, a wheel scrolls to the side.
            let (wheel, zoom) = ui.input(|i| { let d = i.smooth_scroll_delta(); (if d.y != 0.0 { d.y } else { d.x }, i.zoom_delta()) });
            if zoom != 1.0 && let Some(m) = mouse {
                let new = (self.zoom * zoom).clamp(0.5, 8.0);
                let from = m - area.center() - self.shift;
                self.shift += from * (1.0 - new / self.zoom);
                self.zoom = new;
            } else { left = wheel }
        }
        if hit.dragged_by(PointerButton::Middle) { self.shift += hit.drag_delta() }
        // The middle of the tile stays in view.
        let most = area.size() / 2.0 + vec2(1.0, 1.0) * self.lie(area).width() * 0.4;
        self.shift = self.shift.clamp(-most, most);
        left
    }
}

pub enum Did { Nothing, Changed(String), Full, Done }

/// What the page needs to know about the box.
pub struct Scene<'a> { pub strokes: &'a str, /// Does anything use what is painted?
    pub used: bool, pub title: String, pub tint: Color32 }

pub fn side(ui: &mut Ui, name: &str, about: &str, x: &mut f64, range: std::ops::RangeInclusive<f64>, fine: bool) {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = 84.0;
        ui.spacing_mut().interact_size.y = 32.0;
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.label(name).on_hover_text(about);
        let r = ui.add(egui::Slider::new(x, range).logarithmic(fine).show_value(false).trailing_fill(false)).on_hover_text(about);
        r.widget_info(|| egui::WidgetInfo::slider(true, *x, name));
    });
}

impl Easel {
    pub fn new(id: u32) -> Easel { Easel { id, rub: false, veil: false, now: None, told: Instant::now(), mask: None, last: None, table: Table::default() } }

    pub fn show(&mut self, ui: &mut Ui, brush: &mut Brush, s: &Scene, sheet: impl FnOnce(&Ui, Rect, Rect)) -> Did {
        let mut did = Did::Nothing;
        egui::Panel::top("brush").frame(egui::Frame::new().fill(PAPER).inner_margin(Margin::symmetric(12, 8))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
            if ui.add(egui::Button::new(RichText::new("Done").color(Color32::WHITE)).fill(INK)).on_hover_text("Back to the boxes. Key Esc").clicked() { did = Did::Done }
            ui.add_space(4.0);
            if let Some(k) = strip(ui, "Brush", &["Paint".into(), "Rub out".into()], self.rub as usize, Some(150.0)) { self.rub = k == 1 }
            ui.add_space(4.0);
            side(ui, "Size", "Or turn the mouse wheel", &mut brush.size, THINNEST..=WIDEST, true);
            side(ui, "Soft", "A soft brush fades towards its border", &mut brush.soft, 0.0..=1.0, false);
            side(ui, "Strength", "A weak brush needs several strokes", &mut brush.power, 0.05..=1.0, false);
            ui.add_space(4.0);
            if ui.button("Fill").on_hover_text("Paint everything, to rub out what is too much").clicked() { did = Did::Changed(hand::write(&[hand::Stroke { size: 0.1, soft: 0.0, power: 1.0, points: vec![] }])) }
            if ui.add_enabled(!s.strokes.is_empty(), egui::Button::new("Clear")).on_hover_text("Take away everything that is painted").clicked() { did = Did::Changed(String::new()) }
            ui.checkbox(&mut self.veil, "Show where").on_hover_text("Lays a veil over everything that is painted");
        }));
        egui::Panel::bottom("hint").show_separator_line(false).frame(egui::Frame::new().fill(PAPER).inner_margin(Margin::symmetric(14, 6))).show(ui, |ui| {
            let text = if !s.used { "Nothing uses this yet: press Done and connect it, for example to Where of a Lay over box." } else { "Paint with the left button, rub out with the right one. The wheel changes the brush, Ctrl and wheel zooms. Paint over the frame: it goes on at the other side." };
            ui.add(egui::Label::new(RichText::new(text).small().color(SOFT)).truncate());
        });
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let hit = ui.interact(area, ui.scope_id().with("easel"), Sense::click_and_drag());
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "The texture. Paint on it with the mouse."));

        // Where the tile lies.
        let mouse = ui.input(|i| i.pointer.latest_pos()).filter(|p| area.contains(*p) || self.now.is_some());
        let wheel = self.table.moved(ui, &hit, area, mouse);
        if wheel != 0.0 { brush.size = (brush.size * (wheel as f64 * 0.004).exp()).clamp(THINNEST, WIDEST) }
        let tile = self.table.lie(area);
        let place = |p: Pos2| [(p.x - tile.left()) / tile.width(), (p.y - tile.top()) / tile.width()];
        if !ui.ctx().text_edit_focused() {
            use egui::Key;
            let (smaller, larger, esc) = ui.input(|i| (i.key_pressed(Key::OpenBracket), i.key_pressed(Key::CloseBracket), i.key_pressed(Key::Escape)));
            if smaller { brush.size = (brush.size / 1.2).max(THINNEST) }
            if larger { brush.size = (brush.size * 1.2).min(WIDEST) }
            if esc { did = Did::Done }
        }

        // The stroke in the hand.
        if self.now.is_none() && hit.is_pointer_button_down_on() && let Some(m) = mouse {
            let button = [PointerButton::Primary, PointerButton::Secondary].into_iter().find(|b| ui.input(|i| i.pointer.button_pressed(*b)));
            if let Some(button) = button {
                let before = hand::read(s.strokes).unwrap_or_default();
                if before.len() >= hand::MOST { return Did::Full }
                let rub = self.rub != (button == PointerButton::Secondary);
                let mut points = vec![place(m)];
                // With Shift, a straight line from where the last stroke ended.
                if ui.input(|i| i.modifiers.shift) && let Some(l) = self.last { points.insert(0, l) }
                self.now = Some(Now { stroke: hand::Stroke { size: brush.size as f32, soft: brush.soft as f32, power: if rub { -brush.power as f32 } else { brush.power as f32 }, points }, before, button, told: 0 });
            }
        }
        if let Some(now) = &mut self.now {
            // Every place the mouse went through, not only where it is now.
            let way: Vec<Pos2> = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None }).collect());
            for p in way { let p = place(p); if now.stroke.points.last().is_none_or(|l| (l[0] - p[0]).hypot(l[1] - p[1]) > 0.0006) { now.stroke.points.push(p) } }
            let up = !ui.input(|i| i.pointer.button_down(now.button));
            // What is painted shows up while the brush still moves.
            if up || now.stroke.points.len() > now.told && self.told.elapsed() > Duration::from_millis(80) {
                let first = now.stroke.points[0].map(f32::floor);
                let points = hand::thin(&now.stroke.points, (now.stroke.size * 0.03).max(0.0004)).iter().map(|p| [p[0] - first[0], p[1] - first[1]]).collect();
                let mut all = now.before.clone();
                all.push(hand::Stroke { points, ..now.stroke.clone() });
                (now.told, self.told) = (now.stroke.points.len(), Instant::now());
                did = Did::Changed(hand::write(&all));
            }
            if up { self.last = now.stroke.points.last().copied(); self.now = None }
            ui.ctx().request_repaint();
        }

        // The picture.
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area));
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        sheet(ui, area, tile);
        let veil = ui.ctx().animate_bool_with_time(hit.id.with("veil"), self.veil || !s.used, 0.15);
        if veil > 0.0 {
            let text = if let Did::Changed(t) = &did { t.clone() } else { s.strokes.to_string() };
            let dark = s.tint.intensity() > 0.55;
            if self.mask.as_ref().is_none_or(|m| m.1 != text || m.2 != dark) {
                const N: usize = 256;
                let tone = if dark { 0 } else { 255 };
                let pixels = hand::draw(N, &hand::read(&text).unwrap_or_default()).iter().map(|x| Color32::from_rgba_unmultiplied(tone, tone, tone, (x * 130.0) as u8)).collect();
                let how = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::LINEAR };
                let picture = egui::ColorImage::new([N, N], pixels);
                match &mut self.mask { Some(m) => { m.0.set(picture, how); (m.1, m.2) = (text, dark) } None => self.mask = Some((ui.ctx().load_texture("painted", picture, how), text, dark)) }
            }
            let (a, b) = (place(area.min), place(area.max));
            let mut mesh = egui::Mesh::with_texture(self.mask.as_ref().unwrap().0.id());
            mesh.add_rect_with_uv(area, Rect::from_min_max(a.into(), b.into()), Color32::from_white_alpha((veil * 255.0) as u8));
            ui.painter().add(mesh);
        }
        ui.painter().rect_stroke(tile, 0.0, Stroke::new(3.0, Color32::from_black_alpha(120)), StrokeKind::Outside);
        ui.painter().rect_stroke(tile, 0.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Outside);
        ui.painter().text(area.min + vec2(18.0, 14.0), egui::Align2::LEFT_TOP, &s.title, head(24.0), INK);
        if let Some(m) = mouse.filter(|_| hit.hovered() || self.now.is_some()) {
            let r = brush.size as f32 * tile.width();
            let p = ui.painter();
            p.circle_stroke(m, r, Stroke::new(3.0, Color32::from_black_alpha(110)));
            p.circle_stroke(m, r, Stroke::new(1.3, Color32::WHITE));
            let inner = r * (1.0 - brush.soft as f32);
            if brush.soft > 0.08 && inner > 3.0 { p.circle_stroke(m, inner, Stroke::new(1.0, Color32::from_white_alpha(120))); }
            // A plus paints, a minus rubs out.
            let rub = self.rub != self.now.as_ref().is_some_and(|n| n.button == PointerButton::Secondary);
            for (w, c) in [(4.0, Color32::from_black_alpha(130)), (1.5, Color32::WHITE)] {
                p.line_segment([m - vec2(4.0, 0.0), m + vec2(4.0, 0.0)], Stroke::new(w, c));
                if !rub { p.line_segment([m - vec2(0.0, 4.0), m + vec2(0.0, 4.0)], Stroke::new(w, c)); }
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
        }
        did
    }
}
