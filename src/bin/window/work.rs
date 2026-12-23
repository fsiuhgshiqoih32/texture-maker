//! Everything slow happens here, away from the window: drawing, the small pictures, matching,
//! saving. Results come back as messages.

use crate::view::{Body, Pack};
use eframe::egui;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use texmaker::blueprint::{self, Picture, Show};
use texmaker::core::{self, Recipe, Surface};
use texmaker::graph::{Live, Memory};
use texmaker::materials::{self, Material, home};
use texmaker::run::Oops;
use texmaker::model::{self, Model};
use texmaker::{fit, tiles};

pub enum News {
    /// A drawing, and the number of the wish it answers.
    Drawn(u64, Result<Pack, String>),
    /// One page of the ready-made pictures, 100 to a page.
    Page(usize, egui::ColorImage),
    /// The picture of an entry from your own folder.
    Thumb(String, usize, egui::ColorImage),
    Matching(f32),
    Matched(Result<(Recipe, f64), String>),
    Saved(Result<PathBuf, String>, String, usize),
    /// So many of many textures are written, and the ones that failed.
    Batch(usize, Vec<String>),
    Picked(For, PathBuf),
    /// A 3D model to see the texture on, and where it came from.
    Model(Result<(Arc<Model>, Body, PathBuf), String>),
    /// Small pictures of what each box of a blueprint gives.
    Boxes(Vec<Picture>),
}

/// What a chosen file is meant for.
#[derive(Clone, Copy, PartialEq)]
pub enum For {
    Photo, Match, Folder, Model,
    /// A box of a blueprint.
    Box(u32),
}

/// A blueprint whose boxes want pictures.
type Boxes = (Recipe, Vec<(u32, Show)>, usize);

/// How the texture is to be shown.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Way {
    /// More than one: tiles that fit together, side by side.
    pub tiles: usize,
    /// A sticker without what it is stuck on.
    pub bare: bool,
}

struct Wish { number: u64, recipe: Recipe, size: usize, way: Way }

#[derive(Default)]
struct Desk { wish: Option<Wish>, rough: bool, closed: bool }

pub struct Work {
    desk: Arc<(Mutex<Desk>, Condvar)>,
    stop: Arc<AtomicBool>,
    number: u64,
    say: Sender<News>,
    pub news: Receiver<News>,
    ctx: egui::Context,
    pub match_stop: Arc<AtomicBool>,
    thumbs: Sender<Arc<Material>>,
    boxes: Sender<Boxes>,
}

impl Work {
    pub fn new(ctx: &egui::Context) -> Work {
        let (say, news) = channel();
        let desk: Arc<(Mutex<Desk>, Condvar)> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let tell = { let (say, ctx) = (say.clone(), ctx.clone()); move |n: News| { let _ = say.send(n); ctx.request_repaint(); } };
        {
            let (desk, stop, tell) = (desk.clone(), stop.clone(), tell.clone());
            std::thread::spawn(move || draw_all(&desk, &stop, &tell));
        }
        let (thumbs, wanted) = channel::<Arc<Material>>();
        std::thread::spawn(move || {
            let sheet = image::load_from_memory(materials::SHEET).unwrap().into_rgb8();
            let (w, n) = (sheet.width() as usize, PAGE * materials::SHEET_SIDE as usize);
            for (i, rows) in sheet.as_raw().chunks(w * n * 3).enumerate() { tell(News::Page(i, egui::ColorImage::from_rgb([w, rows.len() / 3 / w], rows))) }
            drop(sheet);
            while let Ok(m) = wanted.recv() {
            for k in 0..=m.program.looks.len() { if let Some(img) = thumb(&m, k) { tell(News::Thumb(m.name.clone(), k, img)) } }
            }
        });
        let (boxes, wanted) = channel::<Boxes>();
        {
            let tell = { let (say, ctx) = (say.clone(), ctx.clone()); move |n: News| { let _ = say.send(n); ctx.request_repaint(); } };
            std::thread::spawn(move || {
                let memory = Memory::new(160 << 20);
                while let Ok(mut b) = wanted.recv() {
                    while let Ok(newer) = wanted.try_recv() { b = newer }
                    let (r, shows, side) = b;
                    let live = Live { memory: Some(&memory), stop: None };
                    if let Ok(list) = safely(|| blueprint::pictures(&r.material, &r.controls, r.seed, &shows, side, live).map_err(|_| String::new())) { tell(News::Boxes(list)) }
                }
            });
        }
        Work { desk, stop, number: 0, say, news, ctx: ctx.clone(), match_stop: Arc::default(), thumbs, boxes }
    }

