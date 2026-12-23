//! Make, check and save. The window, the command line and the AI connector all call this.

use crate::graph::{Live, to_srgb};
use crate::lang::Control;
use crate::materials::{Entry, Material, SHEET, SHEET_ACROSS, SHEET_SIDE, Values, find, good_name, home, in_sheet};
use crate::preview;
use crate::run::{Drawn, Oops};
use crate::scene::{self, Place, Stand};
use crate::whole::{blur, normals, occlusion};
use crate::{VERSION, glb, real, tiles};
use image::RgbImage;
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub const SIZES: [usize; 5] = [256, 512, 1024, 2048, 4096];
pub const ENGINES: [(&str, &str); 5] = [
    ("blender", "Separate maps, OpenGL normals."),
    ("roblox", "Separate maps, OpenGL normals, for SurfaceAppearance."),
    ("unity", "OpenGL normals, plus a mask map (metallic, occlusion, -, smoothness) for URP and HDRP."),
    ("unreal", "DirectX normals, plus a packed ORM map (occlusion, roughness, metallic)."),
    ("godot", "OpenGL normals, plus a packed ORM map. Also fits glTF."),
];

/// A finished texture, as plain numbers.
pub struct Surface {
    pub n: usize,
    pub color: [Vec<f32>; 3],
    pub rough: Vec<f32>,
    pub metal: Vec<f32>,
    /// In tile widths: 0.01 is 1 % of the tile.
    pub height: Vec<f32>,
    /// Only where the shape is finer than the height map can say.
    pub normal: Option<[Vec<f32>; 3]>,
    pub glow: Option<[Vec<f32>; 3]>,
    pub alpha: Option<Vec<f32>>,
    pub notes: Vec<String>,
    /// Flat colours and even roughness are wanted here.
    pub cartoon: bool,
    /// Something to put on top of another surface. It ends inside its picture and need not tile.
    pub sticker: bool,
}

impl Surface {
    /// The same picture with fewer pixels.
    pub fn small(&self, size: usize) -> Surface {
        let less = |f: &Vec<f32>| preview::shrink(f, self.n, size.min(self.n));
        let three = |p: &[Vec<f32>; 3]| p.each_ref().map(less);
        Surface {
            n: size.min(self.n), color: three(&self.color), rough: less(&self.rough), metal: less(&self.metal), height: less(&self.height),
            normal: self.normal.as_ref().map(three), glow: self.glow.as_ref().map(three), alpha: self.alpha.as_ref().map(less), notes: vec![], cartoon: self.cartoon, sticker: self.sticker,
        }
    }

    /// This one on top of another surface, as an engine shows a decal: what lies below keeps its
    /// large shapes and loses its fine grain.
    pub fn on(&self, ground: &Surface) -> Surface {
        let Some(alpha) = &self.alpha else { return self.small(self.n) };
        let n = self.n;
        let mix = |a: &[f32], b: &[f32]| -> Vec<f32> { a.par_iter().zip(b).zip(alpha).map(|((a, b), t)| a + (b - a) * t).collect() };
        let three = |a: &[Vec<f32>; 3], b: &[Vec<f32>; 3]| -> [Vec<f32>; 3] { std::array::from_fn(|k| mix(&a[k], &b[k])) };
        let calm = blur(&ground.height, n, 0.003, 0.003);
        let height: Vec<f32> = (0..n * n).into_par_iter().map(|i| ground.height[i] + (calm[i] + self.height[i] - ground.height[i]) * alpha[i]).collect();
        let normal = (self.normal.is_some() || ground.normal.is_some()).then(|| {
            let of = |s: &Surface, h: &[f32]| s.normal.clone().unwrap_or_else(|| normals(h, n));
            three(&of(ground, &ground.height), &of(self, &self.height))
        });
        let dark = || std::array::from_fn(|_| vec![0.0; n * n]);
        let glow = (self.glow.is_some() || ground.glow.is_some()).then(|| three(ground.glow.as_ref().unwrap_or(&dark()), self.glow.as_ref().unwrap_or(&dark())));
        Surface { n, color: three(&ground.color, &self.color), rough: mix(&ground.rough, &self.rough), metal: mix(&ground.metal, &self.metal), height, normal, glow, alpha: ground.alpha.clone(), notes: vec![], cartoon: self.cartoon, sticker: false }
    }
}

/// The group of what is put on top of other things.
pub const STICKERS: &str = "Stickers";

/// Everything that makes one texture: the same recipe always gives the same picture.
#[derive(Clone)]
pub struct Recipe {
    pub material: Arc<Material>,
    pub controls: Values,
    pub seed: u32,
    pub relief: f32,
    /// So many different ones are made that fit together in any order.
    pub tiles: usize,
}

fn whole(name: &str, v: &Value, lo: f64, hi: f64) -> Result<f64, String> {
    let x = match v { Value::Number(n) => n.as_f64(), Value::String(s) => s.trim().parse().ok(), _ => None };
    match x {
        Some(x) if x.fract() == 0.0 && (lo..=hi).contains(&x) => Ok(x),
        _ => Err(format!("{name} must be a whole number from {lo} to {hi}, got {v}")),
    }
}

pub fn read_size(v: &Value) -> Result<usize, String> {
    let x = whole("size", v, 1.0, 1e6)? as usize;
    if SIZES.contains(&x) { Ok(x) } else { Err(format!("size must be one of {}, got {x}", SIZES.map(|s| s.to_string()).join(", "))) }
}

