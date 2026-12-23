//! Every built-in material must draw cleanly in every look, with extreme settings, and tile.

use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use texmaker::core::{Recipe, Surface, measure, seam};
use texmaker::lang::Control;
use texmaker::materials::{Material, built_in};

fn recipe(m: &Arc<Material>, given: &Map<String, Value>) -> Recipe {
    Recipe { material: m.clone(), controls: m.resolve(given).unwrap(), seed: 1, relief: 1.0, tiles: 1 }
}

fn drawable() -> impl ParallelIterator<Item = &'static Arc<Material>> {
    built_in().par_iter().filter(|m| m.name != "from_photo")
}

fn sound(s: &Surface, what: &str) {
    let in_range = |f: &[f32], name: &str| assert!(f.iter().all(|x| (0.0..=1.0).contains(x)), "{what}: {name} leaves 0..1");
    s.color.iter().for_each(|f| in_range(f, "color"));
    in_range(&s.rough, "rough");
    in_range(&s.metal, "metal");
    if let Some(a) = &s.alpha { in_range(a, "alpha") }
    assert!(s.height.iter().all(|x| x.is_finite()), "{what}: height");
    if let Some(n) = &s.normal { assert!((0..n[0].len()).all(|i| ((n[0][i].powi(2) + n[1][i].powi(2) + n[2][i].powi(2)) - 1.0).abs() < 0.01 && n[2][i] >= 0.0), "{what}: normals") }
}

#[test]
fn every_look_draws_and_tiles() {
    let bad: Vec<String> = drawable().flat_map_iter(|m| {
        assert!(!m.program.about.is_empty() && !m.program.group.is_empty() && m.program.looks.len() >= 2, "{}", m.name);
        assert!(m.program.idle.is_empty(), "{}: {:?} do nothing", m.name, m.program.idle);
        m.program.looks.iter().map(|l| Some(&l.0)).chain([None]).filter_map(|look| {
            let what = format!("{} {look:?}", m.name);
            let r = recipe(m, &look.map_or(Map::new(), |l| m.look(l).unwrap()));
            let s = r.make(256).unwrap();
            assert!(s.notes.is_empty(), "{what}: {:?}", s.notes);
            sound(&s, &what);
            (measure(&s)["seamless"] != true).then(|| format!("{what}: {:?}", seam(&s)))
        }).collect::<Vec<_>>()
    }).collect();
    assert!(bad.is_empty(), "not seamless:\n{}", bad.join("\n"));
}

#[test]
fn extreme_settings_do_not_break_anything() {
    drawable().for_each(|m| {
        for (name, c, ..) in &m.program.controls {
            let values = match c {
                Control::Dial { .. } => vec![json!(0), json!(1)],
                Control::Count { lo, hi, .. } => vec![json!(lo), json!(hi)],
                Control::Color { .. } => vec![json!("#000"), json!("#ffffff")],
                Control::Choice { options } => options.iter().map(|o| json!(o)).collect(),
                Control::Picture => continue,
            };
            for v in values {
                let what = format!("{} {name}={v}", m.name);
                let s = recipe(m, &Map::from_iter([(name.clone(), v)])).make(256).unwrap_or_else(|e| panic!("{what}: {e}"));
                sound(&s, &what);
                assert!(seam(&s).iter().all(|x| x.1 < 1.6), "{what}: {:?}", seam(&s));
            }
        }
        // Everything at its lowest, then everything at its highest.
        for high in [false, true] {
            let all = m.program.controls.iter().filter_map(|(k, c, ..)| Some((k.clone(), match c {
                Control::Dial { .. } => json!(high as u8),
                Control::Count { lo, hi, .. } => json!(if high { hi } else { lo }),
                _ => return None,
            }))).collect();
            sound(&recipe(m, &all).make(256).unwrap(), &format!("{} all {high}", m.name));
        }
    });
}

/// A small preview must promise what the large file delivers.
#[test]
fn sizes_agree() {
    drawable().for_each(|m| {
        let r = recipe(m, &Map::new());
        let (small, large) = (r.make(512).unwrap(), r.make(1024).unwrap());
        let mean = |f: &[f32]| f.iter().map(|x| *x as f64).sum::<f64>() / f.len() as f64;
        for (what, a, b, room) in [("green", &small.color[1], &large.color[1], 0.03), ("rough", &small.rough, &large.rough, 0.04), ("metal", &small.metal, &large.metal, 0.05), ("height", &small.height, &large.height, 0.006)] {
            assert!((mean(a) - mean(b)).abs() < room, "{}: {what} {} {}", m.name, mean(a), mean(b));
        }
    });
}

#[test]
fn seeds_change_the_picture_and_the_same_seed_repeats_it() {
    drawable().for_each(|m| {
        let r = recipe(m, &Map::new());
        let a = r.make(256).unwrap();
        assert!(a.color == r.make(256).unwrap().color, "{} is not repeatable", m.name);
        assert!(a.color != Recipe { seed: 2, ..r }.make(256).unwrap().color, "{} ignores the seed", m.name);
    });
}

