//! Finds the settings of a material that bring it closest to a photo.
//!
//! The two are never compared pixel by pixel, since no stone lies in the same place twice. What is
//! compared is what the eye goes by: the mix of colours, how strong the pattern is at every size,
//! which way it runs, and whether it is made of thin lines or broad patches.

use crate::core::{self, Recipe, Surface, round};
use crate::graph::to_srgb;
use crate::lang::{Control, hex};
use crate::rng::Rng;
use crate::whole::{blur, normals};
use crate::preview;
use image::{RgbImage, imageops};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const N: usize = 256;

/// A texture as a camera above it would see it, lit from the upper left. Linear light.
fn lit(s: &Surface) -> [Vec<f32>; 3] {
    let own;
    let nor = match &s.normal { Some(n) => n, None => { own = normals(&s.height, s.n); &own } };
    let l = [-0.48f32, 0.48, 0.734];
    std::array::from_fn(|k| (0..s.color[k].len()).map(|i| {
        let d = (nor[0][i] * l[0] + nor[1][i] * l[1] + nor[2][i] * l[2]).max(0.0) / l[2];
        let glow = s.glow.as_ref().map_or(0.0, |g| g[k][i]);
        (s.color[k][i] * (0.42 + 0.58 * d) + glow).min(1.0)
    }).collect())
}

/// Lightness and two colour axes that match how different colours look to people (Oklab).
pub(crate) fn oklab(c: &[Vec<f32>; 3]) -> [Vec<f32>; 3] {
    let mut out = [vec![0.0; c[0].len()], vec![0.0; c[0].len()], vec![0.0; c[0].len()]];
    for i in 0..c[0].len() {
        let (r, g, b) = (c[0][i], c[1][i], c[2][i]);
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        out[0][i] = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
        out[1][i] = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        out[2][i] = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    }
    out
}

fn deviation(x: &[f32]) -> f32 {
    let mean = x.iter().sum::<f32>() / x.len() as f32;
    (x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / x.len() as f32).sqrt()
}

/// The look of a picture as a list of numbers, already weighed against each other.
fn look(c: &[Vec<f32>; 3]) -> Vec<f32> {
    let n = (c[0].len() as f64).sqrt() as usize;
    let lab = oklab(c);
    let mut out = vec![];
    // The mix of colours, seen from seven sides.
    for (l, a, b) in [(1.0, 0.0, 0.0), (0.0, 2.2, 0.0), (0.0, 0.0, 2.2), (0.5, 1.5, 0.0), (0.5, -1.5, 0.0), (0.5, 0.0, 1.5), (0.5, 0.0, -1.5)] {
        let mut line: Vec<f32> = (0..n * n).step_by(5).map(|i| l * lab[0][i] + a * lab[1][i] + b * lab[2][i]).collect();
        line.sort_by(f32::total_cmp);
        out.extend((0..16).map(|q| line[(line.len() - 1) * (2 * q + 1) / 32] / 16.0));
    }
    // How strong the pattern is at each size, in lightness and in colour.
    for (plane, weight, steps) in [(0, 1.6, 6), (1, 1.6, 4), (2, 1.6, 4)] {
        let mut fine = lab[plane].clone();
        for k in 0..steps {
            let radius = 0.9 * (1 << k) as f64 / n as f64;
            let soft = blur(&fine, n, radius, radius);
            let band: Vec<f32> = fine.iter().zip(&soft).map(|(a, b)| a - b).collect();
            let strong = deviation(&band);
            out.push(strong * weight);
            if plane == 0 {
                // Lines or patches, light spots or dark ones, and the direction it runs.
                let some = band.iter().map(|x| x.abs()).sum::<f32>() / band.len() as f32;
                out.push(0.10 * some / strong.max(1e-5) * (strong * 60.0).min(1.0));
                let lean = band.iter().map(|x| x.powi(3)).sum::<f32>() / band.len() as f32 / strong.max(1e-5).powi(3);
                out.push(0.012 * lean.clamp(-3.0, 3.0) * (strong * 60.0).min(1.0));
                let (mut across, mut down) = (1e-9, 1e-9);
                for y in 0..n - 1 { for x in 0..n - 1 {
                    let here = soft[y * n + x];
                    across += (soft[y * n + x + 1] - here).powi(2);
                    down += (soft[(y + 1) * n + x] - here).powi(2);
                } }
                out.push(0.022 * (across / down).ln().clamp(-3.0, 3.0));
            }
            fine = soft;
        }
    }
    out
}