impl Recipe {
    /// From `material` or `code`, with `look`, `controls`, `seed` and `relief`.
    pub fn read(job: &Map<String, Value>) -> Result<Recipe, String> {
        let text = |k: &str| job.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty());
        let material = match (text("code"), text("material")) {
            (Some(code), name) => {
                let name = name.or(text("name")).unwrap_or("new_material");
                Arc::new(Material::new(name, code).map_err(|e| format!("The material code has a mistake. {e}"))?)
            }
            (None, Some(name)) => find(name)?,
            (None, None) => return Err("say which material, or give the code of a new one".into()),
        };
        let mut given = match text("look") {
            Some(l) => material.look(l).ok_or_else(|| {
                let looks: Vec<&str> = material.program.looks.iter().map(|x| x.0.as_str()).collect();
                format!("{} has no look called \"{l}\". It has: {}", material.name, looks.join(", "))
            })?,
            None => Map::new(),
        };
        match job.get("controls") {
            None | Some(Value::Null) => {}
            Some(Value::Object(c)) => given.extend(c.clone()),
            _ => return Err("controls must be an object like {\"rust\": 0.6}".into()),
        }
        let seed = job.get("seed").map_or(Ok(1.0), |v| whole("seed", v, 0.0, u32::MAX as f64))? as u32;
        let relief = match job.get("relief") {
            None | Some(Value::Null) => 1.0,
            Some(v) => match v { Value::Number(n) => n.as_f64(), Value::String(s) => s.parse().ok(), _ => None }.filter(|x| (0.0..=4.0).contains(x))
                .ok_or_else(|| format!("relief must be a number from 0 to 4, got {v}"))?,
        };
        let count = job.get("tiles").filter(|v| !v.is_null()).map_or(Ok(1.0), |v| whole("tiles", v, 1.0, tiles::MOST as f64))? as usize;
        Ok(Recipe { controls: material.resolve(&given)?, material, seed, relief: relief as f32, tiles: count })
    }

    pub fn draw(&self, n: usize, live: Live) -> Result<Surface, Oops> {
        let Drawn { color, rough, metal, height, normal, glow, alpha, notes } = self.material.make(&self.controls, n, self.seed, self.relief, live)?;
        Ok(Surface { n, color, rough, metal, height, normal, glow, alpha, notes, cartoon: self.material.program.group == "Cartoon", sticker: self.sticker() })
    }

    pub fn sticker(&self) -> bool { self.material.program.group == STICKERS }

    /// What a sticker is shown on.
    pub fn ground(&self) -> Option<Recipe> {
        if !self.sticker() { return None }
        let m = find(&self.material.program.on).or_else(|_| find("concrete")).ok()?;
        // In good condition, for its own cracks and stains would be taken for the sticker.
        let calm = m.program.controls.iter().filter(|(k, c, ..)| ["cracks", "stains", "repairs", "damage", "peeling", "dirt", "knots"].contains(&k.as_str()) && matches!(c, Control::Dial { .. })).map(|(k, ..)| (k.clone(), json!(0))).collect();
        Some(Recipe { controls: m.resolve(&calm).ok()?, material: m, seed: 1, relief: 1.0, tiles: 1 })
    }

    /// As it looks in use: a sticker lies on its ground.
    pub fn in_use(&self, s: &Surface) -> Option<Surface> {
        Some(s.on(&self.ground()?.make(s.n).ok()?))
    }

    /// The small picture for the shelf.
    pub fn thumb(&self, side: usize) -> Result<RgbImage, String> {
        let s = self.make(512)?;
        Ok(match self.in_use(&s) { Some(s) => preview::wall(&preview::Maps::new(&s, 512), side, [0.0; 2], 1.0), None => preview::thumb(&s, side) })
    }

    /// Draw it, with mistakes in the code as plain text.
    pub fn make(&self, n: usize) -> Result<Surface, String> {
        self.draw(n, Live::default()).map_err(|e| match e {
            Oops::Fault(f) => format!("The material code of {} has a mistake. {f}", self.material.name),
            Oops::Stopped => "stopped".into(),
        })
    }

    pub fn json(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("material".into(), json!(self.material.name));
        m.insert("controls".into(), Value::Object(self.controls.clone()));
        m.insert("seed".into(), json!(self.seed));
        m.insert("relief".into(), json!((self.relief as f64 * 1000.0).round() / 1000.0));
        if self.tiles > 1 { m.insert("tiles".into(), json!(self.tiles)); }
        m
    }

    pub fn title(&self) -> String {
        let changed = self.material.program.controls.iter().filter(|(k, c, ..)| self.controls[k] != c.default()).map(|(k, c, ..)| {
            let v = &self.controls[k];
            let s = v.as_str().map_or_else(|| v.to_string(), str::to_string);
            format!("{k} {}", if *c == Control::Picture { Path::new(&s).file_name().unwrap_or_default().to_string_lossy().into_owned() } else { s })
        });
        let all: Vec<String> = [self.material.name.replace('_', " "), format!("seed {}", self.seed)].into_iter().chain(changed).collect();
        all.join("   ").chars().take(170).collect()
    }
}

// --------------------------------------------------------------------- checks

/// How the step across each tile edge compares with the worst step inside the tile. A seam is a
/// jump bigger than any that the pattern has on its own.
pub fn seam(s: &Surface) -> Vec<(String, f32)> {
    let n = s.n;
    let seen = s.alpha.as_ref().filter(|_| s.sticker);
    let steps = |planes: &[&Vec<f32>], srgb: bool, down: bool| {
        let lines: Vec<f64> = (0..n).into_par_iter().map(|i| {
            let before = (i + n - 1) % n;
            let at = |p: &Vec<f32>, i: usize, k: usize| { let at = if down { i * n + k } else { k * n + i }; let x = if srgb { to_srgb(p[at]) } else { p[at] }; seen.map_or(x, |a| x * a[at]) };
            planes.iter().map(|p| (0..n).map(|k| (at(p, i, k) - at(p, before, k)).abs() as f64).sum::<f64>()).sum::<f64>()
        }).collect();
        (lines[0] / lines[1..].iter().cloned().fold(1e-9 * n as f64, f64::max)) as f32
    };
    let mut out = vec![];
    for (down, side) in [(false, "left_right"), (true, "top_bottom")] {
        out.push((format!("color_{side}"), steps(&s.color.iter().collect::<Vec<_>>(), true, down)));
        out.push((format!("height_{side}"), steps(&[&s.height], false, down)));
    }
    out
}