    fn tell(&self) -> impl Fn(News) + Send + Sync + Clone + 'static {
        let (say, ctx) = (self.say.clone(), self.ctx.clone());
        move |n| { let _ = say.send(n); ctx.request_repaint(); }
    }

    /// Show this recipe as soon as possible: rough at once, then sharper up to `size`.
    pub fn draw(&mut self, recipe: Recipe, size: usize, way: Way) -> u64 {
        self.number += 1;
        let mut d = self.desk.0.lock().unwrap();
        d.wish = Some(Wish { number: self.number, recipe, size, way });
        // Rough drawings are quick, so let them finish: that is what moves while you drag.
        if !d.rough { self.stop.store(true, Ordering::Relaxed) }
        self.desk.1.notify_all();
        self.number
    }

    pub fn boxes(&self, recipe: Recipe, shows: Vec<(u32, Show)>, side: usize) { let _ = self.boxes.send((recipe, shows, side)); }


    pub fn thumb(&self, m: &Arc<Material>) { let _ = self.thumbs.send(m.clone()); }

    pub fn save(&self, recipe: Recipe, size: usize, engine: &str, name: &str, folder: PathBuf) {
        let (tell, engine, name) = (self.tell(), engine.to_string(), name.to_string());
        std::thread::spawn(move || {
            let r = safely(|| core::export(&recipe, size, &engine, Some(&name), &folder));
            tell(News::Saved(r.map(|_| folder.join(&name)), name, size));
        });
    }

    /// Write many textures, one after another, until `stop` is set.
    pub fn save_all(&self, list: Vec<(Recipe, String)>, size: usize, engine: &str, folder: PathBuf, stop: Arc<AtomicBool>) {
        let (tell, engine) = (self.tell(), engine.to_string());
        std::thread::spawn(move || {
            let mut failed = vec![];
            for (k, (recipe, name)) in list.iter().enumerate() {
                if stop.load(Ordering::Relaxed) { return }
                if let Err(e) = safely(|| core::export(recipe, size, &engine, Some(name), &folder)) { failed.push(format!("{name}: {e}")) }
                if !stop.load(Ordering::Relaxed) { tell(News::Batch(k + 1, failed.clone())) }
            }
        });
    }

    /// Read a 3D model. `wrap` lays the texture around it from all sides.
    pub fn model(&self, path: PathBuf, wrap: bool) {
        let tell = self.tell();
        std::thread::spawn(move || tell(News::Model(safely(|| { let m = model::read(&path)?; let b = Body::new(&m, wrap); Ok((Arc::new(m), b, path.clone())) }))));
    }

    pub fn wrap(&self, m: Arc<Model>, path: PathBuf, wrap: bool) {
        let tell = self.tell();
        std::thread::spawn(move || { let b = Body::new(&m, wrap); tell(News::Model(Ok((m, b, path)))) });
    }

    pub fn find_match(&mut self, start: Recipe, photo: PathBuf) {
        let tell = self.tell();
        self.match_stop = Arc::default();
        let stop = self.match_stop.clone();
        std::thread::spawn(move || {
            let r = safely(|| {
                let photo = core::reference(&photo.to_string_lossy())?;
                fit::fit(&start, &photo, 15.0, &[], |t| { tell(News::Matching(t)); !stop.load(Ordering::Relaxed) })
            });
            tell(News::Matched(r.map(|(r, _, after, _)| (r, fit::percent(after)))));
        });
    }

    /// Ask for a file or folder in the usual Windows dialog.
    pub fn pick(&self, what: For) {
        if cfg!(feature = "drive") { return }
        let tell = self.tell();
        std::thread::spawn(move || {
            let d = rfd::FileDialog::new();
            let got = match what {
                For::Folder => d.set_title("Where should textures be saved?").pick_folder(),
                For::Model => d.add_filter("3D models", &model::KINDS).pick_file(),
                _ => d.add_filter("Pictures", &["jpg", "jpeg", "png", "webp", "bmp", "gif", "tif", "tiff"]).pick_file(),
            };
            if let Some(p) = got { tell(News::Picked(what, p)) }
        });
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        self.desk.0.lock().unwrap().closed = true;
        self.stop.store(true, Ordering::Relaxed);
        self.match_stop.store(true, Ordering::Relaxed);
        self.desk.1.notify_all();
    }
}

