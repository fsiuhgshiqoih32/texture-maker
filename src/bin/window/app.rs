//! What the window shows and does.

use crate::fresh::{Fresh, Now};
use crate::boxes::{Act, Change, Desk, Fit, Shelf};
use crate::paint::{Brush, Did, Easel, Scene, THINNEST, WIDEST};
use crate::stick::{self, Hand, Sticker};
use crate::parts::*;
use crate::room::{self, Pulled, Room};
use crate::view::{FLOOR, LIGHTS, SHAPES, SHOW, Shot, View, YOURS};
use crate::work::{For, News, PAGE, Way, Work, folder_state};
use crate::store;
use eframe::egui::{self, Align, Align2, Color32, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, TextureHandle, Ui, UiBuilder, pos2, vec2};
use eframe::{egui_glow, glow};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use texmaker::blueprint::{Board, has_board, starters, text_of};
use texmaker::core::{self, ENGINES, Recipe, SIZES};
use texmaker::tiles;
use texmaker::lang::Control;
use texmaker::materials::{self, Entry, Material, Values};
use texmaker::rng::Rng;
use texmaker::live;
use texmaker::{VERSION, update};
use texmaker::model::{self, Model};

const SIZE_HINTS: [&str; 5] = ["Retro and pixel-style games.", "Small props and phone games.", "Right for most game objects.", "Sharp walls and floors up close.", "Most detail and big files. Takes a while."];

#[derive(PartialEq)]
enum Saving { No, Busy(Instant), Done(PathBuf, String, usize), Exists(String), Failed(String) }

/// Saving all favorites.
enum Batch { No, /// So many are there already.
    Ask(usize), Busy { done: usize, of: usize, stop: Arc<AtomicBool> }, Done(usize) }

/// The group of what is marked with a star.
const FAVORITES: &str = "Favorites";

#[derive(PartialEq, Clone, Copy)]
enum Page { Settings, Blueprint, Code }

pub struct App {
    gl: Arc<glow::Context>,
    view: Result<Arc<Mutex<View>>, String>,
    work: Work,
    shot: Shot,
    spin: bool,
    turned: bool,

    rec: Recipe,
    /// What was last sent off to be drawn, and its number.
    sent: Option<(Recipe, usize, u64, Instant)>,
    way: Way,
    /// How often a sticker is on the shape.
    stuck: f32,
    shown: (u64, usize),
    history: Vec<Recipe>,
    /// What Undo took back.
    future: Vec<Recipe>,
    step_open: bool,
    /// The settings each material had when you left it.
    kept: HashMap<String, Values>,
    touched: Option<Instant>,

    list: Vec<Arc<Material>>,
    broken: Vec<(String, String)>,
    folder_seen: HashMap<PathBuf, SystemTime>,
    folder_look: Instant,
    /// The ready-made pictures, and those of your own materials.
    pages: HashMap<usize, TextureHandle>,
    thumbs: HashMap<(String, usize), TextureHandle>,
    photo: Option<TextureHandle>,
    search: String,
    /// What the search left over, best first. Worked out anew when the words or the library change.
    found: Option<(String, Vec<Entry>)>,
    /// Which look the settings come from; 0 is the material as it comes.
    look: usize,
    /// The group in view.
    group: String,
    room: Room,
    zoomed: bool,
    /// How high everything above the save button wants to be.
    needs: f32,
    /// How many pixels the pictures in the boxes have.
    fine: usize,

    page: Page,
    /// The boxes and wires on the Blueprint page.
    desk: Option<Desk>,
    /// Blueprints that were left without adding them to the library: name and text, the latest first.
    drafts: Vec<(String, String)>,
    /// Is the library in view beside the boxes?
    beside: bool,
    /// A 3D model of your own, and the file it came from.
    model: Option<(Arc<Model>, PathBuf)>,
    model_file: Option<PathBuf>,
    /// Lay the texture around that model from all sides instead of using its own coordinates.
    wrap: bool,
    /// Painting in one of the boxes.
    easel: Option<Hands>,
    brush: Brush,
    hand: Hand,
    code: String,
    code_error: Option<String>,
    draw_error: Option<String>,
    hex: HashMap<String, String>,
    own_name: String,

    size: usize,
    engine: usize,
    names: HashMap<String, String>,
    out: PathBuf,
    saving: Saving,
    batch: Batch,
    /// Name and look of what is marked with a star.
    stars: Vec<(String, String)>,
    matching: Option<f32>,
    note: Option<(String, bool, Instant)>,
    live_seen: Option<SystemTime>,
    waiting: Option<Recipe>,
    dropped: Option<PathBuf>,
    help: bool,
    /// Scroll the library to the chosen material once.
    find: bool,
    tint: Color32,
    store_at: Option<Instant>,
    window: ([f32; 2], bool),
    fresh: Fresh,
    #[cfg(feature = "drive")]
    drive: Option<crate::drive::Drive>,
}

fn same(a: &Recipe, b: &Recipe) -> bool {
    Arc::ptr_eq(&a.material, &b.material) && a.controls == b.controls && a.seed == b.seed && a.relief == b.relief && a.tiles == b.tiles
}

/// Draws the same. Boxes that were only moved change the text of a blueprint, but not its picture.
fn alike(a: &Recipe, b: &Recipe) -> bool {
    a.controls == b.controls && a.seed == b.seed && a.relief == b.relief && (Arc::ptr_eq(&a.material, &b.material) || a.material.name == b.material.name && text_of(&a.material.source) == text_of(&b.material.source))
}

fn is_photo(m: &Material) -> bool { m.name == "from_photo" }

/// For pictures shown smaller than they are.
const SMALL: egui::TextureOptions = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };

/// So many unsaved blueprints are kept.
const DRAFTS: usize = 8;

const TILES: [usize; 5] = [1, 2, 4, 6, tiles::MOST];

/// What an entry of the library is called when it is saved.
fn entry_name(m: &Material, k: usize) -> String { m.look_name(k).filter(|_| !is_photo(m)).map_or(m.name.clone(), |l| simple(&format!("{}_{}", m.name, l.to_lowercase()))) }

/// What is being done by hand on the flat texture.
enum Hands { Paint(Easel), Stick(Sticker) }

impl Hands {
    /// The box that keeps it.
    fn id(&self) -> u32 { match self { Hands::Paint(e) => e.id, Hands::Stick(s) => s.id } }
    fn kind(&self) -> &'static str { match self { Hands::Paint(_) => "paint", Hands::Stick(_) => "stick" } }
    fn of(d: &Desk, id: u32) -> Option<Hands> { match d.board.block(id)?.kind { "paint" => Some(Hands::Paint(Easel::new(id))), "stick" => Some(Hands::Stick(Sticker::new(id))), _ => None } }
}

/// How a texture of the library comes on top of another.
#[derive(Clone, Copy, PartialEq)]
enum How { Lay, Paint, Stick }


impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, was: Map<String, Value>) -> Result<App, String> {
        dress(&cc.egui_ctx);
        let gl = cc.gl.clone().ok_or("this computer offers no OpenGL")?;
        let view = View::new(&gl).map(|v| Arc::new(Mutex::new(v)));
        let work = Work::new(&cc.egui_ctx);
        let _ = std::fs::create_dir_all(materials::folder()); // also tells the AI connector that a window may be looking
        let number = |k: &str, or: f64| was.get(k).and_then(Value::as_f64).unwrap_or(or);
        let place = |k: &str, names: &[&str]| was.get(k).and_then(Value::as_str).and_then(|s| names.iter().position(|n| *n == s)).unwrap_or(0);
        let first = materials::find("wood_planks")?;
        let mut app = App {
            view, work, gl,
            shot: Shot { yaw: 0.45, pitch: 0.16, dist: 5.4, sun: 0.0, light: place("light", &LIGHTS.each_ref().map(|l| l.name)), shape: place("shape", &SHAPES), show: 0, tiles: number("tiles", 2.0).clamp(1.0, 6.0) as f32, sheet: None },
            spin: was.get("spin").and_then(Value::as_bool).unwrap_or(false), turned: false,
            rec: Recipe { controls: first.resolve(&Map::new())?, material: first, seed: 1, relief: 1.0, tiles: 1 },
            sent: None, way: Way::default(), stuck: 1.0, shown: (0, 0), history: vec![], future: vec![], step_open: false,
            kept: was.get("kept").and_then(Value::as_object).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_object()?.clone()))).collect(),
            touched: None,
            list: vec![], broken: vec![], folder_seen: HashMap::new(), folder_look: Instant::now(), pages: HashMap::new(), thumbs: HashMap::new(), photo: None, search: String::new(), found: None, look: 0, group: String::new(), room: Room::read(&was), zoomed: false, needs: 250.0,
 fine: 128,
            page: if was.get("page").and_then(Value::as_str) == Some("blueprint") { Page::Blueprint } else { Page::Settings },
            model: None, model_file: None, wrap: was.get("wrap").and_then(Value::as_bool).unwrap_or(false), desk: None, easel: None, hand: Hand::default(), brush: { let b = |k: usize, or: f64| was.get("brush").and_then(|b| b.get(k)).and_then(Value::as_f64).unwrap_or(or); let d = Brush::default(); Brush { size: b(0, d.size).clamp(THINNEST, WIDEST), soft: b(1, d.soft).clamp(0.0, 1.0), power: b(2, d.power).clamp(0.05, 1.0) } }, beside: was.get("beside").and_then(Value::as_bool).unwrap_or(true),
            drafts: was.get("drafts").and_then(Value::as_array).into_iter().flatten().filter_map(|d| Some((d.get(0)?.as_str()?.to_string(), d.get(1)?.as_str()?.to_string()))).filter(|d| has_board(&d.1)).take(DRAFTS).collect(),
            code: String::new(), code_error: None, draw_error: None, hex: HashMap::new(), own_name: String::new(),
            size: SIZES.iter().copied().find(|s| *s as f64 == number("size", 1024.0)).unwrap_or(1024),
            engine: place("engine", &ENGINES.map(|e| e.0)), names: HashMap::new(),
            out: was.get("out").and_then(Value::as_str).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(core::default_out),
            saving: Saving::No, batch: Batch::No, stars: was.get("stars").and_then(|s| serde_json::from_value(s.clone()).ok()).unwrap_or_default(), matching: None, note: None, live_seen: live::stamp(), waiting: None, dropped: None, help: false, find: true,
            tint: Color32::from_rgb(0x6b, 0x7a, 0x3a), store_at: None, window: ([1420.0, 880.0], false),
            fresh: Fresh::new(&cc.egui_ctx, was.get("updates").and_then(Value::as_bool).unwrap_or(true)),
            #[cfg(feature = "drive")]
            drive: crate::drive::Drive::new(),
        };
        app.read_folder();
        for m in app.list.iter().filter(|m| !m.built_in) { app.work.thumb(m) }
        if let Some(r) = was.get("rec").and_then(Value::as_object).and_then(|r| Recipe::read(r).ok()) { app.rec = r }
        app.settle();
        // The model from last time, if it is still there.
        match was.get("model").and_then(Value::as_str).map(PathBuf::from).filter(|p| p.is_file()) {
            Some(p) => { app.work.model(p.clone(), app.wrap); app.model_file = Some(p) }
            None => if app.shot.shape == YOURS { app.shot.shape = 0 },
        }
        Ok(app)
    }

    // ------------------------------------------------------------- what changes

    /// Bring the text fields in line with the recipe after it changed from outside of them.
    fn settle(&mut self) {
        self.hex.clear();
        // The boxes at the end of a blueprint are nothing to read.
        let text = text_of(&self.rec.material.source);
        if self.code != text { (self.code, self.code_error) = (text.to_string(), None) }
        self.own_name = if materials::built_in().iter().any(|m| m.name == self.rec.material.name) { format!("my_{}", self.rec.material.name) } else { self.rec.material.name.clone() };
        if is_photo(&self.rec.material) { self.photo = None }
        self.look = self.exact().unwrap_or(if self.look <= self.rec.material.program.looks.len() { self.look } else { 0 });
        self.saving = Saving::No;
    }

    /// The look that has exactly these settings; 0 is the material as it comes.
    fn exact(&self) -> Option<usize> {
        let m = &self.rec.material;
        (0..=m.program.looks.len()).find(|k| m.entry(*k).is_ok_and(|c| c == self.rec.controls))
    }

    /// Change the recipe as one step that Undo takes back.
    fn step(&mut self, new: Recipe) {
        if same(&new, &self.rec) { return }
        if text_of(&new.material.source) != text_of(&self.rec.material.source) { self.keep_draft() }
        self.remember(self.rec.clone());
        if new.material.name != self.rec.material.name { self.note = None; self.look = 0 } // it was about the old one
        self.rec = new;
        self.step_open = true; // the frame's own check must not count it again
        self.settle();
    }

    fn remember(&mut self, r: Recipe) {
        self.future.clear();
        self.history.push(r);
        if self.history.len() > 200 { self.history.remove(0); }
    }

    fn undo(&mut self) {
        if let Some(r) = self.history.pop() { self.future.push(std::mem::replace(&mut self.rec, r)); self.step_open = true; self.settle(); }
    }

    fn redo(&mut self) {
        if let Some(r) = self.future.pop() { self.history.push(std::mem::replace(&mut self.rec, r)); self.step_open = true; self.settle(); }
    }

    /// Boxes that are not in the library yet stay within reach when something else takes their place.
    fn keep_draft(&mut self) {
        let m = &self.rec.material;
        if !has_board(&m.source) || self.in_library() { return }
        let d = (m.name.clone(), m.source.clone());
        self.drafts.retain(|x| x.0 != d.0 && text_of(&x.1) != text_of(&d.1));
        self.drafts.insert(0, d);
        self.drafts.truncate(DRAFTS);
    }

    fn say(&mut self, text: impl Into<String>, bad: bool) { self.note = Some((text.into(), bad, Instant::now())) }

    /// Remember settings of your own before something else takes their place.
    fn put_aside(&mut self) {
        if is_photo(&self.rec.material) || self.exact().is_none() { self.kept.insert(self.rec.material.name.clone(), self.rec.controls.clone()); }
    }

    /// An entry of the library, exactly as its picture shows it.
    fn choose(&mut self, m: &Arc<Material>, k: usize) {
        self.put_aside();
        if is_photo(m) {
            match m.resolve(&self.kept.get(&m.name).cloned().unwrap_or_default()) {
                Ok(controls) => { self.draw_error = None; self.step(Recipe { material: m.clone(), controls, ..self.rec.clone() }) }
                Err(_) => self.work.pick(For::Photo), // without a picture yet
            }
        } else if let Ok(controls) = m.entry(k) {
            self.draw_error = None;
            self.step(Recipe { material: m.clone(), controls, seed: 1, relief: 1.0, tiles: self.rec.tiles });
            self.look = k;
        }
    }

    // ------------------------------------------------------------ boxes and wires

    /// Bring the boxes in line with the material on the table.
    fn set_desk(&mut self) {
        let m = self.rec.material.clone();
        let c = &self.rec.controls;
        if let Some(d) = &mut self.desk && d.source == m.source {
            if d.around.as_ref().is_some_and(|a| a != c) { d.instead(Board::around(&m.name, c), &m.source, Some(c.clone()), Fit::No); self.ask_pictures() }
            else if d.around.is_none() && d.written.controls != *c {
                // Sliders were moved on the Settings page: the boxes follow.
                for (id, name) in d.board.settings() { if let (Some(v), Some(b)) = (c.get(&name), d.board.block_mut(id)) { b.set(if b.kind == "tint" { "color" } else { "value" }, v.clone()) } }
                d.written = d.board.write(None);
                self.ask_pictures();
            }
            return;
        }
        let known = self.in_library();
        let (board, around) = match Board::read(&m.source) {
            Some((mut b, false)) => {
                for (id, name) in b.settings() { if let (Some(v), Some(x)) = (c.get(&name), b.block_mut(id)) { x.set(if x.kind == "tint" { "color" } else { "value" }, v.clone()) } }
                (b, None)
            }
            _ if is_photo(&m) => {
                let mut b = starters().pop().unwrap().2;
                if let Some(p) = b.blocks.iter_mut().find(|b| b.kind == "picture") { for k in ["zoom", "even"] { if let Some(v) = c.get(k) { p.set(k, v.clone()) } } p.set("file", c["image"].clone()) }
                (b, Some(c.clone()))
            }
            _ if known => (Board::around(&m.name, c), Some(c.clone())),
            _ => { self.desk = None; return } // text that somebody wrote
        };
        let other = self.sent.as_ref().is_none_or(|s| s.0.material.name != m.name);
        match &mut self.desk { Some(d) => d.instead(board, &m.source, around, if other || d.around.is_some() { Fit::Open } else { Fit::No }), None => self.desk = Some(Desk::new(board, &m.source, around)) }
        self.ask_pictures();
    }

    fn ask_pictures(&self) {
        let Some(d) = &self.desk else { return };
        let Ok(m) = Material::new("board", &d.written.source) else { return };
        let Ok(controls) = m.resolve(&d.written.controls) else { return };
        self.work.boxes(Recipe { material: Arc::new(m), controls, seed: self.rec.seed, relief: 1.0, tiles: 1 }, d.written.shows.clone(), self.fine);
    }

    /// What was changed on the boxes becomes the material on the table.
    fn from_desk(&mut self) {
        let Some(d) = &mut self.desk else { return };
        let old = self.rec.material.clone();
        // A sentence that somebody wrote about it stays.
        let own = has_board(&old.source) && !old.program.about.starts_with("Made of boxes");
        let look = d.changed == Change::Look;
        d.changed = Change::No;
        d.written = d.board.write(own.then_some(old.program.about.as_str()));
        d.around = None;
        d.source = d.written.source.clone();
        let name = if !old.built_in && has_board(&old.source) { old.name.clone() } else {
            let base = format!("my_{}", if is_photo(&old) { "picture" } else { old.name.trim_start_matches("my_") });
            self.free_name(&base)
        };
        let d = self.desk.as_ref().unwrap();
        match Material::new(&name, &d.source).map_err(|e| e.to_string()).and_then(|m| Ok((m.resolve(&d.written.controls)?, m))) {
            Ok((controls, m)) => {
                self.rec = Recipe { material: Arc::new(m), controls, ..self.rec.clone() };
                self.look = 0;
                self.settle();
                if look { self.draw_error = None; self.ask_pictures() }
            }
            Err(e) => self.say(e, true),
        }
    }

    /// `my_moss`, or `my_moss_2` if there is one already.
    fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.list.iter().any(|m| m.name == n);
        if !taken(base) { base.into() } else { (2..).map(|k| format!("{base}_{k}")).find(|n| !taken(n)).unwrap() }
    }

    /// Put another board on the table.
    fn start_board(&mut self, name: &str, board: &Board) {
        let w = board.write(None);
        let name = self.free_name(name);
        match Material::new(&name, &w.source).map_err(|e| e.to_string()).and_then(|m| Ok((m.resolve(&w.controls)?, m))) {
            Ok((controls, m)) => { self.put_aside(); self.draw_error = None; self.step(Recipe { material: Arc::new(m), controls, seed: 1, relief: 1.0, tiles: self.rec.tiles }); if let Some(d) = &mut self.desk { d.fit = Fit::Open } }
            Err(e) => self.say(e, true),
        }
    }

    fn open_draft(&mut self, k: usize) {
        let (name, source) = self.drafts.remove(k);
        if let Ok(m) = Material::new(&name, &source) && let Ok(controls) = m.resolve(&Map::new()) { self.put_aside(); self.step(Recipe { material: Arc::new(m), controls, seed: 1, relief: 1.0, tiles: self.rec.tiles }) }
    }

    /// The texture lies flat, and a brush goes over it, or something is stuck on.
    fn by_hand(&mut self, ui: &mut Ui) {
        let (Some(mut easel), Some(d)) = (self.easel.take(), &self.desk) else { return };
        let Some(b) = d.board.block(easel.id()).filter(|b| b.kind == easel.kind()).cloned() else { return };
        let (view, shot) = (self.view.as_ref().ok().cloned(), self.shot);
        let sheet = |ui: &Ui, area: Rect, tile: Rect| {
            let Some(v) = view else { return };
            let (mid, half) = (tile.center() - area.center(), area.size() / 2.0);
            let shot = Shot { sheet: Some([mid.x / half.x, -mid.y / half.y, tile.width() / area.width(), tile.height() / area.height()]), ..shot };
            ui.painter().add(egui::PaintCallback { rect: area, callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let px = info.viewport_in_pixels();
                v.lock().unwrap().draw(painter.gl(), &shot, px.width_px as f32, px.height_px as f32);
            })) });
        };
        let used = d.board.used().contains(&b.id);
        let part = match easel { Hands::Paint(_) => "strokes", Hands::Stick(_) => "places" };
        let was = b.text(part);
        let did = match &mut easel {
            Hands::Paint(e) => {
                // What is being painted: whatever the layer behind it lays on top.
                let over = d.board.wires.iter().find(|w| w.from.0 == b.id && w.to.1 == "mask").and_then(|w| d.board.wire_to(w.to.0, "over")).and_then(|w| d.board.block(w.from.0));
                e.show(ui, &mut self.brush, &Scene { strokes: &was, used, title: over.map_or("Paint by hand".into(), |o| o.title()), tint: self.tint }, sheet)
            }
            Hands::Stick(e) => {
                let what = d.board.wire_to(b.id, "sticker").and_then(|w| d.board.block(w.from.0));
                e.show(ui, &mut self.hand, &stick::Scene { places: &was, used, title: what.map_or("Stick on".into(), |o| o.title()), picture: what.and_then(|o| d.pics.get(&o.id)).map(|p| p.0.id()) }, sheet)
            }
        };
        match did {
            Did::Done => { if let Some(d) = &mut self.desk { d.fit = Fit::Open } return }
            Did::Full => self.say(if part == "places" { "That is as many as fit into one box. Add another Stick on box." } else { "That is as much as fits into one box. Add another Paint by hand box." }, true),
            Did::Changed(text) if text != was => {
                if let Some(d) = &mut self.desk && let Some(b) = d.board.block_mut(easel.id()) { b.set(part, json!(text)); d.changed = Change::Look }
                self.from_desk();
            }
            _ => {}
        }
        self.easel = Some(easel);
    }

    fn blueprint(&mut self, ui: &mut Ui) {
        self.set_desk();
        if let Some(e) = &self.easel {
            if self.desk.as_ref().is_some_and(|d| d.board.block(e.id()).is_some_and(|b| b.kind == e.kind())) { return self.by_hand(ui) }
            self.easel = None;
        }
        egui::Panel::top("tools").frame(Frame::new().fill(PAPER).inner_margin(Margin::symmetric(12, 8))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
            if ui.button(if self.beside { "Hide library" } else { "Show library" }).clicked() { self.beside = !self.beside }
            let ready = self.desk.is_some();
            let add = ui.add_enabled(ready, egui::Button::new("Add a box"));
            if add.clicked() && let Some(d) = &mut self.desk { d.menu_from_button(add.rect.left_bottom() + vec2(0.0, 6.0)) }
            let mut open: Option<(String, Board)> = None;
            let mut draft = None;
            let mut own = None;
            ui.menu_button("Start with", |ui| {
                ui.set_width(250.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.spacing_mut().interact_size.y = 26.0;
                let line = |ui: &mut Ui, text: &str, about: &str| ui.add(egui::Button::selectable(false, text).min_size(vec2(250.0, 26.0))).on_hover_text(about).clicked();
                let part = |ui: &mut Ui, text: &str| { ui.add_space(6.0); ui.label(RichText::new(text).font(head(14.0)).color(SOFT)); };
                if line(ui, "Nothing", "Only the box for the finished texture") { open = Some(("my_texture".into(), Board::empty())) }
                part(ui, "Examples");
                for (name, about, b) in starters() { if line(ui, name, about) { open = Some((simple(&format!("my_{}", name.to_lowercase().trim_start_matches("your own ").trim_start_matches("from your "))), b)) } }
                if !self.drafts.is_empty() { part(ui, "Not in your library yet"); }
                for (k, d) in self.drafts.iter().enumerate() { if line(ui, &nice(&d.0), "You left this one without adding it to your library") { draft = Some(k) } }
                let yours: Vec<_> = self.list.iter().filter(|m| !m.built_in && has_board(&m.source)).cloned().collect();
                if !yours.is_empty() { part(ui, "Your own"); }
                for m in yours { if line(ui, &nice(&m.name), &m.program.about) { own = Some(m) } }
            });
            if let Some((name, b)) = open { self.start_board(&name, &b) }
            if let Some(k) = draft { self.open_draft(k) }
            if let Some(m) = own { self.choose(&m, 0) }
            if ui.add_enabled(ready, egui::Button::new("Tidy up")).on_hover_text("Puts the boxes in order").clicked() && let Some(d) = &mut self.desk { d.tidy() }
            if ui.add_enabled(ready, egui::Button::new("Show all")).on_hover_text("Key F").clicked() && let Some(d) = &mut self.desk { d.fit = Fit::All }
            self.layout_menu(ui, false);
        }));
        if self.desk.is_some() {
            egui::Panel::bottom("hint").show_separator_line(false).frame(Frame::new().fill(PAPER).inner_margin(Margin::symmetric(14, 6))).show(ui, |ui| {
                let empty = self.desk.as_ref().is_some_and(|d| d.board.blocks.len() < 2);
                let text = if empty { "Click a texture on the left to begin with it, or right-click here for a box of your own." } else { "Drag from dot to dot to connect. Drag the edge or corner of a box to resize it. Right-click for a new box, Del removes one." };
                ui.add(egui::Label::new(RichText::new(text).small().color(SOFT)).truncate());
            });
        }
        let shelf_list = self.list.clone();
        let tint = self.tint;
        let Some(mut d) = self.desk.take() else { return self.no_boxes(ui) };
        let acts = egui::CentralPanel::no_frame().show(ui, |ui| d.show(ui, &Shelf { list: &shelf_list, picture: &|m, k| self.picture(m, k), tint })).inner;
        let ready = d.changed == Change::Look || d.changed == Change::Moved && !ui.input(|i| i.pointer.any_down());
        // A box that was pulled large needs a sharper picture.
        let fine = d.pixels();
        self.desk = Some(d);
        if fine != self.fine && !ui.input(|i| i.pointer.any_down()) { self.fine = fine; if !ready { self.ask_pictures() } }
        for a in acts { match a { Act::Say(text) => self.say(text, true), Act::Pick(id) => self.work.pick(For::Box(id)), Act::Paint(id) => self.easel = self.desk.as_ref().and_then(|d| Hands::of(d, id)) } }
        if ready { self.from_desk() }
    }

    /// The material on the table is text that nobody made from boxes.
    fn no_boxes(&mut self, ui: &mut Ui) {
        let by_hand = has_board(&self.rec.material.source);
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let all = ui.max_rect();
            ui.painter().rect_filled(all, 0.0, TRAY);
            ui.scope_builder(UiBuilder::new().max_rect(Rect::from_center_size(all.center(), vec2(400.0, 230.0))), |ui| {
                ui.label(RichText::new("This one is written as text").font(head(24.0)));
                ui.label(if by_hand { "It was made of boxes, but then its code was changed by hand, so the boxes no longer fit." } else { "Boxes cannot show it from the inside. Add it to your library, and it becomes one box that you can connect with others." });
                ui.add_space(8.0);
                if by_hand && wide(ui, "Go back to the boxes", 400.0).on_hover_text("Takes back what was changed in the code").clicked() && let Some((b, _)) = Board::read(&self.rec.material.source) { let name = self.rec.material.name.clone(); self.start_board(&name, &b) }
                if !self.in_library() { self.library_button(ui) }
                if wide(ui, "Start with nothing", 400.0).clicked() { self.start_board("my_texture", &Board::empty()) }
            });
        });
    }

    fn use_photo(&mut self, path: &Path) {
        let Ok(m) = materials::find("from_photo") else { return };
        let mut c = self.kept.get("from_photo").cloned().unwrap_or_default();
        c.insert("image".into(), json!(path.to_string_lossy()));
        match m.resolve(&c) {
            Ok(controls) => { self.put_aside(); self.step(Recipe { material: self.list.iter().find(|x| is_photo(x)).cloned().unwrap_or(m), controls, ..self.rec.clone() }) }
            Err(e) => self.say(e, true),
        }
    }

    fn read_folder(&mut self) {
        self.folder_seen = folder_state();
        let (yours, broken) = materials::yours();
        let old = std::mem::take(&mut self.list);
        // Keep what did not change, so that nothing is drawn again without need.
        self.list = materials::built_in().iter().cloned().chain(yours.into_iter().map(|m| old.iter().find(|o| o.name == m.name && o.source == m.source).cloned().unwrap_or(m))).collect();
        self.found = None;
        self.broken = broken.into_iter().map(|(n, e)| (n, e.to_string())).collect();
        let fresh: Vec<_> = self.list.iter().filter(|m| !m.built_in && !old.iter().any(|o| Arc::ptr_eq(o, m))).cloned().collect();
        if !old.is_empty() { for m in &fresh { self.work.thumb(m) } }
        // An edited file changes the picture at once.
        if let Some(m) = fresh.iter().find(|m| m.name == self.rec.material.name && !self.rec.material.built_in) {
            let mut c = self.rec.controls.clone();
            c.retain(|k, v| m.control(k).is_some_and(|c| c.read(k, v).is_ok()));
            if let Ok(controls) = m.resolve(&c) { self.rec = Recipe { material: m.clone(), controls, ..self.rec.clone() }; self.step_open = true; self.settle() }
        }
    }

    fn in_library(&self) -> bool { self.list.iter().any(|m| Arc::ptr_eq(m, &self.rec.material) || m.name == self.rec.material.name && m.source == self.rec.material.source) }

    /// See whether an AI made a new preview, or a file in the folder changed.
    fn look_around(&mut self) {
        if self.folder_look.elapsed() < Duration::from_millis(600) { return }
        self.folder_look = Instant::now();
        if folder_state() != self.folder_seen { self.read_folder() }
        let stamp = live::stamp();
        if stamp == self.live_seen { return }
        self.live_seen = stamp;
        let Some(mut job) = live::read() else { return };
        let known = job.get("material").and_then(Value::as_str).and_then(|n| self.list.iter().find(|m| m.name == n)).filter(|m| job.get("code").and_then(Value::as_str) == Some(&m.source)).cloned();
        if known.is_some() { job.remove("code"); }
        let Ok(mut r) = Recipe::read(&job) else { return };
        if let Some(m) = known { r.material = m }
        if r.material.name == self.rec.material.name && r.material.source == self.rec.material.source && r.controls == self.rec.controls && r.seed == self.rec.seed && r.relief == self.rec.relief { return }
        // Never pull something away from under the user's hands.
        if self.matching.is_none() && self.touched.is_none_or(|t| t.elapsed() > Duration::from_secs(20)) {
            let name = nice(&r.material.name);
            self.step(r);
            self.find = true;
            self.say(format!("Your AI is showing you {name}. Undo brings your own back."), false);
        } else { self.waiting = Some(r) }
    }

    fn hear(&mut self, ctx: &egui::Context) {
        while let Ok(n) = self.work.news.try_recv() {
            match n {
                News::Drawn(number, done) => {
                    if self.sent.as_ref().is_none_or(|s| s.2 != number) && number < self.shown.0 { continue }
                    match done {
                        Ok(p) => {
                            if cfg!(feature = "drive") && let Some(s) = &self.sent { eprintln!("{} {} px after {} ms", s.0.material.name, p.n, s.3.elapsed().as_millis()) }
                            if let Ok(v) = &self.view { v.lock().unwrap().load(&self.gl, &p) }
                            self.shown = (number, p.n);
                            self.draw_error = None;
                            // The sliders take on the material's own colour, dark enough to be seen.
                            let top = *p.average.iter().max().unwrap() as f32;
                            let c = p.average.map(|c| (c as f32 * (165.0 / top.max(1.0)).min(1.0)) as u8);
                            self.tint = Color32::from_rgb(c[0], c[1], c[2]);
                        }
                        Err(e) => { self.shown = (number, usize::MAX); self.draw_error = Some(e) }
                    }
                }
                News::Page(i, img) => { self.pages.insert(i, ctx.load_texture(format!("page {i}"), img, SMALL)); }
                News::Thumb(name, k, img) => { self.thumbs.insert((name.clone(), k), ctx.load_texture(name, img, SMALL)); }
                News::Matching(t) => if self.matching.is_some() { self.matching = Some(t) },
                News::Matched(done) => {
                    let cancelled = self.matching.take().is_none();
                    match done {
                        _ if cancelled => {}
                        Ok((r, alike)) => {
                            self.step(r);
                            let stopped = self.work.match_stop.load(Ordering::Relaxed);
                            self.say(if stopped { format!("Stopped at {alike} % alike. Undo brings your settings back.") } else if alike >= 70.0 { format!("Matched, {alike} % alike. Undo brings your settings back.") } else { format!("This is as close as {} gets, {alike} % alike. Another material may fit the photo better.", nice(&self.rec.material.name)) }, false);
                        }
                        Err(e) => self.say(e, true),
                    }
                }
                News::Saved(Ok(folder), name, size) => self.saving = Saving::Done(folder, name, size),
                News::Saved(Err(e), ..) => self.saving = Saving::Failed(e),
                News::Batch(k, failed) => if let Batch::Busy { done, of, .. } = &mut self.batch {
                    *done = k;
                    if k == *of {
                        let good = k - failed.len();
                        self.batch = Batch::Done(good);
                        if let Some(e) = failed.first() { self.say(format!("{} could not be saved. {e}", if failed.len() == 1 { "One".into() } else { failed.len().to_string() }), true) }
                        else { self.say(format!("{good} textures are saved in {}", self.out.display()), false) }
                    }
                },
                News::Picked(For::Photo, p) => self.use_photo(&p),
                News::Picked(For::Match, p) => self.start_match(p),
                News::Picked(For::Model, p) => self.work.model(p, self.wrap),
                News::Model(Ok((m, body, path))) => if let Ok(v) = &self.view {
                    let done = v.lock().unwrap().put(&self.gl, &body);
                    match done {
                        Ok(()) => {
                            // The one from last time comes back quietly.
                            if self.model.is_some() || self.model_file.as_ref() != Some(&path) { self.shot.shape = YOURS }
                            (self.model, self.model_file) = (Some((m, path.clone())), Some(path));
                            self.store_at.get_or_insert_with(|| Instant::now() + Duration::from_secs(3));
                        }
                        Err(e) => self.say(format!("The graphics card did not take this model: {e}"), true),
                    }
                },
                News::Model(Err(e)) => { if self.model.is_none() { self.model_file = None; if self.shot.shape == YOURS { self.shot.shape = 0 } } self.say(e, true) }
                News::Picked(For::Folder, p) => { self.out = p; self.saving = Saving::No }
                News::Picked(For::Box(id), p) => {
                    let good = core::reference(&p.to_string_lossy());
                    if let Err(e) = good { self.say(e, true) }
                    else if let Some(d) = &mut self.desk && let Some(b) = d.board.block_mut(id) {
                        // A picture box, or a texture that has a picture among its settings.
                        let name = b.ins().iter().find(|i| i.edit == texmaker::blueprint::Edit::File).map_or("file".into(), |i| i.name.to_string());
                        b.set(&name, json!(p.to_string_lossy()));
                        d.changed = Change::Look;
                        self.from_desk();
                    }
                }
                News::Boxes(list) => if let Some(d) = &mut self.desk {
                    for p in list {
                        let img = match &p.solid {
                            Some(a) => egui::ColorImage::new([p.side, p.side], p.pixels.iter().zip(a).map(|(c, a)| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], *a)).collect()),
                            None => egui::ColorImage::from_rgb([p.side, p.side], p.pixels.as_flattened()),
                        };
                        let c = Color32::from_rgb(p.average[0], p.average[1], p.average[2]);
                        match d.pics.get_mut(&p.id) { Some(t) => { t.0.set(img, SMALL); t.1 = c } None => { d.pics.insert(p.id, (ctx.load_texture(format!("box {}", p.id), img, SMALL), c)); } }
                    }
                }
            }
        }
    }

    fn start_match(&mut self, photo: PathBuf) {
        self.matching = Some(0.0);
        self.work.find_match(self.rec.clone(), photo);
    }

    fn save(&mut self, replace: bool) {
        let name = self.name();
        match core::place(&name, &self.out) {
            Err(e) => self.saving = Saving::Failed(e),
            Ok((_, true)) if !replace => {
                let (stem, n) = name.rsplit_once('_').and_then(|(a, b)| Some((a, b.parse::<u32>().ok()?))).unwrap_or((&name, 1));
                let other = (n + 1..).map(|k| format!("{stem}_{k}")).find(|o| core::place(o, &self.out).is_ok_and(|p| !p.1)).unwrap();
                self.saving = Saving::Exists(other);
            }
            Ok(_) => {
                self.saving = Saving::Busy(Instant::now());
                self.work.save(self.rec.clone(), self.size, ENGINES[self.engine].0, &name, self.out.clone());
            }
        }
    }

    fn name(&self) -> String {
        let given = self.names.get(&self.full_name()).map_or("", |s| s.trim_matches(['_', '-']));
        if !given.is_empty() { given.into() } else if is_photo(&self.rec.material) { "my_picture".into() } else { self.full_name() }
    }

    // ---------------------------------------------------------------- favorites

    fn starred(&self, m: &Material, k: usize) -> bool { let look = m.look_name(k).unwrap_or(""); self.stars.iter().any(|s| s.0 == m.name && s.1 == look) }

    fn set_star(&mut self, m: &Material, k: usize) {
        let new = (m.name.clone(), m.look_name(k).unwrap_or("").to_string());
        if let Some(i) = self.stars.iter().position(|s| *s == new) { self.stars.remove(i); } else { self.stars.push(new) }
        if !matches!(self.batch, Batch::Busy { .. }) { self.batch = Batch::No }
    }

    /// The marked entries that are in the library, the oldest star first.
    fn favorites(&self) -> Vec<Entry> {
        self.stars.iter().filter_map(|(name, look)| {
            let m = self.list.iter().find(|m| m.name == *name)?;
            let k = (0..=m.program.looks.len()).find(|k| m.look_name(*k).unwrap_or("") == look)?;
            Some((m.clone(), k))
        }).collect()
    }

    /// Write all favorites into the folder, with what is set beside the button Save texture.
    /// `replace` says what to do with those that are there already.
    fn save_all(&mut self, replace: Option<bool>) {
        let all: Vec<(Entry, String)> = self.favorites().into_iter().map(|e| { let n = entry_name(&e.0, e.1); (e, n) }).collect();
        let there = |n: &str| core::place(n, &self.out).is_ok_and(|p| p.1);
        let old = all.iter().filter(|e| there(&e.1)).count();
        if old > 0 && replace.is_none() { self.batch = Batch::Ask(old); return }
        let list: Vec<(Recipe, String)> = all.iter().filter(|e| replace != Some(false) || !there(&e.1)).filter_map(|((m, k), n)| {
            let controls = m.resolve(&m.entry(*k).unwrap_or_default()).ok()?;
            Some((Recipe { material: m.clone(), controls, seed: 1, relief: 1.0, tiles: self.rec.tiles }, n.clone()))
        }).collect();
        if list.is_empty() { self.batch = Batch::Done(0); return }
        let stop = Arc::new(AtomicBool::new(false));
        self.batch = Batch::Busy { done: 0, of: list.len(), stop: stop.clone() };
        self.work.save_all(list, self.size, ENGINES[self.engine].0, self.out.clone(), stop);
    }

    /// Right of the word Favorites.
    fn save_all_bar(&mut self, ui: &mut Ui, r: Rect) {
        let mut go = None;
        let mut stop = false;
        ui.scope_builder(UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = vec2(9.0, 3.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            match &self.batch {
                Batch::Ask(old) => {
                    if ui.button("Only new").on_hover_text(format!("{old} are in the folder already and stay as they are")).clicked() { go = Some(Some(false)) }
                    if ui.button(format!("Replace {old}")).on_hover_text(format!("{old} are in the folder already and are written again")).clicked() { go = Some(Some(true)) }
                }
                Batch::Busy { done, of, .. } => {
                    ui.ctx().request_repaint_after(Duration::from_millis(500));
                    if ui.button("Stop").on_hover_text("What is saved stays").clicked() { stop = true }
                    ui.label(RichText::new(format!("Saving {} of {of}", done + 1)).color(SOFT));
                }
                Batch::Done(n) => {
                    if ui.button("Open the folder").clicked() { explore(&[self.out.as_os_str()]) }
                    ui.label(RichText::new(if *n == 0 { "All there".into() } else { format!("{n} saved") }).color(SOFT));
                }
                Batch::No => {
                    let hint = format!("Saves each of them at {} px into {}. You can change both at the lower right.", self.size, self.out.display());
                    if ui.button("Save all").on_hover_text(hint).clicked() { go = Some(None) }
                }
            }
        });
        if stop && let Batch::Busy { done, stop, .. } = &self.batch { stop.store(true, Ordering::Relaxed); self.batch = Batch::Done(*done) }
        if let Some(replace) = go { self.save_all(replace) }
    }

    /// `crystals`, or `crystals_emerald` for a look.
    fn full_name(&self) -> String {
        let m = &self.rec.material;
        entry_name(m, self.look)
    }

    fn surprise(&mut self) {
        // Start from a look that works, then push it around, so the result stays believable.
        let m = self.rec.material.clone();
        let mut r = Rng::new(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos()), "surprise");
        let mut v = Map::new();
        let looks = &m.program.looks;
        let k = (r.next() * (looks.len() + 1) as f64) as usize;
        if k > 0 { v = m.look(&looks[k - 1].0).unwrap() }
        for (k, c, ..) in &m.program.controls { if *c == Control::Picture { v.insert(k.clone(), self.rec.controls[k].clone()); } }
        let Ok(mut v) = m.resolve(&v) else { return };
        let turn = (r.next() - 0.5) * 70.0;
        for (k, c, ..) in &m.program.controls {
            let now = &v[k];
            let new = match c {
                Control::Dial { .. } if k != "zoom" && k != "metal" && k != "metallic" && k != "cutout" => json!(((now.as_f64().unwrap() + (r.next() - 0.5) * 0.7).clamp(0.0, 1.0) * 100.0).round() / 100.0),
                Control::Count { lo, hi, .. } if now.as_i64() != Some(0) => json!((now.as_f64().unwrap() * (0.7 + r.next() * 0.7)).round().clamp(*lo as f64, *hi as f64) as i64),
                Control::Color { .. } => json!(turn_hue(now.as_str().unwrap(), turn)),
                _ => continue,
            };
            if let Ok(x) = c.read(k, &new) { v.insert(k.clone(), x); }
        }
        let new = Recipe { material: m, controls: v, seed: 1 + (r.next() * 99999.0) as u32, relief: self.rec.relief, tiles: self.rec.tiles };
        self.step(new);
    }

    fn keep(&self) -> Map<String, Value> {
        let mut rec = self.rec.json();
        if !self.in_library() { rec.insert("code".into(), json!(self.rec.material.source)); }
        json!({
            "window": self.window.0, "maximized": self.window.1, "light": LIGHTS[self.shot.light].name, "shape": SHAPES[self.shot.shape], "tiles": self.shot.tiles, "spin": self.spin,
            "page": if self.page == Page::Blueprint { "blueprint" } else { "settings" }, "beside": self.beside, "model": self.model_file, "wrap": self.wrap, "brush": [self.brush.size, self.brush.soft, self.brush.power], "drafts": self.drafts,
            "updates": self.fresh.alone, "room": self.room.json(), "stars": self.stars, "size": self.size, "engine": ENGINES[self.engine].0, "out": self.out, "rec": rec, "kept": self.kept,
        }).as_object().unwrap().clone()
    }

    // ---------------------------------------------------------------- the library

    /// The picture of an entry, and which part of its page it is.
    fn picture(&self, m: &Material, k: usize) -> Option<(egui::TextureId, Rect)> {
        let whole = |t: &TextureHandle| (t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        if is_photo(m) { return self.photo.as_ref().map(whole) }
        let Some(i) = materials::in_sheet(m, k) else { return self.thumbs.get(&(m.name.clone(), k)).map(whole) };
        let (across, side) = (materials::SHEET_ACROSS, materials::SHEET_SIDE as f32);
        let page = self.pages.get(&(i / (across * PAGE)))?;
        let at = vec2((i % across) as f32, (i / across % PAGE) as f32) * side / page.resolution_vec2();
        Some((page.id(), Rect::from_min_size(at.to_pos2(), vec2(side, side) / page.resolution_vec2())))
    }

    /// What there is to say about a newer version, above the button for the AI.
    fn new_version(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        match self.fresh.now() {
            Now::Out(new) => {
                ui.label(RichText::new(format!("Version {} is out", new.version)).font(head(17.0)));
                if self.fresh.home.is_some() {
                    if wide(ui, "Update now", width).on_hover_text("Your own materials, favorites and settings stay").clicked() { self.fresh.get(new) }
                } else if wide(ui, "Show the download", width).clicked() { explore(&[update::PAGE.as_ref()]) }
                ui.add_space(6.0);
            }
            Now::Getting(x) => {
                ui.label(RichText::new("Getting the new version").font(head(17.0)));
                ui.add(egui::ProgressBar::new(x).desired_width(width).fill(INK));
                ui.add_space(6.0);
            }
            Now::Ready(version) => {
                ui.label(RichText::new(format!("Version {version} is ready")).font(head(17.0)));
                let busy = matches!(self.saving, Saving::Busy(_)) || matches!(self.batch, Batch::Busy { .. });
                if ui.add_enabled_ui(!busy, |ui| wide(ui, "Restart now", width)).inner.on_hover_text("Everything is as it was afterwards").on_disabled_hover_text("As soon as all textures are saved").clicked() { self.restart(ui.ctx()) }
                ui.add_space(6.0);
            }
            Now::Failed(e) => {
                ui.add(egui::Label::new(RichText::new(format!("No update: {e}")).color(BAD)).wrap());
                ui.horizontal(|ui| {
                    if ui.button("Try again").clicked() { self.fresh.look(true) }
                    if ui.button("Show the download").clicked() { explore(&[update::PAGE.as_ref()]) }
                });
                ui.add_space(6.0);
            }
            Now::Quiet | Now::Looking | Now::Newest => {}
        }
    }

    /// Open the new version with all that is on the table, and close this one.
    fn restart(&mut self, ctx: &egui::Context) {
        store::save(self.keep());
        let Some(home) = &self.fresh.home else { return };
        match std::process::Command::new(home.join("Texture Maker.exe")).spawn() {
            Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.say(format!("The new version did not start: {e}. Close this window and open it yourself."), true),
        }
    }

    fn library(&mut self, ui: &mut Ui) {
        let mut enter = false;
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let count: usize = self.list.iter().filter(|m| !is_photo(m)).map(|m| 1 + m.program.looks.len()).sum();
            let e = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(if self.page == Page::Blueprint { format!("{count} textures to add as boxes") } else { format!("Search {count} textures") }).desired_width(ui.available_width() - 14.0).margin(Margin::symmetric(9, 7)));
            enter = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        egui::Panel::bottom("ai").frame(Frame::new().inner_margin(Margin::symmetric(14, 12))).show_separator_line(true).show(ui, |ui| {
            self.new_version(ui);
            if wide(ui, "Use with Claude or another AI", ui.available_width()).clicked() { self.help = true }
            ui.horizontal(|ui| {
                let now = self.fresh.now();
                let text = match &now { Now::Looking => "Looking for a new version".into(), Now::Newest => format!("Version {VERSION}, the newest"), _ => format!("Version {VERSION}") };
                ui.label(RichText::new(text).small().color(SOFT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.menu_button(RichText::new("Updates").small(), |ui| {
                    ui.set_width(250.0);
                    if ui.add_enabled(!matches!(now, Now::Looking | Now::Getting(_) | Now::Ready(_)), egui::Button::new("Look for a new version")).clicked() { self.fresh.look(true); ui.close() }
                    if ui.checkbox(&mut self.fresh.alone, "Look every time it opens").on_hover_text("Asks GitHub for the number of the newest version. Nothing about you or your textures is sent.").changed() { self.store_at = Some(Instant::now()) }
                }); self.layout_menu(ui, true) });
            });
            ui.label(RichText::new("Made by PCL Studios").small().color(SOFT));
        });

        // What there is to see: all of it by group, or what the search found, best first.
        let searching = !self.search.trim().is_empty();
        if searching && self.found.as_ref().is_none_or(|f| f.0 != self.search) { self.found = Some((self.search.clone(), materials::search(&self.list, &self.search))) }
        enum Cell { Entry(Entry), Broken(usize) }
        let mut groups: Vec<(String, Vec<Cell>)> = vec![];
        if searching { groups.push((String::new(), self.found.iter().flat_map(|f| f.1.iter().cloned().map(Cell::Entry)).collect())) }
        else {
            for m in self.list.iter().filter(|m| is_photo(m)).chain(self.list.iter().filter(|m| !m.built_in)).chain(self.list.iter().filter(|m| m.built_in && !is_photo(m))) {
                let g = if m.built_in { m.program.group.as_str() } else { "Yours" };
                if !groups.iter().any(|x| x.0 == g) { groups.push((g.into(), vec![])) }
                groups.iter_mut().find(|x| x.0 == g).unwrap().1.extend((0..=if is_photo(m) { 0 } else { m.program.looks.len() }).map(|k| Cell::Entry((m.clone(), k))));
            }
            if let Some(yours) = groups.first_mut() { yours.1.extend((0..self.broken.len()).map(Cell::Broken)) }
            let stars = self.favorites();
            if !stars.is_empty() { groups.insert(1.min(groups.len()), (FAVORITES.into(), stars.into_iter().map(Cell::Entry).collect())) }
        }

        // Where everything stands, so that only what is in view has to be drawn.
        const HEAD: f32 = 40.0;
        let room = ui.available_width() - 14.0 - 6.0 - 12.0;
        let across = ((room + 4.0) / 86.0).floor().max(3.0) as usize;
        let width = ((room + 4.0) / across as f32).floor() - 4.0;
        let step = SAMPLE + 4.0;
        let mut y = 0.0;
        let tops: Vec<f32> = groups.iter().map(|(name, cells)| { let top = y; y += if name.is_empty() { 8.0 } else { HEAD } + cells.len().div_ceil(across) as f32 * step; top }).collect();
        let total = y + 16.0;

        let mut jump = None;
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            if searching {
                ui.set_height(28.0);
                let n = groups[0].1.len();
                ui.label(RichText::new(if n == 1 { "1 texture".into() } else { format!("{n} textures") }).color(SOFT));
            } else {
                ui.spacing_mut().interact_size.y = 28.0;
                let menu = egui::ComboBox::from_id_salt("group").width(ui.available_width() - 14.0).height(600.0).selected_text(RichText::new(&self.group).font(head(17.0))).show_ui(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 22.0;
                    ui.spacing_mut().button_padding.y = 3.0;
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for (i, (name, cells)) in groups.iter().enumerate() { if ui.selectable_label(*name == self.group, format!("{name}  ({})", cells.len())).clicked() { jump = Some(tops[i]) } }
                });
                menu.response.on_hover_text("Go to a group");
            }
        });
        ui.add_space(4.0);

        let mut alone: Option<Entry> = None;
        let mut over: Option<(Entry, How)> = None;
        let mut chosen: Option<Entry> = match groups[0].1.first() { Some(Cell::Entry(e)) if enter && searching => Some(e.clone()), _ => None };
        if self.find {
            // Bring the chosen entry into view once.
            for ((name, cells), top) in groups.iter().zip(&tops) {
                if name != FAVORITES && let Some(i) = cells.iter().position(|c| matches!(c, Cell::Entry((m, k)) if Arc::ptr_eq(m, &self.rec.material) && (*k == self.look || is_photo(m)))) {
                    jump = Some((top + HEAD + (i / across) as f32 * step - (ui.available_height() - step) / 2.0).max(0.0));
                }
            }
            self.find = false;
        }
        let mut star: Option<Entry> = None;
        let mut bar = None;
        let mut area = egui::ScrollArea::vertical().id_salt(searching).auto_shrink(false);
        if let Some(y) = jump { area = area.vertical_scroll_offset(y) }
        area.show_viewport(ui, |ui, view| {
            ui.set_height(total);
            let origin = ui.min_rect().min + vec2(14.0, 0.0);
            // One row more on both sides, so that the keyboard finds its way on.
            let (from, to) = (view.top() - step, view.bottom() + step);
            // The last group that begins above is the one in view. Its name stands in the list on top, which is already
            // drawn: once more then, but only if it is another one.
            if !searching && let Some(((name, _), _)) = groups.iter().zip(&tops).rfind(|(_, top)| **top <= view.top() + 1.0) && self.group != *name { self.group = name.clone(); ui.ctx().request_repaint() }
            for ((name, cells), top) in groups.iter().zip(&tops) {
                let start = top + if name.is_empty() { 8.0 } else { HEAD };
                if !name.is_empty() && *top < to && start > from { ui.painter().text(origin + vec2(0.0, top + 26.0), Align2::LEFT_CENTER, name, head(17.0), INK); }
                if name == FAVORITES && *top < to && start > from { bar = Some((Rect::from_min_max(origin + vec2(90.0, top + 11.0), origin + vec2(room, top + 41.0)), ui.clip_rect())) }
                let first = ((from - start) / step).floor().max(0.0) as usize * across;
                let last = (((to - start) / step).ceil().max(0.0) as usize * across).min(cells.len());
                for (i, cell) in cells.iter().enumerate().take(last).skip(first) {
                    let r = Rect::from_min_size(origin + vec2((i % across) as f32 * (width + 4.0), start + (i / across) as f32 * step), vec2(width, SAMPLE));
                    match cell {
                        Cell::Entry((m, k)) => {
                            let mine = is_photo(m);
                            let title = if mine { "Your picture".into() } else { nice(&m.name) };
                            let look = m.look_name(*k).filter(|_| !mine);
                            let s = Sample { name: look.unwrap_or(&title), pic: self.picture(m, *k), plus: mine, first: look.is_none(), chosen: Arc::ptr_eq(m, &self.rec.material) && (mine || *k == self.look), bad: false, star: (!mine).then(|| self.starred(m, *k)) };
                            let (hit, marked) = sample(ui, r, ui.scope_id().with((name == FAVORITES, &m.name, m.built_in, *k)), &s);
                            if marked { star = Some((m.clone(), *k)) }
                            let hit = hit.on_hover_ui(|ui| {
                                ui.set_max_width(260.0);
                                if let Some(l) = look { ui.label(RichText::new(format!("{title}: {l}")).font(head(15.0))); }
                                ui.label(&m.program.about);
                                if m.program.group == core::STICKERS && !self.rec.sticker() { ui.label(RichText::new("Right-click to stick it on the texture you see.").color(SOFT)); }
                            });
                            if hit.gained_focus() { hit.scroll_to_me(None) }
                            if hit.clicked() { chosen = Some((m.clone(), *k)) }
                            let sticker = m.program.group == core::STICKERS;
                            if m.path.is_some() || self.page == Page::Blueprint || sticker { hit.context_menu(|ui| {
                                if sticker && !self.rec.sticker() && ui.button("Stick it on the texture").on_hover_text("You click where it goes").clicked() { over = Some(((m.clone(), *k), How::Stick)) }
                                if self.page == Page::Blueprint {
                                    if self.desk.is_some() && !is_photo(m) && !sticker && ui.button("Lay it over the texture").on_hover_text("It grows on what you have, in patches that you can change").clicked() { over = Some(((m.clone(), *k), How::Lay)) }
                                    if self.desk.is_some() && !is_photo(m) && !sticker && ui.button("Paint it on by hand").on_hover_text("You say with a brush where it goes").clicked() { over = Some(((m.clone(), *k), How::Paint)) }
                                    if ui.button("Open it instead of these boxes").clicked() { alone = Some((m.clone(), *k)) }
                                }
                                let Some(p) = &m.path else { return };
                                if ui.button("Show the file").clicked() { show_file(p) }
                                if ui.button("Edit the code").clicked() { alone = Some((m.clone(), *k)); self.page = Page::Code }
                            }); }
                        }
                        Cell::Broken(b) => {
                            let (n, e) = &self.broken[*b];
                            sample(ui, r, ui.scope_id().with(("broken", n)), &Sample { name: &nice(n), pic: None, plus: false, first: true, chosen: false, bad: true, star: None }).0.on_hover_text(format!("This file has a mistake. {e}"));
                        }
                    }
                }
            }
            if searching && groups[0].1.is_empty() { ui.painter().text(origin + vec2(0.0, 14.0), Align2::LEFT_TOP, "Nothing by that name.\nAn AI can make it for you:\npress the button below.", FontId::proportional(15.0), INK); }
        });
        if let Some((r, clip)) = bar { ui.scope_builder(UiBuilder::new().max_rect(r), |ui| { ui.set_clip_rect(clip); self.save_all_bar(ui, r) }); }
        if let Some((m, k)) = star { self.set_star(&m, k) }
        let itself = |m: &Material| m.name == self.rec.material.name && has_board(&m.source);
        if let Some(((m, k), how)) = over {
            if itself(&m) { return self.say("A texture cannot be a part of itself.", true) }
            if self.page != Page::Blueprint { self.page = Page::Blueprint; self.set_desk() }
            let Some(d) = &mut self.desk else { return self.say("This texture is written as code, without boxes. In code: stick(under, sticker, x, y).", true) };
            let c = m.entry(k).unwrap_or_default();
            self.easel = match how { How::Stick => d.stick_on(&m.name, &c).map(|id| Hands::Stick(Sticker::new(id))), _ => d.lay_over(&m.name, &c, how == How::Paint).map(|id| Hands::Paint(Easel::new(id))) };
            self.from_desk();
        }
        else if let Some((m, k)) = alone { self.choose(&m, k) }
        else if let Some((m, k)) = chosen {
            let own = itself(&m);
            if self.page == Page::Blueprint && let Some(d) = &mut self.desk {
                // Beside the boxes, a click brings one more.
                if is_photo(&m) { let id = d.add_picture(None); self.work.pick(For::Box(id)) }
                else if own { return self.say("A texture cannot be a part of itself.", true) }
                else if m.program.group == core::STICKERS && !self.rec.sticker() { self.easel = d.stick_on(&m.name, &m.entry(k).unwrap_or_default()).map(|id| Hands::Stick(Sticker::new(id))) }
                else { d.add_texture(&m.name, &m.entry(k).unwrap_or_default()) }
                self.from_desk();
            } else if is_photo(&m) && Arc::ptr_eq(&m, &self.rec.material) { self.work.pick(For::Photo) } else { self.choose(&m, k) }
        }
    }

    // ------------------------------------------------------------------ the studio

    fn studio(&mut self, ui: &mut Ui) {
        let all = ui.max_rect();
        let on = if LIGHTS[self.shot.light].dark { Color32::from_rgb(0xe8, 0xe8, 0xee) } else { Color32::from_rgb(0x16, 0x16, 0x15) };
        let hit = ui.interact(all, ui.scope_id().with("studio"), Sense::click_and_drag());
        hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "3D preview. Drag or use the arrow keys to turn it, plus and minus to zoom."));
        if hit.clicked() || hit.dragged() { hit.request_focus() }
        if hit.dragged() {
            let d = hit.drag_delta();
            if hit.dragged_by(egui::PointerButton::Secondary) || ui.input(|i| i.modifiers.shift) { self.shot.sun += d.x * 0.01 } else { self.turn(-d.x * 0.008, d.y * 0.008) }
        }
        if hit.hovered() {
            let s = ui.input(|i| i.smooth_scroll_delta().y);
            if s != 0.0 { self.zoom((-s * 0.0016).exp()) }
        }
        if hit.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(hit.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
            use egui::Key::*;
            for (keys, (a, b), z) in [(vec![ArrowLeft], (0.15, 0.0), 1.0), (vec![ArrowRight], (-0.15, 0.0), 1.0), (vec![ArrowUp], (0.0, 0.1), 1.0), (vec![ArrowDown], (0.0, -0.1), 1.0), (vec![Plus, Equals], (0.0, 0.0), 0.9), (vec![Minus], (0.0, 0.0), 1.1)] {
                if ui.input(|i| keys.iter().any(|k| i.key_pressed(*k))) { self.turn(a, b); self.zoom(z) }
            }
        }
        // Only while somebody may be looking, and not as often as the screen can: a game wants the graphics card too.
        if self.spin && self.shot.show == 0 && !hit.dragged() && ui.input(|i| i.focused) {
            self.shot.yaw += ui.input(|i| i.unstable_dt).min(0.05) * 0.35;
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }

        match &self.view {
            Ok(v) => {
                let mut shot = self.shot;
                if self.rec.sticker() { shot.tiles = self.stuck * if shot.shape == FLOOR && self.way.tiles < 2 { 0.5 } else { 1.0 } }
                let v = v.clone();
                ui.painter().add(egui::PaintCallback { rect: all, callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                    let px = info.viewport_in_pixels();
                    v.lock().unwrap().draw(painter.gl(), &shot, px.width_px as f32, px.height_px as f32);
                })) });
            }
            Err(e) => {
                ui.painter().rect_filled(all, 0.0, Color32::from_gray(0x8f));
                ui.painter().text(all.center(), Align2::CENTER_CENTER, format!("The 3D preview could not start. Saving still works.\n{}", e.chars().take(300).collect::<String>()), FontId::proportional(15.0), INK);
            }
        }

        // What is on the table.
        let title = if is_photo(&self.rec.material) { "Your picture".into() } else { nice(&self.rec.material.name) };
        // Beside the title is not always room for the tools: then they become smaller and go below it.
        let small = self.page == Page::Blueprint;
        let narrow = all.width() < 680.0;
        let tools = if narrow { all.width() - 40.0 } else { 392.0 };
        let room = if narrow { all.width() - 40.0 } else { all.width() - tools - 70.0 };
        let p = ui.painter();
        let big = p.layout(if small { String::new() } else { title }, head(if narrow { 28.0 } else { 40.0 }), on, room);
        let at = all.min + if narrow { vec2(20.0, 14.0) } else { vec2(28.0, 22.0) };
        let mut top = 20.0;
        if small { top = 12.0 } else if narrow { top = 22.0 + big.size().y } else {
            let mut y = big.size().y + 4.0;
            if let Some(look) = self.rec.material.look_name(self.look) {
                let look = p.layout(look.into(), head(21.0), on, room);
                y += look.size().y + 6.0;
                p.galley(at + vec2(1.0, big.size().y + 2.0), look, on);
            }
            let small = p.layout(self.rec.material.program.about.clone(), FontId::proportional(14.5), on, room.min(300.0));
            p.galley(at + vec2(1.0, y), small, on);
        }
        p.galley(at, big, on);

        let side = Rect::from_min_max(pos2(all.right() - tools - 20.0, all.top() + top), pos2(all.right() - 20.0, all.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(side).layout(Layout::top_down(if narrow { Align::Min } else { Align::Max })), |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let lists = [("Shape", SHAPES.map(String::from).to_vec()), ("Light", LIGHTS.each_ref().map(|l| l.name.to_string()).to_vec()), ("Map", SHOW.map(String::from).to_vec())];
            let was = [self.shot.shape, self.shot.light, self.shot.show];
            let mut now = was;
            if narrow {
                let docked = small && !self.room.loose;
                let each = ((tools - 12.0 - if docked { 38.0 } else { 0.0 }) / 3.0).clamp(60.0, 92.0);
                ui.horizontal(|ui| {
                    for (k, (name, list)) in lists.iter().enumerate() { egui::ComboBox::from_id_salt(name).width(each).show_index(ui, &mut now[k], list.len(), |i| list[i].clone()); }
                    if docked && room::out_button(ui).clicked() { self.room.loose = true }
                });
            } else {
                for (k, (name, list)) in lists.iter().enumerate() { if let Some(x) = strip(ui, name, list, was[k], None) { now[k] = x } }
            }
            // Without a model yet, that choice opens one.
            if now[0] == YOURS && self.model_file.is_none() { now[0] = was[0]; self.work.pick(For::Model) }
            [self.shot.shape, self.shot.light, self.shot.show] = now;
            if now[0] == YOURS && let Some((m, path)) = self.model.clone() {
                Frame::new().fill(PAPER.gamma_multiply(0.92)).corner_radius(5).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 26.0;
                    ui.spacing_mut().button_padding.y = 3.0;
                    let another = |ui: &mut Ui| if ui.button("Another model").on_hover_text(path.to_string_lossy()).clicked() { self.work.pick(For::Model) };
                    let mut wrap = self.wrap || !m.mapped;
                    let sides = |ui: &mut Ui, wrap: &mut bool| ui.add_enabled(m.mapped, egui::Checkbox::new(wrap, "From all sides")).on_hover_text("Lays the texture around the model instead of using its own texture coordinates (UVs)").on_disabled_hover_text("This model has no texture coordinates (UVs) of its own, so the texture is laid around it").changed();
                    let changed = if narrow { another(ui); sides(ui, &mut wrap) } else { let c = sides(ui, &mut wrap); another(ui); c };
                    if changed { self.wrap = wrap; self.work.wrap(m.clone(), path.clone(), wrap) }
                }));
            }
            if now[0] != was[0] && now[0] == FLOOR && self.shot.pitch < 0.35 { self.shot.pitch = 0.55 }
            if !small { Frame::new().fill(PAPER.gamma_multiply(0.92)).corner_radius(5).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 26.0;
                ui.spacing_mut().slider_width = 100.0;
                // At the right edge a row grows from right to left, so its last part comes first.
                for part in if narrow { [0, 1, 2] } else { [2, 1, 0] } {
                    match part {
                        0 => { ui.label("Repeat").on_hover_text("How often the texture repeats on the shape"); }
                        1 => {
                            let x = if self.rec.sticker() { &mut self.stuck } else { &mut self.shot.tiles };
                            let r = ui.add(egui::Slider::new(x, 1.0..=6.0).step_by(0.5).show_value(false).trailing_fill(false));
                            r.widget_info(|| egui::WidgetInfo::slider(true, *x as f64, "Repeat"));
                        }
                        _ => { ui.checkbox(&mut self.spin, "Spin"); }
                    }
                }
            })); }
        });

        // Messages, at the foot of the studio.
        let foot = Rect::from_min_max(pos2(all.left() + 28.0, all.bottom() - 120.0), pos2(all.right() - 28.0, all.bottom() - 20.0));
        ui.scope_builder(UiBuilder::new().max_rect(foot).layout(Layout::bottom_up(Align::Min)), |ui| {
            if self.note.as_ref().is_some_and(|n| n.2.elapsed() > Duration::from_secs(if n.1 { 20 } else { 9 })) { self.note = None }
            if let Some(e) = self.draw_error.clone().filter(|_| self.page != Page::Code).or(self.note.as_ref().filter(|n| n.1).map(|n| n.0.clone())) {
                Frame::new().fill(BAD).corner_radius(4).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| ui.label(RichText::new(e).color(Color32::WHITE)));
            } else if let Some((text, ..)) = &self.note { ui.label(RichText::new(text).color(on)); }
            else if let Some((_, best, number, since)) = &self.sent {
                let left = (self.shown.0, self.shown.1) < (*number, (*best).min(2048));
                if left && since.elapsed() > Duration::from_millis(700) { ui.label(RichText::new(format!("Drawing at {} px", if self.shown.0 < *number { 256 } else { (self.shown.1 * 2).min(2048) })).color(on)); }
                if left { ui.ctx().request_repaint_after(Duration::from_millis(250)) }
            }
            if let Some(r) = self.waiting.clone() {
                Frame::new().fill(PAPER).corner_radius(5).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| ui.horizontal(|ui| {
                    ui.label(format!("Your AI made a preview of {}.", nice(&r.material.name)));
                    if ui.button("Show it").clicked() { self.waiting = None; self.step(r) }
                    if ui.button("Not now").clicked() { self.waiting = None }
                }));
            }
        });
    }

    fn turn(&mut self, a: f32, b: f32) { self.shot.yaw += a; self.shot.pitch = (self.shot.pitch + b).clamp(-0.02, 1.45); self.turned = true }
    fn zoom(&mut self, k: f32) { self.shot.dist = (self.shot.dist * k).clamp(2.1, 9.0) }

    // ---------------------------------------------------------------- the settings

    fn settings(&mut self, ui: &mut Ui) {
        let span = ui.available_width();
        // With the preview elsewhere, there is nothing between the buttons above and those for saving.
        let loose = self.page == Page::Blueprint && self.room.loose;
        if !loose { self.saving_part(ui, span) }
        egui::Panel::top("edit").frame(Frame::new().inner_margin(Margin::symmetric(20, 14))).show(ui, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 12.0) / 3.0;
                if self.page == Page::Blueprint {
                    let w = (ui.available_width() - 6.0) / 2.0;
                    if ui.add_enabled(!self.history.is_empty(), egui::Button::new("Undo").min_size(vec2(w, 32.0))).on_hover_text("Ctrl+Z").clicked() { self.undo() }
                    if ui.add_enabled(!self.future.is_empty(), egui::Button::new("Redo").min_size(vec2(w, 32.0))).on_hover_text("Ctrl+Y").clicked() { self.redo() }
                    return;
                }
                if ui.add_enabled(!self.history.is_empty(), egui::Button::new("Undo").min_size(vec2(w, 32.0))).on_hover_text("Ctrl+Z").clicked() { self.undo() }
                if wide(ui, "Surprise me", w).on_hover_text("Random settings for this material").clicked() { self.surprise() }
                if wide(ui, "Reset", w).on_hover_text("Back to the starting settings").clicked() {
                    let m = self.rec.material.clone();
                    let mut c = self.rec.controls.clone();
                    c.retain(|k, _| m.control(k) == Some(&Control::Picture));
                    if let Ok(controls) = m.resolve(&c) { self.step(Recipe { material: m, controls, seed: 1, relief: 1.0, tiles: self.rec.tiles }) }
                }
            });
            ui.add_space(2.0);
            if let Some(k) = strip(ui, "Page", &["Settings".into(), "Blueprint".into(), "Code".into()], self.page as usize, Some(ui.available_width())) { self.page = [Page::Settings, Page::Blueprint, Page::Code][k] }
        });
        if self.page == Page::Code { return self.code_page(ui) }
        if self.page == Page::Blueprint {
            if !self.in_library() && self.desk.is_some() { egui::Panel::top("own").show_separator_line(false).frame(Frame::new().inner_margin(Margin { left: 20, right: 20, top: 12, bottom: 12 })).show(ui, |ui| self.library_button(ui)); }
            if loose {
                egui::CentralPanel::no_frame().frame(Frame::new().fill(TRAY)).show(ui, |ui| egui::ScrollArea::vertical().id_salt("all of saving").auto_shrink(false).show(ui, |ui| {
                    Frame::new().inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| { ui.set_width(span - 40.0); self.save_tray(ui); self.save_foot(ui) });
                }));
            } else { egui::CentralPanel::no_frame().show(ui, |ui| self.studio(ui)); }
            return;
        }
        egui::ScrollArea::vertical().id_salt(&self.rec.material.name).auto_shrink(false).show(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 20, right: 8, top: 14, bottom: 20 }).show(ui, |ui| { ui.set_width(span - 40.0); self.controls(ui) });
        });
    }

    /// What is saved and how. The part above the button can be pulled lower, for a larger preview.
    fn saving_part(&mut self, ui: &mut Ui, wide: f32) {
        let show_foot = Frame::new().fill(TRAY).inner_margin(Margin { left: 20, right: 20, top: 8, bottom: 16 });
        egui::Panel::bottom("save").show_separator_line(false).frame(show_foot).show(ui, |ui| self.save_foot(ui));
        let edge = ui.available_rect_before_wrap().bottom();
        let most = self.needs.min((ui.available_height() - 280.0).max(80.0));
        let high = self.room.tray.unwrap_or(f32::MAX).min(most).round();
        if high >= 1.0 {
            egui::Panel::bottom("how to save").exact_size(high).resizable(false).show_separator_line(false).frame(Frame::new().fill(TRAY)).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("saving").min_scrolled_height(0.0).auto_shrink(false).show(ui, |ui| {
                    self.needs = Frame::new().inner_margin(Margin { left: 20, right: 20, top: 14, bottom: 0 }).show(ui, |ui| { ui.set_width(wide - 40.0); self.save_tray(ui) }).response.rect.height().ceil();
                });
            });
        }
        match room::strip_panel(egui::Panel::bottom("saving edge")).show(ui, |ui| room::pull(ui, "saving", "the part for saving", false, edge, high)).inner {
            Pulled::To(x) => self.room.tray = if x > self.needs - 3.0 { None } else if x < 36.0 { Some(0.0) } else { Some(x.min(most)) },

            Pulled::Back => self.room.tray = None,
            Pulled::No => {}
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        ui.visuals_mut().selection.bg_fill = self.tint;
        let m = self.rec.material.clone();
        let full = ui.available_width();
        if !self.in_library() && self.draw_error.is_none() {
            Frame::new().fill(FIELD).stroke(Stroke::new(1.0, INK)).corner_radius(4).inner_margin(12).show(ui, |ui| {
                ui.label("This material is new and not in your library yet.");
                self.library_button(ui);
            });
            ui.add_space(8.0);
        }
        let looks = &m.program.looks;
        for row in looks.chunks(2) {
            ui.horizontal(|ui| for (name, ..) in row {
                let set = m.resolve(&m.look(name).unwrap());
                let on = set.as_ref().is_ok_and(|s| *s == self.rec.controls);
                let long = name.chars().count() > 17;
                let text = if long { RichText::new(name).size(12.5) } else { RichText::new(name) };
                let mut hit = ui.add_sized(vec2((full - 6.0) / 2.0, 32.0), egui::Button::new(text).truncate().stroke(Stroke::new(1.0, if on { INK } else { LINE })));
                if long { hit = hit.on_hover_text(name) }
                if on { ui.painter().rect_filled(Rect::from_min_size(hit.rect.min + vec2(1.0, 1.0), vec2(5.0, hit.rect.height() - 2.0)), 2.0, self.tint); }
                if hit.clicked() && let Ok(controls) = set { self.put_aside(); self.step(Recipe { controls, ..self.rec.clone() }) }
            });
        }
        // Settings you made yourself are never lost by looking at something else.
        if !is_photo(&m) && let Some(was) = self.kept.get(&m.name).filter(|k| **k != self.rec.controls && self.exact().is_some()).and_then(|k| m.resolve(k).ok())
            && wide(ui, "Your last settings", full).on_hover_text("What you had set here before").clicked() { self.step(Recipe { controls: was, ..self.rec.clone() }) }
        if let Some(t) = self.matching {
            ui.horizontal(|ui| {
                ui.add(egui::ProgressBar::new(t).desired_width(full - 90.0).desired_height(32.0).corner_radius(4).fill(self.tint).text("Matching the photo"));
                if wide(ui, "Stop", 84.0).clicked() { self.work.match_stop.store(true, Ordering::Relaxed) }
            });
        } else if !is_photo(&m) && wide(ui, "Match a photo", full).on_hover_text("Finds the settings that look most like a photo of a real surface. Takes about 15 seconds.").clicked() { self.work.pick(For::Match) }
        ui.add_space(10.0);

        for (key, control, about, _) in &m.program.controls {
            let name = nice(key);
            let mut new = None;
            match control {
                Control::Dial { .. } => {
                    let mut x = self.rec.controls[key].as_f64().unwrap();
                    if slide(ui, &name, about, &mut x, 0.0..=1.0, 0.01, |x| format!("{}%", (x * 100.0).round())) { new = Some(json!((x * 100.0).round() / 100.0)) }
                }
                Control::Count { lo, hi, step, .. } => {
                    let first = (lo + step - 1).div_euclid(*step) * step;
                    let mut x = self.rec.controls[key].as_f64().unwrap();
                    if slide(ui, &name, about, &mut x, first as f64..=*hi as f64, *step as f64, |x| format!("{x}")) { new = Some(json!(x.round() as i64)) }
                }
                Control::Color { .. } => {
                    ui.label(&name).on_hover_text(about);
                    let now = self.rec.controls[key].as_str().unwrap().to_string();
                    ui.horizontal(|ui| {
                        let mut c: [u8; 3] = std::array::from_fn(|k| u8::from_str_radix(&now[1 + 2 * k..3 + 2 * k], 16).unwrap());
                        if color(ui, &name, &mut c, vec2(full - 98.0, 34.0)) {
                            let h = format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
                            self.hex.remove(key);
                            new = Some(json!(h));
                        }
                        let text = self.hex.entry(key.clone()).or_insert_with(|| now.clone());
                        let good = control.read(key, &json!(text)).ok();
                        let edit = ui.add(egui::TextEdit::singleline(text).desired_width(92.0).char_limit(7).margin(Margin::symmetric(9, 8)).text_color(if good.is_some() { INK } else { BAD }));
                        edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("{name} as hex")));
                        if edit.changed() { new = control.read(key, &json!(text)).ok() }
                        if edit.lost_focus() || !edit.has_focus() && *text != now && new.is_none() { self.hex.remove(key); }
                    });
                }
                Control::Choice { options } => {
                    let now = options.iter().position(|o| *o == self.rec.controls[key].as_str().unwrap()).unwrap_or(0);
                    ui.label(&name).on_hover_text(about);
                    let labels: Vec<String> = options.iter().map(|o| nice(o)).collect();
                    let need: f32 = labels.iter().map(|l| ui.painter().layout_no_wrap(l.clone(), FontId::proportional(14.0), INK).size().x + 14.0).sum();
                    if need < full { if let Some(k) = strip(ui, key, &labels, now, Some(full)) { new = Some(json!(options[k])) } }
                    else {
                        let mut k = now;
                        egui::ComboBox::from_id_salt(key).width(full).show_index(ui, &mut k, options.len(), |i| labels[i].clone());
                        if k != now { new = Some(json!(options[k])) }
                    }
                }
                Control::Picture => if wide(ui, "Choose another picture", full).clicked() { self.work.pick(For::Photo) },
            }
            if let Some(v) = new.and_then(|v| control.read(key, &v).ok()) { self.rec.controls.insert(key.clone(), v); }
            ui.add_space(6.0);
        }
        ui.separator();
        ui.add_space(6.0);
        let mut x = self.rec.relief as f64;
        if slide(ui, "Bump strength", "How deep the bumps are", &mut x, 0.0..=3.0, 0.05, |x| format!("{}%", (x * 100.0).round())) { self.rec.relief = x as f32 }
        if !is_photo(&m) {
            ui.add_space(6.0);
            ui.label("Variation number");
            ui.horizontal(|ui| {
                ui.add_sized([92.0, 32.0], egui::DragValue::new(&mut self.rec.seed).speed(0.2));
                if wide(ui, "New variation", full - 98.0).clicked() {
                    let seed = 1 + (SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos()) / 97) % 99_999;
                    self.step(Recipe { seed, ..self.rec.clone() });
                }
            });
        }
    }

    fn library_button(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let e = ui.add(egui::TextEdit::singleline(&mut self.own_name).desired_width((ui.available_width() - 130.0).max(60.0)).margin(Margin::symmetric(9, 8)));
            e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Name in the library"));
            if e.changed() { self.own_name = simple(&self.own_name) }
            let there = self.list.iter().any(|m| !m.built_in && m.name == self.own_name);
            if ui.add_enabled(!self.own_name.is_empty(), egui::Button::new(if there { "Replace it" } else { "Add to library" }).min_size(vec2(118.0, 32.0))).clicked() {
                match materials::save(&self.own_name.clone(), &self.rec.material.source, there) {
                    Ok(_) => {
                        self.read_folder();
                        if let Some(m) = self.list.iter().find(|m| m.name == self.own_name && m.source == self.rec.material.source).cloned() { self.rec.material = m; self.step_open = true; self.settle() }
                        self.find = true;
                        self.say(format!("{} is in your library now, under Yours.", nice(&self.own_name)), false);
                    }
                    Err(e) => self.say(e, true),
                }
            }
        });
    }

    fn code_page(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("code_foot").frame(Frame::new().inner_margin(Margin::symmetric(20, 10))).show(ui, |ui| {
            let wrong = self.code_error.clone().or(self.draw_error.clone());
            match &wrong {
                Some(e) => { ui.label(RichText::new(e).color(BAD)); }
                None if has_board(&self.rec.material.source) && self.in_library() => { ui.label(RichText::new("The boxes on the Blueprint page wrote this. Once you change it here, it goes on as text.").color(SOFT)); }
                None if self.in_library() => { ui.label(RichText::new("This text is the whole material. Change a number and watch.").color(SOFT)); }
                None => self.library_button(ui),
            }
        });
        let mut changed = false;
        egui::ScrollArea::both().id_salt("code").auto_shrink(false).show(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 20, right: 8, top: 10, bottom: 10 }).show(ui, |ui| {
                let e = ui.add(egui::TextEdit::multiline(&mut self.code).code_editor().desired_width(f32::INFINITY).desired_rows(24).margin(Margin::same(10)));
                e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Code of the material"));
                changed = e.changed();
            });
        });
        if !changed { return }
        let old = self.rec.material.clone();
        // Typing the original back in leads back to the original.
        let source = format!("{}{}", self.code, &old.source[text_of(&old.source).len()..]);
        if let Some(m) = self.list.iter().find(|m| m.source == source).cloned() { (self.rec.material, self.code_error) = (m, None) }
        else {
            match Material::new(&if old.built_in { format!("my_{}", old.name) } else { old.name.clone() }, &source) {
                Err(e) => { self.code_error = Some(e.to_string()); return }
                Ok(m) => { self.own_name = m.name.clone(); (self.rec.material, self.code_error) = (Arc::new(m), None) }
            }
        }
        let m = self.rec.material.clone();
        let mut c = self.rec.controls.clone();
        c.retain(|k, v| m.control(k).is_some_and(|c| c.read(k, v).is_ok()));
        match m.resolve(&c) { Ok(c) => { self.rec.controls = c; self.hex.clear() } Err(e) => { self.rec.material = old; self.code_error = Some(e) } }
    }

    // --------------------------------------------------------------------- saving

    fn save_tray(&mut self, ui: &mut Ui) {
        let full = ui.available_width();
        ui.label("Resolution");
        let at = SIZES.iter().position(|s| *s == self.size).unwrap_or(2);
        if let Some(k) = strip(ui, "Resolution", &SIZES.map(|s| s.to_string()), at, Some(full)) { self.size = SIZES[k] }
        ui.label(RichText::new(SIZE_HINTS[SIZES.iter().position(|s| *s == self.size).unwrap_or(2)]).small().color(SOFT));
        ui.add_space(2.0);
        let sticker = self.rec.sticker();
        ui.label(if sticker { "Different ones" } else { "Tiles that fit together" }).on_hover_text(if sticker { "Saves several, each a little different, so that no two look the same" } else { "A large floor made of one tile repeats visibly. Several tiles with the same edges fit in any order, so it does not" });
        let at = TILES.iter().position(|t| *t >= self.rec.tiles).unwrap_or(0);
        if let Some(k) = strip(ui, "Tiles", &TILES.map(|s| s.to_string()), at, Some(full)) {
            let was = std::mem::replace(&mut self.rec.tiles, TILES[k]);
            // They show best beside each other.
            if was == 1 && k > 0 && self.shot.shape != FLOOR { self.shot.shape = FLOOR; self.shot.show = 0; self.shot.pitch = self.shot.pitch.max(0.55) }
        }
        if self.rec.tiles > 1 {
            let same = self.view.as_ref().is_ok_and(|v| v.lock().unwrap().same);
            ui.label(RichText::new(if same { "This pattern has no chance in it, so all its tiles look the same." } else if sticker { "Pick one at random each time." } else { "Lay them in any order, all edges fit. The Floor shows it." }).small().color(SOFT));
        }
        ui.add_space(2.0);
        ui.columns(2, |c| {
            c[0].label("Made for");
            let w = c[0].available_width();
            egui::ComboBox::from_id_salt("engine").width(w).show_index(&mut c[0], &mut self.engine, ENGINES.len(), |i| nice(ENGINES[i].0)).on_hover_text(ENGINES[self.engine].1);
            c[1].label("Name");
            let mut name = self.names.get(&self.full_name()).cloned().unwrap_or_else(|| self.name());
            let e = c[1].add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).char_limit(64).margin(Margin::symmetric(9, 7)));
            if e.changed() { self.names.insert(self.full_name(), simple(&name)); if !matches!(self.saving, Saving::Busy(_)) { self.saving = Saving::No } }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 20.0;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.link(RichText::new("Change").small().color(INK)).clicked() { self.work.pick(For::Folder) }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(format!("Folder: {}", self.out.display())).small().color(SOFT)).truncate()).on_hover_text(self.out.to_string_lossy()));
            });
        });
    }

    /// The button that saves, and what came of it.
    fn save_foot(&mut self, ui: &mut Ui) {
        let full = ui.available_width();
        // Above the button, so that the button never moves away from under the mouse.
        match &self.saving {
            Saving::Done(folder, name, size) => {
                ui.label(if self.rec.tiles > 1 { format!("Saved {} of {name} at {size} px", self.rec.tiles) } else { format!("Saved {name} at {size} px") });
                if wide(ui, "Open the folder", full).clicked() { explore(&[folder.as_os_str()]); }
            }
            Saving::Failed(e) => { ui.label(RichText::new(e).color(BAD)); }
            Saving::Exists(other) => {
                let other = other.clone();
                ui.label(format!("There is already a texture called {}.", self.name()));
                ui.horizontal(|ui| {
                    let w = (full - 6.0) / 2.0;
                    if wide(ui, "Replace it", w).clicked() { self.save(true) }
                    if wide(ui, "Keep both", w).on_hover_text(format!("Saves this one as {other}")).clicked() { self.names.insert(self.full_name(), other); self.save(false) }
                });
            }
            _ => {}
        }
        let (busy, text) = match &self.saving {
            Saving::Busy(t) => { ui.ctx().request_repaint_after(Duration::from_millis(300)); (true, if t.elapsed().as_secs() > 0 { format!("Saving, {} s", t.elapsed().as_secs()) } else { "Saving".into() }) }
            _ => (false, "Save texture".to_string()),
        };
        let go = ui.scope(|ui| {
            let v = ui.visuals_mut();
            for (w, c) in [(&mut v.widgets.inactive, INK), (&mut v.widgets.hovered, Color32::BLACK), (&mut v.widgets.active, Color32::BLACK)] { (w.weak_bg_fill, w.fg_stroke.color) = (c, Color32::WHITE) }
            ui.add_enabled_ui(!busy, |ui| ui.add_sized([full, 46.0], egui::Button::new(RichText::new(text).font(head(18.0))))).inner
        }).inner;
        if go.clicked() { self.save(false) }
    }

    // ------------------------------------------------------------------- questions

    fn dialogs(&mut self, ctx: &egui::Context) {
        let (hover, files) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if hover {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            let r = ctx.content_rect();
            p.rect_filled(r, 0.0, Color32::from_black_alpha(150));
            p.text(r.center(), Align2::CENTER_CENTER, "Drop a picture, a material or a saved recipe", head(28.0), Color32::WHITE);
        }
        if let Some(path) = files.first().map(|f| f.path().to_path_buf()) {
            // Beside the boxes, a picture becomes one of them.
            let text = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("material"));
            if self.page == Page::Blueprint && !text && self.desk.is_some() {
                match core::reference(&path.to_string_lossy()) { Ok(_) => { if let Some(d) = &mut self.desk { d.add_picture(Some(&path.to_string_lossy())); } self.from_desk() } Err(e) => self.say(e, true) }
            } else { self.take_file(path) }
        }

        if let Some(path) = self.dropped.clone() {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let to = nice(&self.rec.material.name);
            let photo = is_photo(&self.rec.material);
            let r = egui::Modal::new(egui::Id::unique("dropped")).frame(Frame::popup(&ctx.global_style()).inner_margin(22)).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(format!("What should {name} be?")).font(head(22.0)));
                ui.add_space(6.0);
                if wide(ui, "A texture of its own", 380.0).clicked() { self.dropped = None; self.use_photo(&path) }
                if !photo && wide(ui, format!("A photo that {to} should look like"), 380.0).clicked() { self.dropped = None; self.start_match(path.clone()) }
                if wide(ui, "Nothing, leave it", 380.0).clicked() { self.dropped = None }
            });
            if r.should_close() { self.dropped = None }
        }

        if self.help {
            let exe = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("texmaker.exe"))).unwrap_or("texmaker.exe".into());
            let path = exe.to_string_lossy();
            let command = format!("claude mcp add --scope user texture-maker -- \"{path}\" serve");
            let config = serde_json::to_string_pretty(&json!({"mcpServers": {"texture-maker": {"command": path, "args": ["serve"]}}})).unwrap();
            let r = egui::Modal::new(egui::Id::unique("ai")).frame(Frame::popup(&ctx.global_style()).inner_margin(22)).show(ctx, |ui| {
                ui.set_width(560.0);
                ui.label(RichText::new("Let an AI make textures").font(head(24.0)));
                ui.label("Your AI can use everything here: change settings, look at the result, match photos, and write completely new materials. What it previews appears in this window.");
                ui.add_space(8.0);
                for (title, about, text) in [("Claude Code", "Run this once in a terminal, then start a new chat.", &command), ("Claude Desktop and other apps", "Add this to the app's MCP settings, then restart the app. In Claude Desktop: Settings, Developer, Edit config.", &config)] {
                    ui.label(RichText::new(title).font(head(17.0)));
                    ui.label(about);
                    let mut shown = text.as_str();
                    ui.add(egui::TextEdit::multiline(&mut shown).code_editor().desired_rows(1).desired_width(f32::INFINITY).margin(Margin::same(9)));
                    if ui.button("Copy").clicked() { ui.ctx().copy_text(text.clone()); }
                    ui.add_space(8.0);
                }
                ui.label("Then ask for something like: \"Make me a mossy temple wall for Roblox.\"");
                ui.add_space(4.0);
                if wide(ui, "Close", 560.0).clicked() { self.help = false }
            });
            if r.should_close() { self.help = false }
        }
    }

    fn take_file(&mut self, path: PathBuf) {
        let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{} could not be read: {e}", p.display()));
        match kind.as_str() {
            "json" => match read(&path).and_then(|s| serde_json::from_str::<Value>(&s).map_err(|_| String::new())).and_then(|v| Recipe::read(v.as_object().ok_or("")?)) {
                Ok(r) => { let r = Recipe { material: self.list.iter().find(|m| m.name == r.material.name && m.source == r.material.source).cloned().unwrap_or(r.material.clone()), ..r }; self.step(r) }
                Err(e) => self.say(if e.is_empty() { "That file is not a texture recipe.".into() } else { e }, true),
            },
            k if model::KINDS.contains(&k) || k == "blend" => self.work.model(path, self.wrap),
            "material" => {
                let name = simple(&path.file_stem().unwrap_or_default().to_string_lossy());
                match read(&path).and_then(|s| Ok((Material::new(&name, &s).map_err(|e| e.to_string())?, s))) {
                    Ok((m, _)) => match m.resolve(&Map::new()) { Ok(controls) => self.step(Recipe { material: Arc::new(m), controls, seed: 1, relief: 1.0, tiles: self.rec.tiles }), Err(e) => self.say(e, true) },
                    Err(e) => self.say(e, true),
                }
            }
            _ => match core::reference(&path.to_string_lossy()) { Ok(_) => self.dropped = Some(path), Err(e) => self.say(e, true) },
        }
    }
}