pub(crate) fn round(x: f32, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (x as f64 * k).round() / k
}

pub fn average_color(s: &Surface) -> [u8; 3] {
    s.color.each_ref().map(|p| (to_srgb((p.par_iter().map(|x| *x as f64).sum::<f64>() / p.len() as f64) as f32) * 255.0).round() as u8)
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The main colours of a picture, most common first, and how much its brightness varies.
fn palette(pixels: &[[f32; 3]]) -> (Vec<String>, f32) {
    let n = (pixels.len() as f64).sqrt() as usize;
    // Evenly spread places that never line up with a pattern.
    let some: Vec<[f32; 3]> = (0..4096).map(|i| pixels[((i as f64 * 0.569_840_290_998).fract() * n as f64) as usize * n + ((i as f64 * 0.754_877_666_247).fract() * n as f64) as usize]).collect();
    let light = |p: &[f32; 3]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let mut order = some.clone();
    order.sort_by(|a, b| light(a).total_cmp(&light(b)));
    let mut means: Vec<[f32; 3]> = (0..5).map(|i| order[(2 * i + 1) * order.len() / 10]).collect();
    let mut count = [0usize; 5];
    for _ in 0..8 {
        let mut sum = [[0.0f32; 3]; 5];
        count = [0; 5];
        for p in &some {
            let far = |m: &[f32; 3]| (0..3).map(|k| (m[k] - p[k]).powi(2)).sum::<f32>();
            let i = (0..5).min_by(|a, b| far(&means[*a]).total_cmp(&far(&means[*b]))).unwrap();
            count[i] += 1;
            (0..3).for_each(|k| sum[i][k] += p[k]);
        }
        for i in 0..5 { if count[i] > 0 { means[i] = sum[i].map(|x| x / count[i] as f32) } }
    }
    let mut list: Vec<(usize, [f32; 3])> = count.into_iter().zip(means).filter(|c| c.0 > 0).collect();
    list.sort_by_key(|c| std::cmp::Reverse(c.0));
    let mean = some.iter().map(light).sum::<f32>() / some.len() as f32;
    let spread = (some.iter().map(|p| (light(p) - mean).powi(2)).sum::<f32>() / some.len() as f32).sqrt();
    (list.into_iter().map(|c| hex(c.1.map(|x| (x * 255.0).round() as u8))).collect(), spread)
}

fn shown(s: &Surface) -> Vec<[f32; 3]> {
    (0..s.n * s.n).into_par_iter().map(|i| std::array::from_fn(|k| to_srgb(s.color[k][i]))).collect()
}

/// Facts about the texture, and advice on what would make it look better.
pub fn measure(s: &Surface) -> Value {
    let n = s.n;
    let mut pixels = shown(s);
    if let Some(a) = s.alpha.as_ref().filter(|_| s.sticker) { // only what can be seen counts
        let seen: Vec<[f32; 3]> = pixels.iter().zip(a).filter(|x| *x.1 > 0.5).map(|x| *x.0).collect();
        if !seen.is_empty() { let k = pixels.len(); pixels = (0..k).map(|i| seen[(i as f64 / k as f64 * seen.len() as f64) as usize]).collect() }
    }
    let light: Vec<f32> = pixels.par_iter().map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]).collect();
    let mean = light.iter().map(|x| *x as f64).sum::<f64>() as f32 / light.len() as f32;
    let spread = (light.iter().map(|x| ((x - mean) as f64).powi(2)).sum::<f64>() / light.len() as f64).sqrt() as f32;
    let mut rough: Vec<f32> = s.rough.iter().step_by(7).copied().collect();
    rough.sort_by(f32::total_cmp);
    let part = |q: f32| rough[((rough.len() - 1) as f32 * q) as usize];
    let (low, high) = s.height.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
    let metal = s.metal.par_iter().filter(|m| **m > 0.5).count() as f32 / s.metal.len() as f32;
    let between = s.metal.par_iter().filter(|m| (0.2..0.8).contains(*m)).count() as f32 / s.metal.len() as f32;
    let seams = seam(s);
    let seamless = seams.iter().all(|x| x.1 <= 1.15);

    let mut advice: Vec<String> = s.notes.clone();
    let mut say = |yes: bool, text: String| if yes { advice.push(text) };
    if s.sticker {
        let clear = s.alpha.as_ref().map_or(0.0, |a| a.iter().filter(|a| **a < 0.02).count() as f32 / a.len() as f32);
        say(!seamless, "The sticker is cut off at the edge of its picture. Let alpha reach 0 before the border, or make it fit the opposite side.".into());
        say(clear < 0.05, "Almost nothing of this sticker is see-through. Set out alpha to 0 around the shape.".into());
        say(clear > 0.97, "The sticker fills only a small part of its picture. Make it larger, so that no pixels are wasted.".into());
    }
    else { say(!seamless, "There is a visible seam at the tile edge. Use only u and v through functions that wrap (noise, cells, tiles...), whole numbers of repeats, and wrap(...) for distances.".into()) }
    if s.glow.is_none() && metal < 0.5 {
        say(mean < 0.10, format!("The colour is very dark (average brightness {:.0} %). Real materials are rarely below 15 %, and dark ones lose their detail in a game.", mean * 100.0));
    }
    say(mean > 0.94, "The colour is almost pure white, so it will look burnt out in the light. Real white surfaces are around #e8e6e1.".into());
    say(spread < 0.012 && !s.cartoon, "The colour is nearly the same everywhere. Add large soft patches and fine grain, tied to the height.".into());
    say(part(0.95) - part(0.05) < 0.03 && !s.cartoon, format!("The roughness is {:.2} almost everywhere. Letting it vary by 0.1 or more (dirt matte, worn parts shiny) is what makes light look real.", part(0.5)));
    say(high - low > 0.12 && !s.sticker, format!("The bumps are {:.0} % of the tile width high, which is a lot. Most materials stay below 6 %.", (high - low) * 100.0));
    say(!s.sticker && high > low && high - low < 0.0004 && part(0.5) > 0.4, "The bumps are too small to see. Most materials have a height range of 0.002 to 0.04.".into());
    say(between > 0.3, "Much of the surface is half metal. Metal should be close to 0 or 1; only thin transitions lie between.".into());
    // One odd spot shows as a grid when the tile repeats.
    let cells = 8;
    let mut blocks: Vec<(f32, usize)> = (0..cells * cells).map(|b| {
        let (x, y, k) = (b % cells * n / cells, b / cells * n / cells, n / cells);
        let sum: f32 = (y..y + k).step_by(2).map(|y| light[y * n + x..y * n + x + k].iter().sum::<f32>()).sum();
        (sum / (k * k.div_ceil(2)) as f32 - mean, b)
    }).collect();
    blocks.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
    let (worst, at) = blocks[0];
    say(!s.sticker && worst.abs() > 0.085 && worst.abs() > 4.0 * blocks[blocks.len() / 2].0.abs(), format!("One place, an eighth of the tile wide, is much {} than the rest (around u {:.2}, v {:.2}) and will show as a repeating grid. Look at it with the close-up, try another seed, or bring its shade closer to the others.", if worst < 0.0 { "darker" } else { "lighter" },
        (at % cells) as f32 / cells as f32 + 0.06, (at / cells) as f32 / cells as f32 + 0.06));
    let jitter = (0..n).into_par_iter().map(|y| (1..n).map(|x| (light[y * n + x] - light[y * n + x - 1]).abs()).sum::<f32>()).sum::<f32>() / (n * n) as f32;
    say(!s.sticker && jitter > 0.085, "The colour is very noisy from pixel to pixel, so it will flicker in a game. Use a lower gain or fewer octaves on the finest noise.".into());

    let (colors, contrast) = palette(&pixels);
    json!({
        "average_color": hex(average_color(s)), "main_colors": colors, "contrast": round(contrast, 3),
        "roughness_range": [round(part(0.05), 2), round(part(0.95), 2)], "metal_share": round(metal, 2), "height_scale": round(high - low, 5),
        "seamless": seamless, "edge_vs_worst_inside": seams.into_iter().map(|(k, v)| (k, json!(round(v, 2)))).collect::<Map<_, _>>(),
        "advice": advice,
    })
}