fn safely<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("Texture Maker ran into an error of its own. Try simpler settings.".into()))
}

fn draw_all(desk: &(Mutex<Desk>, Condvar), stop: &AtomicBool, tell: &impl Fn(News)) {
    let memory = Memory::new(700 << 20);
    // What the last sticker was shown on.
    let mut ground: Option<(String, Surface)> = None;
    loop {
        let wish = {
            let mut d = desk.0.lock().unwrap();
            loop {
                if d.closed { return }
                if let Some(w) = d.wish.take() { break w }
                d = desk.1.wait(d).unwrap();
            }
        };
        let many = wish.way.tiles > 1;
        for size in [256, 512, 1024, 2048].into_iter().filter(|s| *s <= if many { 512 } else { wish.size.max(256) }) {
            {
                let mut d = desk.0.lock().unwrap();
                // Wait a moment before the slower drawings, in case the slider is still moving.
                if size > 256 && d.wish.is_none() { d = desk.1.wait_timeout_while(d, Duration::from_millis(110), |d| d.wish.is_none() && !d.closed).unwrap().0 }
                if d.closed || d.wish.is_some() { break }
                d.rough = size == 256;
                stop.store(false, Ordering::Relaxed);
            }
            let live = Live { memory: Some(&memory), stop: Some(stop) };
            let r = &wish.recipe;
            let under = r.ground().filter(|_| !wish.way.bare);
            let done = safely(|| {
                let mut show = |s: &Surface| -> Result<Option<Surface>, Oops> {
                    let Some(g) = &under else { return Ok(None) };
                    if ground.as_ref().is_none_or(|x| x.0 != g.material.name || x.1.n != s.n) { ground = Some((g.material.name.clone(), g.draw(s.n, live)?)) }
                    Ok(ground.as_ref().map(|x| s.on(&x.1)))
                };
                let mut one = || -> Result<Pack, Oops> {
                    if many && size > 256 {
                        let mut list = vec![];
                        tiles::draw(r, size, live, |_, s, _| { list.push(match show(s)? { Some(x) => x, None => s.small(size) }); Ok(()) })?;
                        let mut p = Pack::laid(&tiles::floor(&list, 4), 4);
                        (p.sticker, p.same) = (under.is_some(), !tiles::varies(r));
                        return Ok(p);
                    }
                    let s = r.draw(size, live)?;
                    let Some(shown) = show(&s)? else { return Ok(Pack::new(&s)) };
                    let mut p = Pack::new(&shown);
                    (p.sticker, p.average) = (true, core::average_color(&s));
                    Ok(p)
                };
                match one() {
                    Ok(p) => Ok(Some(p)),
                    Err(Oops::Stopped) => Ok(None),
                    Err(Oops::Fault(f)) => Err(f.to_string()),
                }
            });
            match done {
                Ok(Some(p)) => tell(News::Drawn(wish.number, Ok(p))),
                Ok(None) => break,
                Err(e) => { tell(News::Drawn(wish.number, Err(e))); break }
            }
        }
    }
}

fn cache() -> PathBuf {
    if std::env::var_os("TEXMAKER_HOME").is_some() { home().join("cache") } else { dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("Texture Maker").join("thumbs") }
}

/// Rows of ready-made pictures on one page.
pub const PAGE: usize = 10;

/// A small ball for an entry from your own folder. It is kept on disk.
fn thumb(m: &Arc<Material>, k: usize) -> Option<egui::ColorImage> {
    let mut h = DefaultHasher::new();
    (&m.source, texmaker::VERSION, k).hash(&mut h);
    let file = cache().join(format!("{}-{:016x}.png", m.name, h.finish()));
    let show = |img: image::RgbImage| egui::ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw());
    if let Some(img) = image::open(&file).ok() { return Some(show(img.into_rgb8())) }
    let r = Recipe { controls: m.entry(k).ok()?, material: m.clone(), seed: 1, relief: 1.0, tiles: 1 };
    let img = safely(|| r.thumb(materials::SHEET_SIDE as usize)).ok()?;
    if std::fs::create_dir_all(cache()).is_ok() { let _ = img.save(&file); }
    Some(show(img))
}

/// Materials in your folder with the time each file last changed, to notice edits.
pub fn folder_state() -> HashMap<PathBuf, std::time::SystemTime> {
    std::fs::read_dir(texmaker::materials::folder()).into_iter().flatten().flatten()
        .filter_map(|f| Some((f.path(), f.metadata().ok()?.modified().ok()?))).collect()
}
