//! Looks for a new version while the window is open, and gets it when asked to.

use eframe::egui;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use texmaker::update::{self, New};

#[derive(Clone)]
pub enum Now { /// Nothing is known yet, or nothing could be asked.
    Quiet, Looking, Newest, Out(New), Getting(f32), Ready(String), Failed(String) }

pub struct Fresh {
    now: Arc<Mutex<Now>>,
    ctx: egui::Context,
    /// The folder of the release this program came in, if it did.
    pub home: Option<PathBuf>,
    /// Look without being asked?
    pub alone: bool,
    looked: Option<Instant>,
}

impl Fresh {
    pub fn new(ctx: &egui::Context, alone: bool) -> Fresh {
        let home = update::home();
        if let Some(h) = &home { update::tidy(h) }
        Fresh { now: Arc::new(Mutex::new(Now::Quiet)), ctx: ctx.clone(), home, alone, looked: None }
    }

    pub fn now(&self) -> Now { self.now.lock().unwrap().clone() }

    /// Once when the window opens, and once a day while it stays open.
    pub fn tick(&mut self) {
        if cfg!(feature = "drive") && std::env::var_os("TEXMAKER_UPDATES").is_none() { return }
        if self.alone && self.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(24 * 3600)) { self.look(false) }
    }

    /// `asked` is false when nobody clicked: then being offline is nothing to talk about.
    pub fn look(&mut self, asked: bool) {
        if matches!(self.now(), Now::Looking | Now::Getting(_) | Now::Ready(_)) { return }
        self.looked = Some(Instant::now());
        *self.now.lock().unwrap() = Now::Looking;
        self.run(move |_| match update::look() {
            Ok(Some(new)) => Now::Out(new),
            Ok(None) => Now::Newest,
            Err(e) => if asked { Now::Failed(e) } else { Now::Quiet },
        });
    }

    pub fn get(&mut self, new: New) {
        let Some(home) = self.home.clone() else { return };
        *self.now.lock().unwrap() = Now::Getting(0.0);
        self.run(move |tell| match update::fetch(&new, |x| { tell(Now::Getting(x)); true }).and_then(|zip| update::put(&zip, &home)) {
            Ok(()) => Now::Ready(new.version),
            Err(e) => Now::Failed(e),
        });
    }

    fn run(&self, work: impl FnOnce(&dyn Fn(Now)) -> Now + Send + 'static) {
        let (now, ctx) = (self.now.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let tell = |n: Now| { *now.lock().unwrap() = n; ctx.request_repaint(); };
            let last = work(&tell);
            tell(last);
        });
    }
}