// -------------------------------------------------------------------- output

fn bytes(f: &[f32]) -> Vec<u8> {
    f.par_iter().map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect()
}

fn weave(planes: &[&[u8]]) -> Vec<u8> {
    let k = planes.len();
    let mut out = vec![0; planes[0].len() * k];
    out.par_chunks_mut(k * 4096).enumerate().for_each(|(b, chunk)| {
        for (i, px) in chunk.chunks_mut(k).enumerate() {
            for (c, plane) in planes.iter().enumerate() { px[c] = plane[b * 4096 + i] }
        }
    });
    out
}

fn png(n: usize, channels: usize, data: &[u8], deep: bool) -> Vec<u8> {
    let mut out = vec![];
    let mut e = png::Encoder::new(&mut out, n as u32, n as u32);
    e.set_color(match channels { 1 => png::ColorType::Grayscale, 3 => png::ColorType::Rgb, _ => png::ColorType::Rgba });
    e.set_depth(if deep { png::BitDepth::Sixteen } else { png::BitDepth::Eight });
    e.set_compression(png::Compression::Fast);
    e.set_filter(png::Filter::Adaptive);
    let mut w = e.write_header().unwrap();
    w.write_image_data(data).unwrap();
    w.finish().unwrap();
    out
}

pub fn jpeg(img: &RgbImage, quality: u8) -> Vec<u8> {
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(img).unwrap();
    out
}

/// For a chat, which takes pictures up to a certain size only.
pub(crate) fn postable(img: &RgbImage) -> Vec<u8> {
    [88, 80, 70, 58, 40].iter().map(|q| jpeg(img, *q)).find(|j| j.len() < 640_000).unwrap_or_else(|| jpeg(img, 25))
}

/// A picture to compare with, cut to a square.
pub fn reference(path: &str) -> Result<RgbImage, String> {
    let img = crate::photo::open(Path::new(path))?.into_rgb8();
    let side = img.width().min(img.height());
    let img = image::imageops::crop_imm(&img, (img.width() - side) / 2, (img.height() - side) / 2, side, side).to_image();
    Ok(image::imageops::resize(&img, 512, 512, image::imageops::FilterType::Triangle))
}

/// A quick look. Nothing is saved.
/// Middle and width of the close-up: "0.3, 0.7, 0.1" or [0.3, 0.7, 0.1].
pub fn read_close(v: &Value) -> Result<[f32; 3], String> {
    let list: Vec<f32> = match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect(),
        Value::String(s) => s.split([',', ' ']).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect(),
        _ => vec![],
    };
    match list[..] {
        [x, y, w] if (0.02..=1.0).contains(&w) && x.is_finite() && y.is_finite() => Ok([x, y, w]),
        _ => Err("the close-up needs three numbers: x and y of its middle, and its width from 0.02 to 1, all in tile widths".into()),
    }
}

