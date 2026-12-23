//! Whole surfaces in the language: a material inside another, laid over each other, moved and repeated.

use serde_json::Map;
use std::sync::Arc;
use texmaker::core::{Recipe, Surface};
use texmaker::materials::Material;

fn draw(code: &str) -> Result<Surface, String> { with(code, 1) }

fn with(code: &str, seed: u32) -> Result<Surface, String> {
    let m = Material::new("test", code).map_err(|e| e.to_string())?;
    Recipe { controls: m.resolve(&Map::new())?, material: Arc::new(m), seed, relief: 1.0, tiles: 1 }.make(128).map_err(|e| e.to_string())
}

fn far(a: &[f32], b: &[f32]) -> f32 { a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max) }

#[test]
fn a_material_inside_is_the_material_itself() {
    let inside = draw("out surface = material(\"brick\")").unwrap();
    let m = texmaker::materials::find("brick").unwrap();
    let itself = Recipe { controls: m.resolve(&Map::new()).unwrap(), material: m, seed: 1, relief: 1.0, tiles: 1 }.make(128).unwrap();
    assert!(far(&inside.color[0], &itself.color[0]) < 1e-3 && far(&inside.height, &itself.height) < 1e-5);
}

#[test]
fn seeds_and_controls_reach_the_inside() {
    let base = draw("out surface = material(\"cobblestone\")").unwrap();
    for other in ["material(\"cobblestone\", seed = 2)", "material(\"cobblestone\", stones = 4)", "material(\"cobblestone\", color = #a04030)", "material(\"cobblestone\", layout = \"rows\")"] {
        let s = draw(&format!("out surface = {other}")).unwrap_or_else(|e| panic!("{other}: {e}"));
        assert!(far(&base.color[0], &s.color[0]) > 0.02, "{other} changes nothing");
    }
    let (a, b) = (with("out surface = material(\"cobblestone\")", 1).unwrap(), with("out surface = material(\"cobblestone\")", 2).unwrap());
    assert!(far(&a.height, &b.height) > 1e-4, "the seed of the whole changes the inside too");
}

#[test]
fn blending_goes_from_one_to_the_other() {
    let two = "a = surface(#ffffff, rough = 0.2, height = 0.01)\nb = surface(#000000, rough = 0.8, metal = 1, height = 0.004)\n";
    for (mask, white, rough, metal) in [("0", 1.0, 0.2, 0.0), ("1", 0.0, 0.8, 1.0)] {
        let s = draw(&format!("{two}out surface = blend(a, b, {mask})")).unwrap();
        assert!((s.color[0][5] - white).abs() < 0.03 && (s.rough[5] - rough).abs() < 1e-2 && (s.metal[5] - metal).abs() < 1e-3, "{mask}: {} {} {}", s.color[0][5], s.rough[5], s.metal[5]);
    }
    let height = |follow: &str| draw(&format!("{two}h = 0.01 * u\nlow = change(a, height = 0.01 * noise(\"n\", 4))\nout surface = blend(low, b, 1, follow = {follow})")).unwrap().height;
    let spread = |h: &[f32]| h.iter().cloned().fold(f32::MIN, f32::max) - h.iter().cloned().fold(f32::MAX, f32::min);
    assert!(spread(&height("0")) < 1e-5 && spread(&height("1")) > 5e-3, "follow keeps the shape below");
}

#[test]
fn parts_can_be_replaced_moved_and_repeated() {
    let s = draw("a = material(\"cobblestone\")\nout surface = change(a, color = #ff0000, metal = 1)").unwrap();
    assert!(s.color[0][9] > 0.9 && s.color[1][9] < 0.05 && s.metal[9] > 0.99);
    let s = draw("out surface = material(\"cobblestone\")\nout rough = 0.25").unwrap();
    assert!(s.rough.iter().all(|r| (r - 0.25).abs() < 1e-3), "a later out wins");
    let small = draw("out surface = repeat(material(\"cobblestone\"), 2)").unwrap();
    for (i, h) in small.height.iter().enumerate() { let (x, y) = (i % 128, i / 128); assert!((h - small.height[(y * 128 + (x + 64) % 128) as usize]).abs() < 1e-4) }
    let (still, moved) = (draw("out surface = material(\"cobblestone\")").unwrap(), draw("out surface = at(material(\"cobblestone\"), u + 0.5, v)").unwrap());
    assert!((0..128 * 128).all(|i| (moved.height[i] - still.height[i / 128 * 128 + (i + 64) % 128]).abs() < 2e-4));
}

#[test]
fn mistakes_are_explained() {
    for (code, word) in [
        ("out surface = material(\"cobblestones\")", "cobblestone"), ("out surface = material(\"cobblestone\", mos = 1)", "moss"), ("out surface = 1", "surface"),
        ("out color = material(\"cobblestone\")", "color"), ("out surface = blend(#ffffff, material(\"brick\"), 1)", "surface"),
    ] {
        let e = draw(code).err().unwrap_or_else(|| panic!("{code} should not work"));
        assert!(e.to_lowercase().contains(word) && e.contains("line 1"), "{code}: {e}");
    }
}

#[test]
fn a_material_cannot_contain_itself() {
    let home = std::env::temp_dir().join(format!("texmaker_self_{}", std::process::id()));
    let dir = home.join("materials");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("snake.material"), "out surface = material(\"tail\")").unwrap();
    std::fs::write(dir.join("tail.material"), "out surface = material(\"snake\")").unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_texmaker")).args(["preview", "snake", "--out"]).arg(home.join("snake.jpg")).env("TEXMAKER_HOME", &home).output().unwrap();
    let said = String::from_utf8_lossy(&run.stderr).to_string();
    let _ = std::fs::remove_dir_all(&home);
    assert!(!run.status.success() && said.contains("itself"), "{said}");
}
