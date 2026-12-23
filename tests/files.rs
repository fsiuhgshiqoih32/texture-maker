//! What is written to disk.

use image::GenericImageView;
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use texmaker::core::{self, Recipe};

fn folder(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("texmaker_test_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn job(v: Value) -> Map<String, Value> { v.as_object().unwrap().clone() }

#[test]
fn engines_get_their_maps() {
    let out = folder("engines");
    for (engine, extra) in [("blender", None), ("roblox", None), ("unity", Some("mask")), ("unreal", Some("orm")), ("godot", Some("orm"))] {
        let r = Recipe::read(&job(json!({"material": "brick", "seed": 3}))).unwrap();
        let (_, report) = core::export(&r, 256, engine, Some("wall"), &out).unwrap();
        let files = report["files"].as_object().unwrap();
        for f in files.values() { assert!(out.join("wall").join(f.as_str().unwrap()).is_file(), "{engine} {f}") }
        for kind in ["orm", "mask"] { assert_eq!(out.join(format!("wall/wall_{kind}.png")).exists(), extra == Some(kind), "{engine} {kind}") }
        for kind in ["color", "normal", "roughness", "metallic", "ao", "height"] {
            let img = image::open(out.join(format!("wall/wall_{kind}.png"))).unwrap();
            assert_eq!(img.dimensions(), (256, 256));
            assert_eq!(img.color().bytes_per_pixel(), if ["color", "normal"].contains(&kind) { 3 } else if kind == "height" { 2 } else { 1 }, "{kind}");
        }
    }
    // Only Unreal wants the green of the normal map upside down.
    let green = |e: &str| { let r = Recipe::read(&job(json!({"material": "brick"}))).unwrap(); core::export(&r, 256, e, Some(e), &out).unwrap(); image::open(out.join(format!("{e}/{e}_normal.png"))).unwrap().to_rgb8() };
    let (a, b) = (green("blender"), green("unreal"));
    assert!(a.pixels().zip(b.pixels()).all(|(a, b)| a.0[0] == b.0[0] && (a.0[1] as i32 + b.0[1] as i32 - 255).abs() <= 1));
    assert!(core::export(&Recipe::read(&job(json!({"material": "brick"}))).unwrap(), 256, "quake", None, &out).is_err());
    std::fs::remove_dir_all(out).unwrap();
}

#[test]
fn glb_is_complete() {
    let out = folder("glb");
    for (material, look, mode, glow) in [("brick", "", None, false), ("lava", "", None, true), ("metal_grate", "Walkway", Some("MASK"), false)] {
        let r = Recipe::read(&job(json!({"material": material, "look": look}))).unwrap();
        core::export(&r, 256, "blender", None, &out).unwrap();
        let d = std::fs::read(out.join(format!("{material}/{material}.glb"))).unwrap();
        let word = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!((&d[..4], word(4), word(8)), (&b"glTF"[..], 2, d.len()));
        let text: Value = serde_json::from_slice(&d[20..20 + word(12)]).unwrap();
        let blob = &d[20 + word(12) + 8..];
        let m = &text["materials"][0];
        assert_eq!(m["alphaMode"].as_str(), mode);
        assert_eq!(m.get("emissiveTexture").is_some(), glow);
        for img in text["images"].as_array().unwrap() {
            let view = &text["bufferViews"][img["bufferView"].as_u64().unwrap() as usize];
            let (at, len) = (view["byteOffset"].as_u64().unwrap() as usize, view["byteLength"].as_u64().unwrap() as usize);
            assert_eq!(image::load_from_memory(&blob[at..at + len]).unwrap().dimensions(), (256, 256));
        }
        assert_eq!(text["images"].as_array().unwrap().len(), 3 + glow as usize);
        assert_eq!(out.join(format!("{material}/{material}_glow.png")).exists(), glow);
        assert_eq!(image::open(out.join(format!("{material}/{material}_color.png"))).unwrap().color().has_alpha(), mode.is_some());
    }
    std::fs::remove_dir_all(out).unwrap();
}

#[test]
fn a_recipe_makes_the_same_texture_again() {
    let out = folder("recipe");
    let code = "color color = #7a5a3a \"Colour.\"\nout color = tint(color, 1 + 0.2 * noise(\"n\", 5))\nout height = 0.01 * noise(\"n\", 5)";
    for start in [json!({"material": "rock", "look": "Slate", "seed": 8, "relief": 1.4}), json!({"code": code, "controls": {"color": "#336699"}})] {
        let r = Recipe::read(&job(start)).unwrap();
        core::export(&r, 256, "blender", Some("one"), &out).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(out.join("one/one_recipe.json")).unwrap()).unwrap();
        core::export(&Recipe::read(&job(saved)).unwrap(), 256, "blender", Some("two"), &out).unwrap();
        for kind in ["color", "height", "normal"] {
            assert!(std::fs::read(out.join(format!("one/one_{kind}.png"))).unwrap() == std::fs::read(out.join(format!("two/two_{kind}.png"))).unwrap(), "{kind}");
        }
    }
    std::fs::remove_dir_all(out).unwrap();
}

#[test]
fn a_photo_becomes_seamless_and_stays_with_the_texture() {
    let out = folder("photo");
    let photo = out.join("my photo.PNG");
    // Stones with a strong shadow on one side: the worst kind of photo.
    let s = Recipe::read(&job(json!({"material": "cobblestone", "controls": {"stones": 7}}))).unwrap().make(512).unwrap();
    image::RgbImage::from_fn(400, 300, |x, y| image::Rgb(std::array::from_fn(|k| (s.color[k][(y * 512 + x) as usize].sqrt() * 255.0 * (0.5 + x as f32 / 800.0)) as u8))).save(&photo).unwrap();
    let r = Recipe::read(&job(json!({"material": "from_photo", "controls": {"image": photo}}))).unwrap();
    let made = r.make(512).unwrap();
    assert_eq!(core::measure(&made)["seamless"], true);
    let half = |right: bool| { let mut sum = 0.0; for y in 0..512 { for x in 0..256 { sum += made.color[1][y * 512 + x + 256 * right as usize]; } } sum };
    assert!((half(true) / half(false) - 1.0).abs() < 0.25, "the shadow is still there: {}", half(true) / half(false));
    core::export(&r, 256, "blender", Some("stones"), &out).unwrap();
    std::fs::remove_file(&photo).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(out.join("stones/stones_recipe.json")).unwrap()).unwrap();
    Recipe::read(&job(saved)).unwrap().make(256).unwrap();
    std::fs::remove_dir_all(out).unwrap();
}

