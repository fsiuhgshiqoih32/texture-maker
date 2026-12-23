//! Texture Maker's window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod boxes;
#[cfg(feature = "drive")]
mod drive;
mod fresh;
mod paint;
mod parts;
mod room;

mod shaders;
mod stick;
mod store;
mod view;
mod work;

use eframe::egui;

fn main() -> eframe::Result {
    texmaker::polite_threads();
    let kept = store::load();
    let size = kept.get("window").and_then(|w| Some([w[0].as_f64()? as f32, w[1].as_f64()? as f32])).unwrap_or([1420.0, 880.0]);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png")).unwrap_or_default();
    #[allow(unused_mut)]
    let mut viewport = egui::ViewportBuilder::default().with_title("Texture Maker").with_inner_size(size).with_min_inner_size([1040.0, 640.0]).with_icon(icon).with_drag_and_drop(true)
        .with_maximized(kept.get("maximized").and_then(|m| m.as_bool()).unwrap_or(false));
    #[cfg(feature = "drive")]
    { viewport = drive::place(viewport) }
    let options = eframe::NativeOptions { viewport, multisampling: 4, depth_buffer: 24, centered: cfg!(not(feature = "drive")), ..Default::default() };
    let done = eframe::run_native("Texture Maker", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, kept)?))));
    if let Err(e) = &done {
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Texture Maker could not open its window")
            .set_description(format!("{e}\n\nIt needs a graphics driver with OpenGL 3.3 or newer. Updating the graphics driver usually helps. The command line version, texmaker.exe, works without it.")).show();
    }
    done
}
