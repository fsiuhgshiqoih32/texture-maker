//! Several textures that belong together: seen side by side in the same light, and written in one go.

use crate::core::{self, Look, Recipe, Surface, average_color, good_place, postable, round};
use crate::preview::{Maps, cells};
use crate::scene::{Far, Stand, stage};
use crate::{VERSION, preview};
use image::{RgbImage, imageops};
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::path::Path;

pub const MOST: usize = 12;

struct Part { name: String, r: Recipe, look: Look, stand: Stand }

/// The textures of a set. `shared` settings go to every material that has a control of this name.
fn read(job: &Map<String, Value>) -> Result<(Vec<Part>, Vec<String>), String> {
    let list = job.get("textures").and_then(Value::as_array).filter(|l| !l.is_empty()).ok_or("textures must be a list, such as [{\"material\": \"castle_wall\"}, {\"material\": \"cobblestone\"}]")?;
    if list.len() > MOST { return Err(format!("a set has up to {MOST} textures, this one has {}", list.len())) }
    let shared = match job.get("shared") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(s)) => s.clone(),
        _ => return Err("shared must be an object like {\"moss\": 0.4}".into()),
    };
    const KNOWN: [&str; 11] = ["name", "material", "code", "look", "controls", "seed", "relief", "tiles", "as", "tile_meters", "about"];
    let mut used: Vec<&String> = vec![];
    let mut parts: Vec<Part> = vec![];
    for (i, one) in list.iter().enumerate() {
        let wrong = |e: String| format!("texture {}: {e}", i + 1);
        let one = one.as_object().ok_or_else(|| wrong("must be an object like {\"material\": \"brick\"}".into()))?;
        if let Some(k) = one.keys().find(|k| !KNOWN.contains(&k.as_str())) { return Err(wrong(format!("there is no {k} here. Settings of a material go inside controls"))) }
        let bare = Recipe::read(&one.iter().filter(|(k, _)| *k != "controls").map(|(k, v)| (k.clone(), v.clone())).collect()).map_err(wrong)?;
        let mut controls: Map<String, Value> = shared.iter().filter(|(k, _)| bare.material.control(k).is_some()).map(|(k, v)| (k.clone(), v.clone())).collect();
        used.extend(shared.keys().filter(|k| bare.material.control(k).is_some()));
        match one.get("controls") { None | Some(Value::Null) => {} Some(Value::Object(c)) => controls.extend(c.clone()), _ => return Err(wrong("controls must be an object like {\"rust\": 0.6}".into())) }
        let mut whole = one.clone();
        whole.insert("controls".into(), Value::Object(controls));
        let r = Recipe::read(&whole).map_err(wrong)?;
        let look = Look::read(&whole).map_err(wrong)?;
        let mut name = one.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or(&r.material.name).trim().to_string();
        crate::materials::good_name(&name).map_err(wrong)?;
        if parts.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
            if one.get("name").is_some() { return Err(wrong(format!("there already is one called {name} in this set"))) }
            name = (2..).map(|k| format!("{name}_{k}")).find(|n| !parts.iter().any(|p| p.name.eq_ignore_ascii_case(n))).unwrap();
        }
        let stand = look.stand.unwrap_or_else(|| Stand::of(&r.material));
        parts.push(Part { name, r, look, stand });
    }
    let unused = shared.keys().filter(|k| !used.contains(k)).cloned().collect();
    Ok((parts, unused))
}

/// Lightness and strength of a colour, both 0 to 100, as people see them.
fn tone(c: [u8; 3]) -> (f32, f32) {
    let c = c.map(|x| crate::graph::to_linear(x as f32 / 255.0));
    let [l, a, b] = crate::fit::oklab(&c.map(|x| vec![x]));
    (l[0] * 100.0, a[0].hypot(b[0]) * 100.0)
}