#[test]
fn matching_finds_colour_and_size() {
    let made = Recipe::read(&job(json!({"material": "brick", "controls": {"rows": 20, "color": "#4a5a6a"}, "seed": 5}))).unwrap().make(256).unwrap();
    let photo = image::RgbImage::from_fn(256, 256, |x, y| image::Rgb(std::array::from_fn(|k| (texmaker::graph::to_srgb(made.color[k][(y * 256 + x) as usize]) * 255.0) as u8)));
    let start = Recipe::read(&job(json!({"material": "brick", "controls": {"dirt": 0.2}}))).unwrap();
    let (mut r, before, mut after, _) = texmaker::fit::fit(&start, &photo, 6.0, &["dirt".into()], |_| true).unwrap();
    // On a busy computer few tries fit into the time, so go on from there.
    for _ in 0..5 { if after < 0.45 * before { break } let more = texmaker::fit::fit(&r, &photo, 6.0, &["dirt".into()], |_| true).unwrap(); (r, after) = (more.0, more.2) }
    assert!(after < 0.45 * before, "{before} {after}");
    assert_eq!(r.controls["dirt"], 0.2);
    assert!((18..=22).contains(&r.controls["rows"].as_i64().unwrap()), "{}", r.controls["rows"]);
}

/// A small sticker, for tests that must not depend on the library.
const DOT: &str = "about \"A red dot.\"\ngroup \"Stickers\"\non \"brick\"\nd = hypot(u - 0.5 + 0.02 * noise(\"d\", 6), v - 0.5)\nout color = #a01818\nout rough = 0.3\nout height = 0.004\nout alpha = smooth(0.3, 0.28, d)";

#[test]
fn fitting_tiles_have_the_same_border() {
    let out = folder("tiles");
    let r = Recipe::read(&job(json!({"material": "cobblestone", "tiles": 4}))).unwrap();
    let (_, report) = core::export(&r, 256, "unity", Some("yard"), &out).unwrap();
    assert_eq!(report["more_tiles"].as_array().unwrap().len(), 3);
    let open = |k: usize, kind: &str| image::open(out.join(if k == 1 { format!("yard/yard_{kind}.png") } else { format!("yard/yard_{k}_{kind}.png") })).unwrap();
    for kind in ["color", "roughness", "height", "normal", "mask"] {
        let first = open(1, kind).to_rgba16();
        for k in 2..=4 {
            let other = open(k, kind).to_rgba16();
            for i in 0..256 { for (x, y) in [(i, 0), (i, 255), (0, i), (255, i)] {
                let off = first.get_pixel(x, y).0.iter().zip(other.get_pixel(x, y).0).map(|(a, b)| (*a as i32 - b as i32).abs()).max().unwrap();
                assert!(off <= if kind == "height" { 400 } else { 1100 }, "{kind} of tile {k} at {x} {y}: {off}");
            } }
            let changed = first.pixels().zip(other.pixels()).filter(|(a, b)| a != b).count();
            assert!(kind == "mask" || changed > 65536 / 5, "{kind} of tile {k} is nearly the first one: {changed}");
        }
    }
    assert!((2..=4).all(|k| out.join(format!("yard/yard_{k}.glb")).is_file()));
    // What was written can be made again, and fewer tiles leave nothing old behind.
    let mut saved: Value = serde_json::from_str(&std::fs::read_to_string(out.join("yard/yard_recipe.json")).unwrap()).unwrap();
    assert_eq!(saved["tiles"], 4);
    saved["tiles"] = json!(2);
    let before = std::fs::read(out.join("yard/yard_2_color.png")).unwrap();
    core::export(&Recipe::read(&job(saved)).unwrap(), 256, "unity", Some("yard"), &out).unwrap();
    assert!(std::fs::read(out.join("yard/yard_2_color.png")).unwrap() == before, "the second tile does not depend on how many there are");
    assert!(!out.join("yard/yard_3_color.png").exists() && !out.join("yard/yard_4.glb").exists());
    for bad in [json!(0), json!(10), json!("x"), json!(1.5)] { assert!(Recipe::read(&job(json!({"material": "brick", "tiles": bad}))).is_err(), "{bad}") }
    std::fs::remove_dir_all(out).unwrap();
}

