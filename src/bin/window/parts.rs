//! The look of the window, and the small pieces it is made of. Grey card, ink and Bahnschrift, the
//! typeface of technical drawings; the only colour is the colour of the material on the table.

use eframe::egui::{self, Align2, Color32, CornerRadius, FontData, FontFamily, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use egui::epaint::text::{FontTweak, VariationCoords};
use std::sync::Arc;

pub const PAPER: Color32 = Color32::from_rgb(0xd5, 0xd5, 0xd4);
pub const TRAY: Color32 = Color32::from_rgb(0xc9, 0xc9, 0xc8);
pub const FIELD: Color32 = Color32::from_rgb(0xe9, 0xe9, 0xe8);
pub const INK: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1b);
pub const SOFT: Color32 = Color32::from_rgb(0x4a, 0x4a, 0x48);
pub const LINE: Color32 = Color32::from_rgb(0xad, 0xad, 0xab);
pub const STRIP: Color32 = Color32::from_rgb(0xbf, 0xbf, 0xbd);
pub const BAD: Color32 = Color32::from_rgb(0x7d, 0x1f, 0x16);

pub fn head(size: f32) -> FontId { FontId::new(size, FontFamily::Name("head".into())) }

pub fn dress(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let windows = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:/Windows".into())).join("Fonts");
    let mut add = |name: &str, file: &str, family: FontFamily, coords: VariationCoords| {
        let Ok(data) = std::fs::read(windows.join(file)) else { return };
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data).tweak(FontTweak { coords, y_offset_factor: if file.starts_with("bahn") { 0.09 } else { 0.0 }, ..Default::default() })));
        fonts.families.entry(family).or_default().insert(0, name.into());
    };
    add("body", "bahnschrift.ttf", FontFamily::Proportional, VariationCoords::new([(b"wght", 400.0), (b"wdth", 100.0)]));
    add("code", "consola.ttf", FontFamily::Monospace, VariationCoords::default());
    add("head", "bahnschrift.ttf", FontFamily::Name("head".into()), VariationCoords::new([(b"wght", 640.0), (b"wdth", 82.0)]));
    let fall_back = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.entry(FontFamily::Name("head".into())).or_default().extend(fall_back);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        for (t, f) in [(Body, FontId::proportional(15.0)), (Button, FontId::proportional(14.5)), (Small, FontId::proportional(13.0)), (Heading, head(22.0)), (Monospace, FontId::monospace(13.0))] { s.text_styles.insert(t, f); }
        s.spacing.item_spacing = vec2(6.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.slider_rail_height = 7.0;
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.window_margin = egui::Margin::same(22);
        let v = &mut s.visuals;
        *v = egui::Visuals::light();
        (v.panel_fill, v.window_fill, v.extreme_bg_color, v.faint_bg_color) = (PAPER, PAPER, FIELD, FIELD);
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(5);
        v.weak_text_color = Some(SOFT);
        v.error_fg_color = BAD;
        v.selection.bg_fill = Color32::from_rgb(0x6b, 0x7a, 0x3a);
        v.selection.stroke = Stroke::new(2.0, INK);
        v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.45 };
        v.slider_trailing_fill = true;
        for (w, fill, line, text) in [(&mut v.widgets.noninteractive, PAPER, LINE, INK), (&mut v.widgets.inactive, FIELD, LINE, INK), (&mut v.widgets.hovered, FIELD, INK, INK), (&mut v.widgets.active, Color32::WHITE, INK, INK), (&mut v.widgets.open, FIELD, INK, INK)] {
            (w.bg_fill, w.weak_bg_fill) = (fill, fill);
            w.bg_stroke = Stroke::new(1.0, line);
            w.fg_stroke = Stroke::new(1.0, text);
            w.corner_radius = CornerRadius::same(4);
            w.expansion = 0.0;
        }
        v.widgets.inactive.bg_fill = Color32::from_rgb(0xf3, 0xf3, 0xf2);
    });
}