/// What a name of a file may contain.
fn simple(s: &str) -> String { s.trim_start().chars().map(|c| if c.is_whitespace() { '_' } else { c }).filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(64).collect() }

fn show_file(p: &Path) { explore(&["/select,".as_ref(), p.as_os_str()]) }

fn explore(args: &[&std::ffi::OsStr]) {
    if cfg!(feature = "drive") { return println!("explorer {args:?}") }
    let _ = std::process::Command::new("explorer").args(args).spawn();
}

/// Turn the hue, keep it as light and as strong as it was.
fn turn_hue(hex: &str, degrees: f64) -> String {
    let c: [f64; 3] = std::array::from_fn(|k| u8::from_str_radix(&hex[1 + 2 * k..3 + 2 * k], 16).unwrap_or(128) as f64);
    let (s, co) = degrees.to_radians().sin_cos();
    let (k, q) = ((1.0 - co) / 3.0, (1.0f64 / 3.0).sqrt() * s);
    let out: [u8; 3] = std::array::from_fn(|i| (c[i] * (co + k) + c[(i + 1) % 3] * (k - q) + c[(i + 2) % 3] * (k + q)).round().clamp(0.0, 255.0) as u8);
    format!("#{:02x}{:02x}{:02x}", out[0], out[1], out[2])
}