pub const CLOSE: [f32; 3] = [0.5, 0.5, 0.4];

/// What a preview shows besides the texture itself.
pub struct Look {
    /// A picture to compare with.
    pub compare: Option<String>,
    pub close: [f32; 3],
    /// Floor or wall, and how wide one tile is. Nothing: what suits the material.
    pub stand: Option<Stand>,
    pub metres: f32,
    /// What to hold it against: a material of the library, words to search for, or "none".
    pub beside: Option<String>,
}

impl Default for Look {
    fn default() -> Look { Look { compare: None, close: CLOSE, stand: None, metres: scene::METRES, beside: None } }
}

impl Look {
    pub fn read(job: &Map<String, Value>) -> Result<Look, String> {
        let text = |k: &str| job.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        let given = |k: &str| job.get(k).filter(|v| !v.is_null());
        let metres = match given("tile_meters") {
            None => scene::METRES,
            Some(v) => match v { Value::Number(n) => n.as_f64(), Value::String(s) => s.trim().parse().ok(), _ => None }.filter(|x| (0.05..=50.0).contains(x))
                .ok_or_else(|| format!("tile_meters must be a number from 0.05 to 50, got {v}"))? as f32,
        };
        Ok(Look { compare: text("compare_with").map(str::to_string), close: given("close_up").map_or(Ok(CLOSE), read_close)?, stand: text("as").map(Stand::read).transpose()?, metres, beside: text("beside").map(str::to_string) })
    }
}

/// The finished material of the library that is most like this one. Only something new gets one, unless it is asked for.
pub fn example(r: &Recipe, wish: Option<&str>) -> Result<Option<Entry>, String> {
    let list: Vec<_> = crate::materials::built_in().iter().filter(|m| m.name != "from_photo" && (m.program.group == STICKERS) == r.sticker()).cloned().collect();
    let first = |words: &str| crate::materials::search(&list, words).into_iter().next();
    if let Some(wish) = wish {
        if ["none", "no"].contains(&wish.to_lowercase().as_str()) { return Ok(None) }
        let (name, look) = wish.split_once(':').map_or((wish, ""), |(a, b)| (a.trim(), b.trim()));
        if let Some(m) = list.iter().find(|m| m.name == name) {
            let k = if look.is_empty() { 0 } else { 1 + m.program.looks.iter().position(|l| l.0.eq_ignore_ascii_case(look)).ok_or_else(|| format!("{name} has no look called \"{look}\""))? };
            return Ok(Some((m.clone(), k)));
        }
        return first(wish).map(Some).ok_or_else(|| format!("nothing in the library is like \"{wish}\". Give the name of a material from list_materials, or \"none\""));
    }
    if r.material.built_in { return Ok(None) }
    const SMALL: [&str; 24] = ["a", "an", "and", "the", "of", "on", "in", "with", "for", "from", "to", "very", "new", "material", "texture", "my", "test", "between", "or", "its", "by", "at", "under", "over"];
    let (name, about) = (r.material.name.replace(['_', '-'], " "), &r.material.program.about);
    let words = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphabetic()).filter(|w| w.len() > 1 && !SMALL.contains(w)).map(str::to_string).collect::<Vec<_>>();
    // The words of the name count, then those of the description. Of what they find, the same group goes first.
    let mut points: Vec<(f32, Entry)> = vec![];
    for (list_of, weight) in [(words(&name), 2.0), (words(about), 1.0)] {
        for (at, w) in list_of.iter().enumerate() {
            for (rank, e) in crate::materials::search(&list, w).into_iter().take(12).enumerate() {
                let p = weight / (1.0 + rank as f32 * 0.25) / (1.0 + at as f32 * 0.1);
                match points.iter_mut().find(|x| Arc::ptr_eq(&x.1.0, &e.0)) { Some(x) => x.0 += p, None => points.push((p, e)) }
            }
        }
    }
    let group = &r.material.program.group;
    points.retain(|x| (x.1.0.program.group == "Cartoon") == (group == "Cartoon"));
    points.iter_mut().for_each(|x| if x.1.0.program.group == *group { x.0 *= 1.6 });
    points.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(points.into_iter().next().filter(|x| x.0 >= 0.8).map(|x| x.1))
}

fn title_of((m, k): &Entry) -> String { m.look_name(*k).map_or(m.name.clone(), |l| format!("{}: {l}", m.name)) }

pub fn preview(r: &Recipe, look: &Look) -> Result<(Vec<u8>, Value), String> {
    let close = look.close;
    let goal = look.compare.as_deref().map(reference).transpose()?;
    let like = example(r, look.beside.as_deref())?.filter(|_| !r.sticker());
    // A close look needs more pixels to look at.
    let s = r.make(if close[2] < 0.3 { 2048 } else { 1024 })?;
    let many = if r.tiles > 1 { Some(floor(r)?) } else { None };
    let stand = look.stand.unwrap_or_else(|| Stand::of(&r.material));
    let finished = like.as_ref().map(|e| Ok::<_, String>((title_of(e), Recipe { controls: e.0.entry(e.1)?, material: e.0.clone(), seed: 1, relief: 1.0, tiles: 1 }.make(1024)?))).transpose()?;
    let place = (!r.sticker()).then(|| Place { stand, metres: look.metres, example: finished.as_ref().map(|(n, s)| (n.as_str(), s)) });
    let (picture, mut checks) = rayon::join(|| postable(&preview::sheet(&s, r.in_use(&s).as_ref(), many.as_ref(), &r.title(), goal.as_ref(), close, place.as_ref())), || measure(&s));
    if many.is_some() && !tiles::varies(r) { checks["advice"].as_array_mut().unwrap().push(json!(SAME)) }
    if let Some(kind) = real::kind(&r.material) {
        let (facts, more) = real::compare(&s, kind);
        checks["compared_with_photos"] = facts;
        checks["advice"].as_array_mut().unwrap().extend(more.into_iter().map(Value::String));
    }
    let mut report = json!({"recipe": r.json(), "checks": checks});
    if let Some((name, _)) = &finished {
        report["example"] = json!({"material": name, "note": "This one is finished. Put yours next to it: which of the two would you use in a game, and why? Go on until yours holds up. read_material shows how it was done."});
    }
    if let Some(g) = goal {
        let px: Vec<[f32; 3]> = g.pixels().map(|p| p.0.map(|x| x as f32 / 255.0)).collect();
        let (colors, contrast) = palette(&px);
        let mean: [u8; 3] = std::array::from_fn(|k| (px.iter().map(|p| p[k]).sum::<f32>() / px.len() as f32 * 255.0).round() as u8);
        report["reference"] = json!({"average_color": hex(mean), "main_colors": colors, "contrast": round(contrast, 3),
            "note": "Bring main_colors and contrast in checks close to these. A photo also holds its own light and shadow, which a texture should not."});
    }
    Ok((picture, report))
}