fn far(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum()
}

fn planes(img: &RgbImage) -> [Vec<f32>; 3] {
    std::array::from_fn(|k| img.pixels().map(|p| crate::graph::to_linear(p.0[k] as f32 / 255.0)).collect())
}

fn picture(c: &[Vec<f32>; 3]) -> RgbImage {
    let n = (c[0].len() as f64).sqrt() as u32;
    RgbImage::from_fn(n, n, |x, y| image::Rgb(std::array::from_fn(|k| (to_srgb(c[k][(y * n + x) as usize]) * 255.0 + 0.5) as u8)))
}

fn write_hex(c: [f64; 3]) -> String {
    let c = c.map(|x| (to_srgb(x.clamp(0.0, 1.0) as f32) * 255.0).round() as u8);
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

struct Search {
    r: Rng,
    /// How far each try strays from the best so far.
    step: f64,
}

impl Search {
    fn pick(&mut self, n: usize) -> usize { ((self.r.next() * n as f64) as usize).min(n - 1) }

    /// The recipe with a few settings changed.
    fn stray(&mut self, from: &Recipe, frozen: &[String]) -> Recipe {
        let mut out = from.clone();
        let m = from.material.clone();
        let list: Vec<_> = m.program.controls.iter().filter(|c| c.1 != Control::Picture && !frozen.contains(&c.0)).collect();
        for _ in 0..1 + self.pick(3) {
            let at = self.pick(list.len() + 1);
            if at == list.len() {
                out.relief = (from.relief as f64 * (self.r.gauss() * self.step).exp()).clamp(0.2, 3.0) as f32;
                continue;
            }
            let (name, control, ..) = list[at];
            let old = &from.controls[name];
            let shift = self.r.gauss() * self.step;
            let new = match control {
                Control::Dial { .. } => json!(((old.as_f64().unwrap() + shift * 0.8).clamp(0.0, 1.0) * 1000.0).round() / 1000.0),
                Control::Count { lo, hi, .. } => {
                    let x = old.as_f64().unwrap();
                    let new = ((x.max(1.0) * (shift * 0.9).exp()).round()).clamp(*lo as f64, *hi as f64);
                    let new = if new == x { x + if shift > 0.0 { 1.0 } else { -1.0 } } else { new };
                    json!(new.clamp(*lo as f64, *hi as f64) as i64)
                }
                Control::Color { .. } => {
                    let c = hex(old.as_str().unwrap()).unwrap();
                    let value = (shift * 0.8).exp();
                    json!(write_hex(c.map(|x| (x + 0.002) * value * (self.r.gauss() * self.step * 0.5).exp())))
                }
                Control::Choice { options } => if self.r.next() < 0.35 { json!(options[self.pick(options.len())]) } else { continue },
                Control::Picture => continue,
            };
            if let Ok(v) = control.read(name, &new) { out.controls.insert(name.clone(), v); }
        }
        out
    }
}

/// Search for `seconds`. Settings named in `frozen` stay as they are. `told` hears how far it is,
/// and ends the search when it answers false.
pub fn fit(start: &Recipe, photo: &RgbImage, seconds: f64, frozen: &[String], told: impl Fn(f32) -> bool) -> Result<(Recipe, f32, f32, usize), String> {
    let goal_planes = planes(&imageops::resize(photo, N as u32, N as u32, imageops::FilterType::Triangle));
    let goal = look(&goal_planes);
    let mean = |c: &[Vec<f32>; 3]| -> [f64; 3] { std::array::from_fn(|k| c[k].iter().map(|x| *x as f64).sum::<f64>() / c[k].len() as f64) };
    let goal_mean = mean(&goal_planes);
    let begin = Instant::now();
    let limit = Duration::from_secs_f64(seconds);
    let score = |r: &Recipe| -> Option<(f32, [f64; 3])> {
        let s = r.make(N).ok()?;
        let c = lit(&s);
        Some((far(&look(&c), &goal), mean(&c)))
    };
    // A straight correction: multiply the colours by what is missing.
    let recolour = |r: &Recipe, now: [f64; 3], all: bool| {
        let mut out = r.clone();
        for (name, ..) in r.material.program.controls.iter().filter(|c| matches!(c.1, Control::Color { .. }) && !frozen.contains(&c.0)).take(if all { 9 } else { 1 }) {
            let c = hex(r.controls[name].as_str().unwrap()).unwrap();
            out.controls.insert(name.clone(), json!(write_hex(std::array::from_fn(|k| (c[k] + 0.001) * (goal_mean[k] / now[k].max(1e-4)).clamp(0.05, 20.0)))));
        }
        out
    };
    let (first, first_mean) = score(start).ok_or("the material could not be drawn with these settings")?;
    let mut tries = vec![recolour(start, first_mean, false), recolour(start, first_mean, true)];
    for l in &start.material.program.looks {
        let mut r = start.clone();
        if let Ok(v) = r.material.resolve(&r.material.look(&l.0).unwrap()) {
            r.controls = v;
            for f in frozen { if let Some(v) = start.controls.get(f) { r.controls.insert(f.clone(), v.clone()); } }
            tries.push(r);
        }
    }
    for (name, c, ..) in start.material.program.controls.iter().filter(|c| !frozen.contains(&c.0)) {
        let values: Vec<Value> = match c { // a first look over the whole range, since small steps would miss far sizes
            Control::Count { lo, hi, .. } => (0..7).map(|i| json!(((*lo).max(1) as f64 * (*hi as f64 / (*lo).max(1) as f64).powf(i as f64 / 6.0)).round() as i64)).collect(),
            Control::Choice { options } => options.iter().map(|o| json!(o)).collect(),
            _ => continue,
        };
        for v in values {
            let mut r = tries[0].clone();
            if let Ok(v) = c.read(name, &v) { r.controls.insert(name.clone(), v); tries.push(r) }
        }
    }
    let (mut best, mut best_score, mut best_mean, mut count) = (start.clone(), first, first_mean, 1);
    let mut search = Search { r: Rng::new(start.seed, "fit"), step: 0.35 };
    let mut fixes = 0;
    while begin.elapsed() < limit && search.step > 0.012 {
        let scores: Vec<Option<(f32, [f64; 3])>> = tries.par_iter().map(|r| if begin.elapsed() < limit { score(r) } else { None }).collect();
        count += scores.iter().flatten().count();
        let winner = scores.iter().enumerate().filter_map(|(i, s)| s.map(|s| (s, i))).min_by(|a, b| a.0.0.total_cmp(&b.0.0));
        match winner {
            Some(((score, m), i)) if score < best_score => {
                (best, best_score, best_mean) = (tries[i].clone(), score, m);
                search.step = (search.step * 1.12).min(0.5);
            }
            _ => search.step *= 0.90,
        }
        if !told((begin.elapsed().as_secs_f64() / seconds) as f32) { break }
        tries = (0..8).map(|_| search.stray(&best, frozen)).collect();
        fixes += 1;
        if fixes % 4 == 1 { // colours drift when other settings change
            tries[0] = recolour(&best, best_mean, false);
            tries[1] = recolour(&best, best_mean, true);
        }
    }
    Ok((best, first, best_score, count))
}

/// 100 is the same look; two photos of the same kind of surface reach about 80.
pub fn percent(score: f32) -> f64 {
    round(100.0 * (-1.35 * score).exp(), 0)
}

/// For the AI connector: search, then show photo and result side by side.
pub fn matched(start: &Recipe, path: &str, seconds: f64, frozen: &[String]) -> Result<(Recipe, Vec<u8>, Value), String> {
    let photo = core::reference(path)?;
    let (r, before, after, tries) = fit(start, &photo, seconds, frozen, |_| true)?;
    let (old, new) = (start.make(512)?, r.make(512)?);
    let panels = [
        ("the photo".to_string(), photo),
        (format!("matched, {} % alike", percent(after)), picture(&lit(&new))),
        (format!("before, {} % alike", percent(before)), picture(&lit(&old))),
        ("matched, on a ball".to_string(), preview::thumb(&new, 512)),
    ];
    let jpeg = core::postable(&preview::row(&panels));
    let report = json!({
        "recipe": r.json(), "alike_before": percent(before), "alike_now": percent(after), "tries": tries,
        "note": "The panels show the tile straight from above. The search knows colours, contrast, size and direction of the pattern, but not what things are: judge the picture yourself. \
If the kind of pattern differs, choose another material or change the code, then match again. Pass this recipe to preview_texture, save_material or make_texture.",
    });
    Ok((r, jpeg, report))
}