/// What does not go together.
fn odd(parts: &[Part], tones: &[(f32, f32)]) -> Vec<String> {
    let mut out = vec![];
    let middle = |mut x: Vec<f32>| { x.sort_by(f32::total_cmp); x[x.len() / 2] };
    let solid: Vec<usize> = (0..parts.len()).filter(|i| !parts[*i].r.sticker()).collect();
    if solid.len() > 2 {
        let (l, c) = (middle(solid.iter().map(|i| tones[*i].0).collect()), middle(solid.iter().map(|i| tones[*i].1).collect()));
        for i in &solid {
            let (own, name) = (tones[*i], &parts[*i].name);
            if (own.0 - l).abs() > 24.0 { out.push(format!("{name} is much {} than the others (lightness {:.0}, the middle of the set is {l:.0}).", if own.0 > l { "lighter" } else { "darker" }, own.0)) }
            if own.1 > c + 7.0 { out.push(format!("{name} is much more colourful than the others (strength of colour {:.0}, the middle of the set is {c:.0}). Fine for something that should catch the eye, otherwise duller.", own.1)) }
        }
    }
    let flat: Vec<&str> = parts.iter().filter(|p| p.r.material.program.group == "Cartoon").map(|p| p.name.as_str()).collect();
    if !flat.is_empty() && flat.len() < parts.len() { out.push(format!("Cartoon and realistic textures are mixed: {} {} from the group Cartoon.", flat.join(", "), if flat.len() == 1 { "is" } else { "are" })) }
    let wide: Vec<f32> = solid.iter().map(|i| parts[*i].look.metres).collect();
    let (lo, hi) = wide.iter().fold((f32::MAX, 0.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
    if hi > lo * 2.01 { out.push(format!("One tile is {lo} m wide for some and {hi} m for others, so that some look blurry next to others in the game. Stay within a factor of 2, or make the wide ones with more pixels.")) }
    out
}

/// All of them in the same light. Walls stand on the first floor of the set.
fn picture(parts: &[Part], made: &[(Surface, Option<Surface>)]) -> RgbImage {
    let across = match parts.len() { 1 | 2 | 4 => 2, _ => 3 };
    let (w, h) = if across == 2 { (756, 430) } else { (500, 300) };
    let far: Vec<Far> = made.par_iter().map(|(s, used)| Far::new(Maps::new(used.as_ref().unwrap_or(s), 1024))).collect();
    let floor = parts.iter().position(|p| p.stand == Stand::Floor && !p.r.sticker());
    let list = parts.iter().enumerate().map(|(i, p)| {
        if p.r.sticker() {
            let mut out = RgbImage::from_pixel(w, h, image::Rgb([30, 31, 34]));
            let one = preview::wall(far[i].first(), h as usize, [0.0; 2], 1.0);
            imageops::replace(&mut out, &one, (w - h) as i64 / 2, 0);
            return (format!("{}, a sticker", p.name), out);
        }
        let ground = floor.filter(|f| *f != i).map(|f| (&far[f], parts[f].look.metres));
        let what = if p.stand == Stand::Floor { "as a floor" } else { "as a wall" };
        (format!("{}, {what}", p.name), stage(&far[i], p.stand, p.look.metres, ground, false, w as usize, h as usize))
    }).collect::<Vec<_>>();
    cells(&list, across, w, h)
}

fn look_at(parts: &[Part], unused: &[String]) -> Result<(RgbImage, Value), String> {
    let made: Vec<(Surface, Option<Surface>)> = parts.iter().map(|p| { let s = p.r.make(1024).map_err(|e| format!("{}: {e}", p.name))?; let used = p.r.in_use(&s); Ok((s, used)) }).collect::<Result<_, String>>()?;
    let tones: Vec<(f32, f32)> = made.iter().map(|m| tone(average_color(&m.0))).collect();
    let facts: Vec<Value> = parts.iter().zip(&made).zip(&tones).map(|((p, m), t)| {
        let c = core::measure(&m.0);
        json!({"name": p.name, "recipe": p.r.json(), "average_color": c["average_color"], "lightness": round(t.0, 0), "strength_of_color": round(t.1, 0), "advice": c["advice"]})
    }).collect();
    let mut together = odd(parts, &tones);
    if !unused.is_empty() { together.push(format!("No material of this set has a control called {}, so that shared setting changes nothing.", unused.join(" or "))) }
    Ok((picture(parts, &made), json!({"textures": facts, "together": together})))
}

/// Show the set. Nothing is saved.
pub fn show(job: &Map<String, Value>) -> Result<(Vec<u8>, Value), String> {
    let (parts, unused) = read(job)?;
    let (img, report) = look_at(&parts, &unused)?;
    Ok((postable(&img), report))
}

/// Write every texture of the set to out_dir/name/, each into a folder of its own, with one picture of all.
pub fn make(job: &Map<String, Value>, name: &str, size: usize, engine: &str, out_dir: &Path, replace: bool) -> Result<(Vec<u8>, Value), String> {
    let (parts, unused) = read(job)?;
    let mark = format!("{name}_set.json");
    let (folder, ours) = good_place(name, out_dir, &mark)?;
    if ours && !replace { return Err(format!("There already is a set called {name} in {}. Pick another name, or say that it should be replaced (replace).", out_dir.display())) }
    let (img, mut report) = look_at(&parts, &unused)?; // mistakes show before anything is written
    for p in &parts { core::place(&p.name, &folder)?; }
    let fail = |e: std::io::Error| format!("{} could not be written: {e}", folder.display());
    std::fs::create_dir_all(&folder).map_err(fail)?;
    let mut recipes = vec![];
    for (p, facts) in parts.iter().zip(report["textures"].as_array_mut().unwrap()) {
        let (_, done) = core::export(&p.r, size, engine, Some(&p.name), &folder)?;
        facts["files"] = done["files"].clone();
        if let Some(t) = done.get("more_tiles") { facts["more_tiles"] = t.clone() }
        let mut one = p.r.json();
        one.insert("name".into(), json!(p.name));
        if !p.r.material.built_in { one.insert("code".into(), json!(p.r.material.source)); }
        one.insert("as".into(), json!(if p.stand == Stand::Floor { "floor" } else { "wall" }));
        one.insert("tile_meters".into(), json!(round(p.look.metres, 3)));
        recipes.push(Value::Object(one));
    }
    std::fs::write(folder.join(format!("{name}_set.jpg")), core::jpeg(&img, 90)).map_err(fail)?;
    let recipe = json!({"name": name, "size": size, "engine": engine, "version": VERSION, "textures": recipes});
    std::fs::write(folder.join(&mark), serde_json::to_string_pretty(&recipe).unwrap() + "\n").map_err(fail)?;
    report["folder"] = json!(folder.to_string_lossy());
    report["layout"] = json!("each texture has a folder of its own inside; its files are named there");
    report["picture"] = json!(format!("{name}_set.jpg"));
    // Folders that an earlier version of the set had stay: they may be in use.
    let more: Vec<String> = std::fs::read_dir(&folder).map_err(fail)?.filter_map(|e| { let e = e.ok()?; let n = e.file_name().to_string_lossy().into_owned(); (e.path().is_dir() && !parts.iter().any(|p| p.name.eq_ignore_ascii_case(&n))).then_some(n) }).collect();
    if !more.is_empty() { report["from_before"] = json!(more) }
    Ok((postable(&img), report))
}