/// `wood_planks` to `Wood planks`, `color2` to `Color 2`.
pub fn nice(s: &str) -> String {
    let mut out = String::new();
    for c in s.replace('_', " ").chars() {
        match out.chars().last() {
            None => out.extend(c.to_uppercase()),
            Some(before) => { if c.is_ascii_digit() && before.is_alphabetic() { out.push(' ') } out.push(c) }
        }
    }
    out
}

/// Several choices in one strip; one is chosen. Gives the new choice when it changes.
pub fn strip(ui: &mut Ui, name: &str, options: &[String], now: usize, width: Option<f32>) -> Option<usize> {
    let mut picked = None;
    let font = FontId::proportional(14.0);
    let texts: Vec<_> = options.iter().map(|o| ui.painter().layout_no_wrap(o.clone(), font.clone(), INK)).collect();
    let free: f32 = texts.iter().map(|t| t.size().x + 20.0).sum();
    let spare = width.map_or(0.0, |w| (w - 4.0 - free) / options.len() as f32);
    let (all, _) = ui.allocate_exact_size(vec2(width.unwrap_or(free + 4.0), 32.0), Sense::hover());
    let clear = width.is_none();
    ui.painter().rect(all, 5.0, if clear { PAPER.gamma_multiply(0.92) } else { FIELD }, if clear { Stroke::NONE } else { Stroke::new(1.0, LINE) }, StrokeKind::Inside);
    let mut x = all.left() + 2.0;
    for (i, (t, o)) in texts.into_iter().zip(options).enumerate() {
        let r = Rect::from_min_size(pos2(x, all.top() + 2.0), vec2(t.size().x + 20.0 + spare, 28.0));
        x = r.right();
        let on = i == now;
        let hit = ui.interact(r, ui.scope_id().with((name, i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        hit.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, format!("{name}: {o}")));
        if on { ui.painter().rect_filled(r, 4.0, INK); } else if hit.hovered() { ui.painter().rect_filled(r, 4.0, Color32::from_black_alpha(18)); }
        if hit.has_focus() { ui.painter().rect_stroke(r.expand(1.0), 5.0, Stroke::new(2.0, INK), StrokeKind::Outside); }
        ui.painter().galley_with_override_text_color(r.center() - t.size() / 2.0, t, if on { Color32::WHITE } else { INK });
        if hit.clicked() && !on { picked = Some(i) }
    }
    picked
}

/// The name of a setting on the left, its value on the right.
pub fn label(ui: &mut Ui, name: &str, value: &str, about: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 18.0;
        ui.horizontal(|ui| {
            ui.label(name).on_hover_text(about);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(value).color(SOFT)));
        });
    });
}

pub fn slide(ui: &mut Ui, name: &str, about: &str, x: &mut f64, range: std::ops::RangeInclusive<f64>, step: f64, show: impl Fn(f64) -> String) -> bool {
    label(ui, name, &show(*x), about);
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = ui.available_width();
        ui.spacing_mut().interact_size.y = 20.0;
        let v = ui.visuals_mut();
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] { (w.bg_fill, w.fg_stroke) = (Color32::from_rgb(0xf3, 0xf3, 0xf2), Stroke::new(1.0, INK)); w.bg_stroke = Stroke::new(1.0, Color32::from_black_alpha(70)); }
        let r = ui.add(egui::Slider::new(x, range).step_by(step).show_value(false));
        r.widget_info(|| egui::WidgetInfo::slider(true, *x, name));
        r.changed()
    }).inner
}

/// How high an entry of the library is.
pub const SAMPLE: f32 = 108.0;

pub struct Sample<'a> { pub name: &'a str, pub pic: Option<(egui::TextureId, Rect)>, pub plus: bool, pub first: bool, pub chosen: bool, pub bad: bool, /// Marked or not, if it can be.
    pub star: Option<bool> }