#[test]
fn the_ready_made_pictures_are_all_there_and_fresh() {
    use texmaker::{core, materials::{self, SHEET_ACROSS, SHEET_SIDE}};
    let all = materials::built_in();
    assert_eq!(all.last().unwrap().name, "from_photo", "from_photo must stay last");
    let entries: Vec<_> = materials::entries(all).filter(|(m, _)| m.name != "from_photo").collect();
    assert!(entries.len() >= 500, "{} ready-made textures", entries.len());
    let sheet = image::load_from_memory(materials::SHEET).unwrap().to_rgb8();
    let side = SHEET_SIDE as usize;
    assert_eq!(sheet.dimensions(), ((SHEET_ACROSS * side) as u32, (side * entries.len().div_ceil(SHEET_ACROSS)) as u32), "run: texmaker thumbs assets/thumbs.jpg");
    // Draw some of them again: a picture that shows an older or another material stands out.
    let some: Vec<usize> = (0..entries.len()).step_by(23).collect();
    let fresh = core::balls(&some.iter().map(|i| entries[*i].clone()).collect::<Vec<_>>(), side).unwrap();
    for (i, ball) in some.into_iter().zip(fresh) {
        let (m, k) = &entries[i];
        let at = materials::in_sheet(m, *k).unwrap();
        assert_eq!(at, i, "{}: wrong place in the sheet", m.name);
        let (x0, y0) = (at % SHEET_ACROSS * side, at / SHEET_ACROSS * side);
        let mut off = 0.0;
        for (x, y, p) in ball.enumerate_pixels() {
            let q = sheet.get_pixel(x0 as u32 + x, y0 as u32 + y);
            off += (0..3).map(|c| (p[c] as f64 - q[c] as f64).abs()).sum::<f64>();
        }
        let off = off / (3 * side * side) as f64;
        assert!(off < 8.0, "{} {k}: the picture differs by {off:.1}, run: texmaker thumbs assets/thumbs.jpg", m.name);
    }
}

#[test]
fn searching_finds_looks() {
    use texmaker::materials;
    let found = |text: &str| materials::search(materials::built_in(), text).iter().map(|(m, k)| match k { 0 => m.name.clone(), k => format!("{}/{}", m.name, m.look_name(*k).unwrap()) }).collect::<Vec<_>>();
    for (text, first) in [("emerald", "crystals/Emerald"), ("night silk", "silk/Night silk"), ("bell metal", "cast_metal/Bell metal"), ("grass", "grass")] {
        assert_eq!(found(text).first().map(String::as_str), Some(first), "{text}");
    }
    assert!(found("chocolate").len() >= 8 && found("xyzzy").is_empty());
}

#[test]
fn words_that_people_type_find_something() {
    use texmaker::materials;
    for (typed, called) in materials::ALSO {
        for w in called.split(' ') { assert!(materials::built_in().iter().any(|m| format!("{} {} {}", m.name, m.program.group, m.program.about).to_lowercase().contains(w) || m.program.looks.iter().any(|l| l.0.to_lowercase().contains(w))), "nothing is called {w}") }
        for w in typed.split(' ') {
            let n = materials::search(materials::built_in(), w).len();
            assert!((1..400).contains(&n), "{w} finds {n}");
        }
    }
    let first = |text: &str| materials::search(materials::built_in(), text).first().map(|(m, _)| m.name.clone()).unwrap_or_default();
    assert_eq!(first("sidewalk"), "pavement");
    assert_eq!(first("lava"), "lava");
}

#[test]
fn stickers_end_inside_their_picture() {
    drawable().filter(|m| m.program.group == texmaker::core::STICKERS).for_each(|m| {
        assert!(texmaker::materials::find(&m.program.on).is_ok(), "{} is shown on {:?}, which is not in the library", m.name, m.program.on);
        for look in m.program.looks.iter().map(|l| Some(&l.0)).chain([None]) {
            let what = format!("{} {look:?}", m.name);
            let r = recipe(m, &look.map_or(Map::new(), |l| m.look(l).unwrap()));
            let s = r.make(256).unwrap();
            let a = s.alpha.as_ref().unwrap_or_else(|| panic!("{what} is not see-through"));
            let share = a.iter().sum::<f32>() / a.len() as f32;
            // A hairline crack covers very little, but then it has to be clearly there.
            let clear = a.iter().filter(|a| **a > 0.6).count();
            assert!(share < 0.95 && (share > 0.01 || share > 0.004 && clear > 80), "{what} covers {share}, {clear} clearly");
            // At the border there is nothing, or it goes on at the other side: lines on a road, tracks.
            for (side, step, next) in [("left", 256, 255), ("top", 1, 255 * 256)] {
                let pairs: Vec<(f32, f32)> = (0..256).map(|i| (a[i * step], a[i * step + next])).collect();
                let open = pairs.iter().fold(0.0f32, |m, (p, q)| m.max(*p).max(*q));
                let jump = pairs.iter().map(|(p, q)| (p - q).abs()).sum::<f32>() / 256.0;
                assert!(open < 0.02 || jump < 0.05, "{what} is cut off at the {side}: {open}, {jump}");
            }
            let other = Recipe { seed: 2, ..r.clone() }.make(256).unwrap();
            assert!(other.color != s.color || other.alpha != s.alpha, "{what} is the same with every seed");
        }
    });
}
