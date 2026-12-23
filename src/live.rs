//! Lets the window show what an AI is working on: the connector leaves its latest recipe in a
//! small file in your Texture Maker folder, and the window watches that file.

use crate::core::Recipe;
use crate::materials::home;
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::time::SystemTime;

fn file() -> PathBuf {
    home().join("live.json")
}

/// Leave a recipe for the window. Without the folder there is no window that could look.
pub fn tell(r: &Recipe) {
    if !home().is_dir() { return }
    let mut m = r.json();
    m.insert("code".into(), json!(r.material.source));
    let part = home().join("live.part");
    if std::fs::write(&part, Value::Object(m).to_string()).is_ok() { let _ = std::fs::rename(&part, file()); }
}

/// When the file last changed.
pub fn stamp() -> Option<SystemTime> {
    std::fs::metadata(file()).ok()?.modified().ok()
}

pub fn read() -> Option<Map<String, Value>> {
    serde_json::from_str(&std::fs::read_to_string(file()).ok()?).ok()
}