/// A star with five points.
pub fn star(p: &egui::Painter, c: egui::Pos2, r: f32, full: bool, color: Color32) {
    let at = |k: usize| { let (a, r) = (std::f32::consts::PI * (k as f32 / 5.0 - 0.5), if k % 2 == 0 { r } else { r * 0.45 }); c + vec2(a.cos(), a.sin()) * r };
    if full { // the middle and five points, for only convex shapes can be filled
        p.add(egui::Shape::convex_polygon((0..5).map(|k| at(2 * k + 1)).collect(), color, Stroke::NONE));
        for k in 0..5 { p.add(egui::Shape::convex_polygon(vec![at(2 * k), at(2 * k + 1), at((2 * k + 9) % 10)], color, Stroke::new(0.5, color))); }
    } else { p.add(egui::Shape::closed_line((0..10).map(at).collect(), Stroke::new(1.4, color))); }
}

/// One entry on its place in the library. The first of a material has its name in bold.
/// The second is true when its star was clicked.
pub fn sample(ui: &mut Ui, r: Rect, id: egui::Id, s: &Sample) -> (Response, bool) {
    const BALL: f32 = 66.0;
    let font = if s.first { FontId::new(13.5, FontFamily::Name("head".into())) } else { FontId::proportional(12.5) };
    let text = ui.painter().layout(s.name.to_string(), font, if s.bad { BAD } else { INK }, r.width() - 2.0);
    let hit = ui.interact(r, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    hit.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, s.chosen, s.name));
    let up = ui.ctx().animate_bool_with_time(hit.id, hit.hovered() && !s.chosen, 0.1) * 3.0;
    let ball = Rect::from_center_size(pos2(r.center().x, r.top() + 4.0 + BALL / 2.0 - up), Vec2::splat(BALL));
    let p = ui.painter();
    for k in 0..5 { p.add(egui::Shape::ellipse_filled(pos2(ball.center().x, r.top() + BALL + 1.0), vec2(26.0 - 3.0 * k as f32, 6.0 - k as f32), Color32::from_black_alpha(13))); }
    match s.pic {
        Some((t, part)) => egui::Image::from_texture(egui::load::SizedTexture::new(t, ball.size())).uv(part.shrink2(part.size() * 0.035)).corner_radius(33).paint_at(ui, ball),
        None => {
            p.circle_filled(ball.center(), BALL / 2.0, if s.plus { INK } else { Color32::from_gray(150) });
            if s.plus || s.bad { p.text(ball.center(), Align2::CENTER_CENTER, if s.bad { "!" } else { "+" }, FontId::proportional(32.0), Color32::WHITE); }
        }
    }
    if s.chosen || hit.has_focus() { ui.painter().circle_stroke(ball.center(), BALL / 2.0 + 3.0, Stroke::new(if s.chosen { 3.0 } else { 1.5 }, INK)); }
    let at = pos2(r.center().x - text.size().x / 2.0, r.top() + BALL + 11.0);
    ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).galley(at + vec2(text.rect.left().min(0.0), 0.0), text, INK);
    let mut marked = false;
    if let Some(on) = s.star {
        let c = pos2(ball.right() - 6.0, r.top() + 12.0);
        let spot = Rect::from_center_size(c, Vec2::splat(24.0));
        let over = ui.rect_contains_pointer(r);
        if on || over {
            let h = ui.interact(spot, id.with("star"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if on { "Take it out of your favorites" } else { "Add it to your favorites" });
            h.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, format!("{}, favorite", s.name)));
            ui.painter().circle(c, 11.0, if h.hovered() { Color32::WHITE } else { PAPER }, Stroke::new(1.0, Color32::from_black_alpha(60)));
            star(ui.painter(), c + vec2(0.0, 0.4), 7.0, on, INK);
            marked = h.clicked();
        }
    }
    (hit, marked)
}