impl App {
    /// The library, the middle and the settings, with a strip between them that can be pulled.
    fn divide(&mut self, ui: &mut Ui, boxes: bool) {
        let before = self.room.clone();
        let (page, all) = (self.page as usize, ui.available_width());
        let with = !boxes || self.beside && self.easel.is_none();
        let [shelf, right] = self.room.sides(all, page, with);
        let swap = self.room.swap;
        let side = |name: &'static str, left: bool| if left != swap { egui::Panel::left(name) } else { egui::Panel::right(name) };
        let edge = |r: Rect, left: bool| if left != swap { r.left() } else { r.right() };
        if with {
            let r = side(if boxes { "library beside" } else { "library" }, true).exact_size(shelf).resizable(false).show_separator_line(false).frame(Frame::new().fill(PAPER)).show(ui, |ui| self.library(ui)).response.rect;
            let k = boxes as usize;
            match room::strip_panel(side("library edge", true)).show(ui, |ui| room::pull(ui, "library", "the library", true, edge(r, true), shelf)).inner {
                Pulled::To(x) => { self.room.shelf[k] = x; self.room.shelf[k] = self.room.sides(all, page, with)[0] }
                Pulled::Back => self.room.shelf[k] = Room::default().shelf[k],
                Pulled::No => {}
            }
        }
        let r = side("settings", false).exact_size(right).resizable(false).show_separator_line(false).frame(Frame::new().fill(PAPER)).show(ui, |ui| self.settings(ui)).response.rect;
        match room::strip_panel(side("settings edge", false)).show(ui, |ui| room::pull(ui, "settings", "the settings", true, edge(r, false), right)).inner {
            Pulled::To(x) => { self.room.right[page] = x; self.room.right[page] = self.room.sides(all, page, with)[1] }
            Pulled::Back => self.room.right[page] = Room::default().right[page],
            Pulled::No => {}
        }
        let middle = egui::CentralPanel::no_frame().show(ui, |ui| if boxes { self.blueprint(ui) } else { self.studio(ui) }).response.rect;
        if boxes && self.room.loose { self.loose_preview(ui.ctx(), middle) }
        if self.room != before { self.store_at.get_or_insert_with(|| Instant::now() + Duration::from_secs(3)); }
    }