/// A wall of large stones has its joint on the border itself, so the cut has to go up to there.
/// Otherwise it runs through the middle of the stones.
#[test]
fn the_cut_follows_the_joints_up_to_the_border() {
    let (n, mut first) = (256, None);
    let r = Recipe::read(&job(json!({"material": "castle_wall", "tiles": 4}))).unwrap();
    let done = texmaker::tiles::draw(&r, n, Default::default(), |k, s, _| {
        let Some(a) = &first else { first = Some(s.color.clone()); return Ok(()) };
        for i in 0..n { for p in [i, (n - 1) * n + i, i * n, i * n + n - 1] { assert_eq!(a[0][p], s.color[0][p], "border of tile {k}") } }
        // Whole stones are new. With a cut that stays away from the border it was not even half.
        let same = (0..n * n).filter(|p| (a[0][*p] - s.color[0][*p]).abs() < 1e-6).count();
        assert!(same < n * n / 2, "tile {k} has {same} pixels of the first one");
        Ok(())
    });
    assert!(done.is_ok());
}

/// What the small preview shows is what gets saved large.
#[test]
fn every_size_has_the_same_tiles() {
    let r = Recipe::read(&job(json!({"material": "castle_wall", "tiles": 4}))).unwrap();
    let draw = |n: usize| {
        let mut list = vec![];
        assert!(texmaker::tiles::draw(&r, n, Default::default(), |_, s, _| { list.push(s.color[0].clone()); Ok(()) }).is_ok());
        list
    };
    let (small, large) = (draw(256), draw(512));
    // Squares of 1/32 of a tile, so that single grains do not matter.
    let rough = |list: &[Vec<f32>], n: usize| -> Vec<Vec<f32>> { list.iter().map(|p| {
        let mut out = vec![0.0; 32 * 32];
        for (i, x) in p.iter().enumerate() { out[i / n * 32 / n * 32 + i % n * 32 / n] += x * (32 * 32) as f32 / (n * n) as f32 }
        out
    }).collect() };
    let (small, large) = (rough(&small, 256), rough(&large, 512));
    let off = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32;
    for k in 0..4 { for j in (0..4).filter(|j| *j != k) {
        let (same, other) = (off(&small[k], &large[k]), off(&small[k], &large[j]));
        assert!(same * 3.0 < other, "tile {k}: {same} from itself, {other} from tile {j}");
    } }
}

#[test]
fn stickers_are_saved_see_through() {
    let out = folder("sticker");
    let r = Recipe::read(&job(json!({"code": DOT, "tiles": 2}))).unwrap();
    assert!(r.sticker());
    assert_eq!(r.ground().unwrap().material.name, "brick");
    core::export(&r, 256, "unreal", Some("dot"), &out).unwrap();
    let open = |n: &str| image::open(out.join("dot").join(n)).unwrap().to_rgba8();
    let (one, two) = (open("dot_color.png"), open("dot_2_color.png"));
    assert_eq!((one.get_pixel(128, 128).0[3], one.get_pixel(2, 2).0[3]), (255, 0));
    // No dark rim: the color goes on where nothing is to be seen.
    assert_eq!(one.get_pixel(2, 2).0[..3], one.get_pixel(128, 128).0[..3]);
    assert!(one != two, "two stickers of one kind differ");
    let d = std::fs::read(out.join("dot/dot.glb")).unwrap();
    let text: Value = serde_json::from_slice(&d[20..20 + u32::from_le_bytes(d[12..16].try_into().unwrap()) as usize]).unwrap();
    assert_eq!(text["materials"][0]["alphaMode"], "BLEND");
    // Shown on its ground it is solid again.
    let s = r.make(256).unwrap();
    let on = s.on(&r.ground().unwrap().make(256).unwrap());
    assert!(on.alpha.is_none() && on.color[0][128 * 256 + 128] == s.color[0][128 * 256 + 128]);
    std::fs::remove_dir_all(out).unwrap();
}