/// A button as wide as given.
pub fn wide(ui: &mut Ui, text: impl Into<RichText>, width: f32) -> Response {
    ui.add_sized([width, 32.0], egui::Button::new(text.into()))
}

fn to_hsv(c: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = c.map(|x| x as f32 / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    let h = if d == 0.0 { 0.0 } else if hi == r { ((g - b) / d).rem_euclid(6.0) } else if hi == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    [h / 6.0, if hi == 0.0 { 0.0 } else { d / hi }, hi]
}

fn to_rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    [5.0, 3.0, 1.0].map(|n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    })
}

/// A colour field that opens a picker. True while the colour changes.
pub fn color(ui: &mut Ui, name: &str, c: &mut [u8; 3], size: Vec2) -> bool {
    let (r, hit) = ui.allocate_exact_size(size, Sense::click());
    let hit = hit.on_hover_cursor(egui::CursorIcon::PointingHand);
    hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColorWell, true, name));
    ui.painter().rect(r, 4.0, Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(if hit.has_focus() || hit.hovered() { 2.0 } else { 1.0 }, INK), StrokeKind::Inside);
    let mut changed = false;
    egui::Popup::from_toggle_button_response(&hit).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        // Black and grey have no hue of their own, so remember the last one.
        let id = hit.id.with("hsv");
        let mut hsv = ui.data(|d| d.get_temp::<[f32; 3]>(id)).filter(|h| to_rgb(*h) == *c).unwrap_or_else(|| to_hsv(*c));
        let solid = |x: [f32; 3]| { let [r, g, b] = to_rgb(x); Color32::from_rgb(r, g, b) };
        let field = |ui: &mut Ui, size: Vec2, nx: usize, ny: usize, paint: &dyn Fn(f32, f32) -> Color32| {
            let (r, hit) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let mut m = egui::Mesh::default();
            for j in 0..=ny { for i in 0..=nx {
                let (x, y) = (i as f32 / nx as f32, j as f32 / ny as f32);
                m.colored_vertex(r.lerp_inside(vec2(x, y)), paint(x, y));
            } }
            for j in 0..ny as u32 { for i in 0..nx as u32 {
                let a = j * (nx as u32 + 1) + i;
                m.add_triangle(a, a + 1, a + nx as u32 + 1);
                m.add_triangle(a + 1, a + nx as u32 + 1, a + nx as u32 + 2);
            } }
            ui.painter().add(egui::Shape::mesh(m));
            let at = hit.interact_pointer_pos().map(|p| ((p - r.min) / r.size()).clamp(Vec2::ZERO, Vec2::splat(1.0)));
            (r, at)
        };
        ui.spacing_mut().item_spacing.y = 8.0;
        let (r, at) = field(ui, vec2(236.0, 160.0), 16, 16, &|x, y| solid([hsv[0], x, 1.0 - y]));
        if let Some(p) = at { (hsv[1], hsv[2]) = (p.x, 1.0 - p.y) }
        let dot = r.lerp_inside(vec2(hsv[1], 1.0 - hsv[2]));
        ui.painter().circle(dot, 7.0, solid(hsv), Stroke::new(2.0, if hsv[2] > 0.6 { INK } else { Color32::WHITE }));
        let (r, at) = field(ui, vec2(236.0, 20.0), 36, 1, &|x, _| solid([x, 1.0, 1.0]));
        if let Some(p) = at { hsv[0] = p.x.min(0.9999) }
        ui.painter().rect_stroke(Rect::from_center_size(pos2(r.left() + hsv[0] * r.width(), r.center().y), vec2(7.0, 24.0)), 2.0, Stroke::new(2.0, INK), StrokeKind::Inside);
        ui.data_mut(|d| d.insert_temp(id, hsv));
        if to_rgb(hsv) != *c { *c = to_rgb(hsv); changed = true }
    });
    changed
}