pub const SAME: &str = "Every seed gives the same picture here, so more than one tile changes nothing.";

/// Several fitting tiles beside each other, four by four.
fn floor(r: &Recipe) -> Result<Surface, String> {
    let mut list = vec![];
    tiles::draw(r, 512, Live::default(), |_, s, _| { list.push(r.in_use(s).unwrap_or_else(|| s.small(512))); Ok(()) }).map_err(plain)?;
    Ok(tiles::floor(&list, 4))
}

fn plain(e: Oops) -> String { match e { Oops::Fault(f) => f.to_string(), Oops::Stopped => "stopped".into() } }

/// Single steps of the code, to find out which line does what.
pub fn inside(r: &Recipe, names: &[String]) -> Result<(Vec<u8>, Value), String> {
    if names.is_empty() || names.len() > 6 { return Err("name one to six steps to show".into()) }
    let all = r.material.look_inside(&r.controls, 512, r.seed, names, Live::default()).map_err(|e| if let Oops::Fault(f) = e { f.to_string() } else { "stopped".into() })?;
    let report: Map<String, Value> = names.iter().zip(&all).map(|(name, planes)| {
        let facts: Vec<Value> = planes.iter().map(|p| {
            let good: Vec<f32> = p.iter().copied().filter(|x| x.is_finite()).collect();
            let (lo, hi) = good.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
            let mean = good.iter().map(|x| *x as f64).sum::<f64>() as f32 / good.len().max(1) as f32;
            let mut v = json!({"lowest": round(lo, 5), "average": round(mean, 5), "highest": round(hi, 5)});
            if good.len() < p.len() { v["not_a_number"] = json!(p.len() - good.len()); }
            v
        }).collect();
        (name.clone(), if facts.len() == 1 { facts[0].clone() } else { json!({"r": facts[0], "g": facts[1], "b": facts[2]}) })
    }).collect();
    let list: Vec<_> = names.iter().cloned().zip(all).collect();
    Ok((postable(&preview::steps(&list, 512)), json!({"steps": report})))
}

/// A ball of every entry, `side` pixels wide, in the same order.
pub fn balls(list: &[Entry], side: usize) -> Result<Vec<RgbImage>, String> {
    list.par_iter().map(|(m, k)| Recipe { controls: m.entry(*k)?, material: m.clone(), seed: 1, relief: 1.0, tiles: 1 }.thumb(side)).collect()
}

/// Balls of many materials in one picture, a quick way to see what there is. Uses the ready-made pictures when there are many.
pub fn gallery(list: &[Entry], across: u32) -> Result<RgbImage, String> {
    let named = |pics: Vec<RgbImage>| list.iter().map(|(m, k)| m.look_name(*k).map_or(m.name.clone(), |l| format!("{}: {l}", m.name))).zip(pics).collect::<Vec<_>>();
    if list.len() <= 24 || list.iter().any(|(m, k)| in_sheet(m, *k).is_none()) {
        let side = if across > 6 { 180 } else { 240 };
        return Ok(preview::grid(&named(balls(list, side)?), across, side as u32));
    }
    let sheet = image::load_from_memory(SHEET).map_err(|e| e.to_string())?.into_rgb8();
    let cut = |i: usize| image::imageops::crop_imm(&sheet, (i % SHEET_ACROSS) as u32 * SHEET_SIDE, (i / SHEET_ACROSS) as u32 * SHEET_SIDE, SHEET_SIDE, SHEET_SIDE).to_image();
    Ok(preview::grid(&named(list.iter().map(|(m, k)| cut(in_sheet(m, *k).unwrap())).collect()), across, SHEET_SIDE))
}

/// Several versions in one picture.
pub fn versions(list: &[Recipe], look: &Look) -> Result<(Vec<u8>, Value), String> {
    let made = list.iter().enumerate().map(|(i, r)| Ok((format!("{}: {}", i + 1, r.title()).chars().take(if list.len() <= 4 { 105 } else { 70 }).collect(), r.make(512)?, r))).map(|x: Result<_, String>| x.map(|(name, s, r): (String, Surface, &Recipe)| { let shown = r.in_use(&s); (name, s, shown, (!r.sticker()).then(|| (look.stand.unwrap_or_else(|| Stand::of(&r.material)), look.metres))) })).collect::<Result<Vec<_>, String>>()?;
    let report: Vec<Value> = made.iter().zip(list).map(|((_, s, ..), r)| { let m = measure(s); json!({"recipe": r.json(), "average_color": m["average_color"], "seamless": m["seamless"], "advice": m["advice"]}) }).collect();
    Ok((postable(&preview::versions(&made)), json!({"versions": report})))
}