    /// The preview in a window of its own, over the boxes.
    fn loose_preview(&mut self, ctx: &egui::Context, middle: Rect) {
        let [x, y, w, h] = self.room.at;
        let at = if w > 50.0 { Rect::from_min_size(pos2(x, y), vec2(w, h)) } else { room::first_place(middle) };
        let mut open = true;
        let shown = egui::Window::new("Preview").id(egui::Id::unique("loose preview")).open(&mut open).collapsible(false).resizable(true).default_rect(at).min_size([240.0, 180.0]).constrain_to(middle)
            .frame(Frame::window(&ctx.global_style()).inner_margin(0)).show(ctx, |ui| {
                let r = ui.available_rect_before_wrap();
                ui.allocate_rect(r, Sense::hover());
                ui.scope_builder(UiBuilder::new().max_rect(r), |ui| { ui.set_clip_rect(ui.clip_rect().intersect(r)); self.studio(ui) });
            });
        if let Some(s) = shown { let r = s.response.rect; self.room.at = [r.left(), r.top(), r.width(), r.height()].map(f32::round) }

        if !open { self.room.loose = false }
    }

    /// How large everything is, and where.
    fn layout_menu(&mut self, ui: &mut Ui, small: bool) {
        let text = RichText::new("Layout");
        ui.menu_button(if small { text.small() } else { text }, |ui| {
            const W: f32 = 390.0;
            ui.set_width(W);
            ui.label("Size of everything");
            let is = ui.ctx().zoom_factor();
            let most = Room::most(ui.ctx().content_rect().size() * is);
            let list: Vec<f32> = room::ZOOMS.into_iter().filter(|z| *z <= most + 0.001).collect();
            let labels: Vec<String> = list.iter().map(|z| format!("{}%", (z * 100.0).round())).collect();
            if let Some(k) = strip(ui, "Size of everything", &labels, list.iter().position(|z| (z - is).abs() < 0.01).unwrap_or(usize::MAX), Some(W)) { self.room.zoom = list[k]; ui.close() }
            let more = if list.len() < room::ZOOMS.len() { " A larger window allows more." } else { "" };
            ui.label(RichText::new(format!("Also with Ctrl and + or -.{more}")).small().color(SOFT));
            ui.add_space(6.0);
            if self.page == Page::Blueprint { ui.checkbox(&mut self.room.loose, "Preview in its own window").on_hover_text("Move it by its title, resize it at its edges"); }
            ui.checkbox(&mut self.room.swap, "Library on the right, settings on the left");
            ui.add_space(6.0);
            if ui.add_enabled(self.room.changed(), egui::Button::new("Back to the usual layout")).clicked() { self.room = Room { shelf: [self.room.shelf[0], room::SHELF], ..Room::default() }; ui.close() }
            ui.label(RichText::new("Drag the strips between the parts to make them wider.").small().color(SOFT));
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Larger boxes need another view of them, as soon as the new size holds: one frame later.
        if std::mem::take(&mut self.zoomed) && let Some(d) = &mut self.desk { d.fit = Fit::Open }
        self.zoomed = self.room.zoom(&ctx);

        self.hear(&ctx);
        self.look_around();
        self.fresh.tick();
        let before = self.rec.clone();
        // Words typed into a box are one step too.
        // The last bit of a drag comes with the release, and a wheel runs on for a while.
        self.step_open &= ctx.input(|i| i.pointer.any_down() || i.pointer.any_released() || i.smooth_scroll_delta() != egui::Vec2::ZERO) || self.page == Page::Blueprint && ctx.text_edit_focused();
        let steps = self.history.len();

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) && !ctx.text_edit_focused() { self.undo() }
        let again = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y) || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z));
        if again && !ctx.text_edit_focused() { self.redo() }
        let boxes = self.page == Page::Blueprint;
        self.divide(ui, boxes);
        self.dialogs(&ctx);

        if !same(&before, &self.rec) {
            // A whole drag of a slider is one step back.
            if !self.step_open && self.history.len() == steps { self.remember(before); self.step_open = true }
            self.touched = Some(Instant::now());
            if !matches!(self.saving, Saving::Busy(_)) { self.saving = Saving::No }
        }
        if self.photo.is_none() && is_photo(&self.rec.material) && let Some(img) = self.rec.controls["image"].as_str().and_then(|p| core::reference(p).ok()) {
            let small = image::imageops::thumbnail(&img, 128, 128);
            self.photo = Some(ctx.load_texture("photo", egui::ColorImage::from_rgb([128, 128], small.as_raw()), egui::TextureOptions::LINEAR));
        }
        let best = self.size.clamp(256, 2048);
        // Fitting tiles are for floors; a sticker is shown on something, but its maps are bare.
        let way = Way { tiles: if self.shot.shape == FLOOR || self.shot.show > 0 { self.rec.tiles } else { 1 }, bare: self.shot.show > 0 && self.rec.sticker() };
        if self.sent.as_ref().is_none_or(|s| !alike(&s.0, &self.rec) || s.1 != best) || self.way != way {
            let number = self.work.draw(self.rec.clone(), best, way);
            self.way = way;
            self.sent = Some((self.rec.clone(), best, number, Instant::now()));
            self.store_at.get_or_insert_with(|| Instant::now() + Duration::from_secs(3));
        }
        if let Some((size, max)) = ctx.input(|i| Some((i.viewport().inner_rect?.size(), i.viewport().maximized.unwrap_or(false)))) { let z = ctx.zoom_factor(); if !max && size.x > 100.0 { self.window.0 = [size.x * z, size.y * z] } self.window.1 = max }
        if self.store_at.is_some_and(|t| Instant::now() > t) { self.store_at = None; store::save(self.keep()) }
        ctx.request_repaint_after(Duration::from_millis(700)); // look around for news from an AI
    }

    fn on_exit(&mut self, _: Option<&glow::Context>) { store::save(self.keep()) }

    #[cfg(feature = "drive")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) { if let Some(d) = &mut self.drive { d.play(ctx, input) } }
}
