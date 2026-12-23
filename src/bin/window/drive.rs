//! Only for testing (feature "drive"): plays a list of clicks and keys from a file and takes
//! pictures of the window, without touching the mouse of whoever is using the computer.

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

pub struct Drive { steps: VecDeque<String>, next: Instant, queue: VecDeque<Event>, busy: Arc<AtomicBool>, files: Vec<egui::DroppedFileHandle>,
    /// Since when nothing asks for another picture from here, and how many there were by then.
    idle: Option<(Instant, u64)>,
    /// Another window is in front.
    blur: bool }


#[derive(Debug)]
struct Dropped(PathBuf);
impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path { &self.0 }
    fn bytes(&self) -> Result<Vec<u8>, String> { std::fs::read(&self.0).map_err(|e| e.to_string()) }
}

pub fn place(v: egui::ViewportBuilder) -> egui::ViewportBuilder {
    if std::env::var_os("TEXMAKER_DRIVE").is_none() { return v }
    v.with_position([-6000.0, 100.0]).with_active(false).with_taskbar(false)
}

impl Drive {
    pub fn new() -> Option<Drive> {
        let text = std::fs::read_to_string(std::env::var_os("TEXMAKER_DRIVE")?).unwrap();
        Some(Drive { steps: text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string).collect(), next: Instant::now(), queue: VecDeque::new(), busy: Arc::default(), files: vec![], idle: None, blur: false })
    }

    pub fn play(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        input.focused = !self.blur;
        if let Some((since, frames)) = self.idle {
            if Instant::now() < self.next { ctx.request_repaint_after(self.next - Instant::now()); return }
            println!("{} pictures in {:.1} s without anybody doing anything", ctx.cumulative_frame_nr() - frames, since.elapsed().as_secs_f32());
            self.idle = None;
        }
        ctx.request_repaint_after(Duration::from_millis(10));
        input.events.retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerGone | Event::WindowFocused(_)));
        if !self.files.is_empty() { input.dropped_files = std::mem::take(&mut self.files) }
        // One event a frame, so that every step is seen on its own.
        if let Some(e) = self.queue.pop_front() { input.events.push(e); return }
        if self.busy.load(SeqCst) || Instant::now() < self.next { return }
        let Some(step) = self.steps.pop_front() else { return };
        let (what, rest) = step.split_once(' ').unwrap_or((&step, ""));
        let n: Vec<f32> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let button = |at: Pos2, down: bool| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE };
        match what {
            "idle" => { self.next = Instant::now() + Duration::from_secs_f32(n[0]); self.idle = Some((Instant::now(), ctx.cumulative_frame_nr())) }
            "blur" => self.blur = true,
            "wait" => self.next = Instant::now() + Duration::from_secs_f32(n[0]),
            "move" => self.queue.push_back(Event::PointerMoved(pos2(n[0], n[1]))),
            "click" => { let p = pos2(n[0], n[1]); self.queue.extend([Event::PointerMoved(p), Event::PointerMoved(p + vec2(0.1, 0.0)), button(p, true), button(p, false)]) }
            "menu" => { let p = pos2(n[0], n[1]); self.queue.extend([Event::PointerMoved(p), Event::PointerMoved(p + vec2(0.1, 0.0))]); self.queue.extend([true, false].map(|down| Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed: down, modifiers: Modifiers::NONE })) }
            "drag" => {
                let way: Vec<Pos2> = n.chunks_exact(2).map(|p| pos2(p[0], p[1])).collect();
                self.queue.extend([Event::PointerMoved(way[0]), Event::PointerMoved(way[0]), button(way[0], true)]);
                for w in way.windows(2) { self.queue.extend((1..=12).map(|k| Event::PointerMoved(w[0] + (w[1] - w[0]) * k as f32 / 12.0))) }
                self.queue.push_back(button(way[way.len() - 1], false));
            }
            "scroll" => self.queue.push_back(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, source: egui::MouseWheelSource::Wheel, delta: vec2(0.0, n[0]), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }),
            "type" => self.queue.push_back(Event::Text(rest.replace("\\n", "\n"))),
            "key" => {
                let (ctrl, name) = rest.strip_prefix("ctrl+").map_or((false, rest), |r| (true, r));
                let modifiers = if ctrl { Modifiers::CTRL | Modifiers::COMMAND } else { Modifiers::NONE };
                self.queue.push_back(Event::ModifiersChanged(modifiers));
                let key = Key::from_name(name).unwrap();
                self.queue.extend([true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }));
                self.queue.push_back(Event::ModifiersChanged(Modifiers::NONE));
            }
            "drop" => self.files = vec![Arc::new(Dropped(rest.into()))],
            "shot" => {
                self.busy.store(true, SeqCst);
                let (busy, file) = (self.busy.clone(), rest.to_string());
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    let data: Vec<u8> = img.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
                    image::RgbImage::from_raw(img.resolution()[0] as u32, img.resolution()[1] as u32, data).unwrap().save(file).unwrap();
                    busy.store(false, SeqCst);
                })))
            }
            "size" => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(n[0], n[1]))),
            "quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => panic!("{step}"),
        }
    }
}