pub fn default_out() -> PathBuf {
    home().join("textures")
}

/// Where a texture of this name goes, and whether one is already there.
pub fn place(name: &str, out_dir: &Path) -> Result<(PathBuf, bool), String> { good_place(name, out_dir, &format!("{name}_recipe.json")) }

/// The same for anything that leaves a file called `mark` in its folder.
pub fn good_place(name: &str, out_dir: &Path, mark: &str) -> Result<(PathBuf, bool), String> {
    good_name(name)?;
    let folder = std::path::absolute(out_dir).map_err(|e| e.to_string())?.join(name);
    let ours = folder.join(mark).is_file();
    if !ours && folder.exists() && (!folder.is_dir() || std::fs::read_dir(&folder).map_err(|e| e.to_string())?.next().is_some()) {
        return Err(format!("{} already holds something this app did not make. Pick another name.", folder.display()));
    }
    Ok((folder, ours))
}

/// Write one tile into its folder: every map, and a .glb. Gives the names of the files by kind.
fn write(s: &Surface, open: &[f32], engine: &str, folder: &Path, name: &str, (low, high): (f32, f32)) -> std::io::Result<Map<String, Value>> {
    let n = s.n;
    let facing = s.normal.clone().unwrap_or_else(|| normals(&s.height, n));
    let half = |f: &[f32]| f.par_iter().map(|x| ((x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect::<Vec<u8>>();
    let [nx, ny, nz] = facing.each_ref().map(|f| half(f));
    let down: Vec<u8> = facing[1].par_iter().map(|y| ((0.5 - y * 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect();
    let (rough, metal, open) = (bytes(&s.rough), bytes(&s.metal), bytes(open));
    let tone = |p: &[Vec<f32>; 3]| p.each_ref().map(|f| f.par_iter().map(|x| (to_srgb(*x) * 255.0 + 0.5) as u8).collect::<Vec<u8>>());
    let [cr, cg, cb] = tone(&s.color);
    let alpha = s.alpha.as_ref().map(|a| bytes(a));
    let level: Vec<u8> = s.height.par_iter().flat_map_iter(|h| (((h.clamp(low, high) - low) as f64 / ((high - low) as f64).max(1e-9) * 65535.0 + 0.5) as u16).to_be_bytes()).collect();

    let color = match &alpha { Some(a) => weave(&[&cr, &cg, &cb, a]), None => weave(&[&cr, &cg, &cb]) };
    let kinds = if alpha.is_some() { 4 } else { 3 };
    let gl = weave(&[&nx, &ny, &nz]);
    let orm = weave(&[&open, &rough, &metal]);
    let mut maps: Vec<(&str, usize, Vec<u8>)> = vec![
        ("color", kinds, color),
        ("normal", 3, if engine == "unreal" { weave(&[&nx, &down, &nz]) } else { gl.clone() }),
        ("roughness", 1, rough.clone()),
        ("metallic", 1, metal.clone()),
        ("ao", 1, open.clone()),
        ("height", 1, level),
    ];
    if let Some(g) = &s.glow { let [a, b, c] = tone(g); maps.push(("glow", 3, weave(&[&a, &b, &c]))) }
    match engine {
        "unreal" | "godot" => maps.push(("orm", 3, orm.clone())),
        "unity" => { let shine: Vec<u8> = rough.iter().map(|x| 255 - x).collect(); maps.push(("mask", 4, weave(&[&metal, &open, &vec![0; n * n], &shine]))) }
        _ => {}
    }
    for old in ["orm", "mask", "glow"] { // a map that this version does not have
        let file = folder.join(format!("{name}_{old}.png"));
        if file.exists() && !maps.iter().any(|m| m.0 == old) { std::fs::remove_file(file)? }
    }
    let (saved, mesh) = rayon::join(
        || maps.par_iter().map(|(kind, channels, data)| {
            let file = format!("{name}_{kind}.png");
            std::fs::write(folder.join(&file), png(n, *channels, data, *kind == "height")).map(|_| (kind.to_string(), json!(file)))
        }).collect::<Result<Vec<_>, _>>(),
        || {
            let photo = |d: &[u8]| jpeg(&RgbImage::from_raw(n as u32, n as u32, d.to_vec()).unwrap(), 95);
            let mut pics = vec![
                if kinds == 4 { glb::Picture { label: "color", kind: "png", data: png(n, 4, &maps[0].2, false) } } else { glb::Picture { label: "color", kind: "jpeg", data: photo(&maps[0].2) } },
                glb::Picture { label: "normal", kind: "png", data: png(n, 3, &gl, false) },
                glb::Picture { label: "orm", kind: "jpeg", data: photo(&orm) },
            ];
            if let Some(g) = maps.iter().find(|m| m.0 == "glow") { pics.push(glb::Picture { label: "glow", kind: "jpeg", data: photo(&g.2) }) }
            glb::build(name, &pics, (kinds == 4).then_some(if s.sticker { "BLEND" } else { "MASK" }))
        },
    );
    let mut files = Map::from_iter(saved?);
    let file = format!("{name}.glb");
    std::fs::write(folder.join(&file), mesh)?;
    files.insert("material".into(), json!(file));
    Ok(files)
}

/// How a finished texture is shown in use.
fn usual(r: &Recipe) -> Option<Place<'static>> {
    (!r.sticker()).then(|| Place { stand: Stand::of(&r.material), metres: scene::METRES, example: None })
}

const KINDS: [&str; 9] = ["color", "normal", "roughness", "metallic", "ao", "height", "glow", "orm", "mask"];

/// Write the full set of maps to out_dir/name/. Returns the preview and a report.
pub fn export(r: &Recipe, n: usize, engine: &str, name: Option<&str>, out_dir: &Path) -> Result<(Vec<u8>, Value), String> {
    if !ENGINES.iter().any(|e| e.0 == engine) {
        return Err(format!("engine must be one of {}, got {engine}", ENGINES.map(|e| e.0).join(", ")));
    }
    let name = name.unwrap_or(&r.material.name);
    let (folder, _) = place(name, out_dir)?;
    let start = Instant::now();
    let fail = |e: std::io::Error| format!("{} could not be written: {e}", folder.display());
    let r = &Recipe { tiles: if r.tiles > 1 && !tiles::varies(r) { 1 } else { r.tiles }, ..r.clone() };

    let (mut files, mut more) = (Map::new(), vec![]);
    let (mut picture, mut checks, mut drawn, mut small) = (vec![], Value::Null, None, vec![]);
    let (mut wrong, mut shade) = (None, None::<Vec<f32>>);
    tiles::draw(r, n, Live::default(), |k, s, span| {
        drawn.get_or_insert_with(|| start.elapsed());
        if r.tiles > 1 { small.push(r.in_use(s).map_or_else(|| s.small(512), |s| s.small(512))) }
        let stem = if k == 0 { name.to_string() } else { format!("{name}_{}", k + 1) };
        let done = std::fs::create_dir_all(&folder).and_then(|_| if k == 0 && r.tiles == 1 {
            let (done, (p, c)) = rayon::join(|| write(s, &occlusion(&s.height, n), engine, &folder, &stem, span), || (jpeg(&preview::sheet(s, r.in_use(s).as_ref(), None, &r.title(), None, CLOSE, usual(r).as_ref()), 90), measure(s)));
            (picture, checks) = (p, c);
            done
        } else {
            if k == 0 { checks = measure(s) }
            let mut open = occlusion(&s.height, n);
            if !r.sticker() { match &shade { Some(first) => tiles::shade(first, &mut open, n), None => shade = Some(open.clone()) } }
            write(s, &open, engine, &folder, &stem, span)
        });
        match done {
            Ok(f) if k == 0 => files = f,
            Ok(f) => more.push(Value::Object(f)),
            Err(e) => { wrong = Some(fail(e)); return Err(Oops::Stopped) }
        }
        Ok(())
    }).map_err(|e| wrong.take().unwrap_or_else(|| match e { Oops::Fault(f) => format!("The material code of {} has a mistake. {f}", r.material.name), Oops::Stopped => "stopped".into() }))?;
    if r.tiles > 1 {
        let s = r.make(1024.min(n))?;
        picture = jpeg(&preview::sheet(&s, r.in_use(&s).as_ref(), Some(&tiles::floor(&small, 4)), &r.title(), None, CLOSE, usual(r).as_ref()), 90);
    }
    for k in r.tiles + 1..=tiles::MOST { // tiles that an earlier version had
        for file in KINDS.iter().map(|x| format!("{name}_{k}_{x}.png")).chain([format!("{name}_{k}.glb")]) {
            let file = folder.join(file);
            if file.is_file() { std::fs::remove_file(file).map_err(fail)? }
        }
    }
    let mut put = |kind: &str, file: String, data: &[u8]| std::fs::write(folder.join(&file), data).map(|_| { files.insert(kind.into(), json!(file)); });
    put("preview", format!("{name}_preview.jpg"), &picture).map_err(fail)?;
    let mut recipe = r.json();
    for (k, c, ..) in &r.material.program.controls {
        if *c == Control::Picture { // keep the picture next to what was made from it
            let source = PathBuf::from(r.controls[k].as_str().unwrap());
            let kept = folder.join(format!("{name}_source.{}", source.extension().unwrap_or_default().to_string_lossy().to_lowercase()));
            if source != kept { std::fs::copy(&source, &kept).map_err(fail)?; }
            recipe["controls"][k] = json!(kept.to_string_lossy());
            put("source", kept.file_name().unwrap().to_string_lossy().into_owned(), &std::fs::read(&kept).map_err(fail)?).map_err(fail)?;
        }
    }
    recipe.insert("size".into(), json!(n));
    recipe.insert("engine".into(), json!(engine));
    recipe.insert("version".into(), json!(VERSION));
    let brief = Value::Object(recipe.clone());
    if !r.material.built_in { recipe.insert("code".into(), json!(r.material.source)); } // so it still works if the material is changed or gone
    put("recipe", format!("{name}_recipe.json"), (serde_json::to_string_pretty(&recipe).unwrap() + "\n").as_bytes()).map_err(fail)?;
    let mut report = json!({
        "folder": folder.to_string_lossy(), "files": files, "recipe": brief, "checks": checks,
        "usage": {
            "color_space": "color (and glow) is sRGB; load every other map as non-color / linear data",
            "normals": if engine == "unreal" { "DirectX (green down)" } else { "OpenGL (green up)" },
            "material": "the .glb holds a 1 m square with the finished material; import it, or reuse its material",
            "displacement": "scale = height_scale x width of one tile in the scene",
        },
        "seconds": {"drawing": round(drawn.unwrap_or_default().as_secs_f32(), 2), "all": round(start.elapsed().as_secs_f32(), 2)},
    });
    if r.sticker() { report["usage"]["sticker"] = json!("a decal: the alpha of color says where it is. In Unreal use a material with the domain Deferred Decal, in Unity a Decal Projector, in Godot a Decal, in Roblox a SurfaceAppearance or Decal on a thin part") }
    if !more.is_empty() {
        report["more_tiles"] = json!(more);
        report["usage"]["tiles"] = json!(if r.sticker() { "every one is different; pick one at random each time" } else { "every tile has the same border, so they fit in any order and next to themselves; pick one at random for each square of the floor" });
    }
    Ok((picture, report))
}
