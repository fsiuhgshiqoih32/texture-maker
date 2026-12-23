//! What the window remembers until next time.

use serde_json::{Map, Value};
use std::path::PathBuf;

fn file() -> PathBuf {
    let folder = if std::env::var_os("TEXMAKER_HOME").is_some() { texmaker::materials::home() } else { dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("Texture Maker") };
    folder.join("window.json")
}

pub fn load() -> Map<String, Value> {
    std::fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(m: Map<String, Value>) {
    let f = file();
    if let Some(p) = f.parent() { let _ = std::fs::create_dir_all(p); }
    let part = f.with_extension("part");
    if std::fs::write(&part, Value::Object(m).to_string()).is_ok() { let _ = std::fs::rename(&part, f); }
}
