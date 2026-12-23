//! What sets photos of real surfaces apart from calculated ones, in numbers.

use crate::core::{Surface, round};
use crate::fit::oklab;
use crate::materials::Material;
use crate::whole::blur;
use serde_json::{Value, json};

/// Everything is measured on a picture of this size.
pub const N: usize = 512;

fn mean(x: &[f32]) -> f32 { (x.iter().map(|v| *v as f64).sum::<f64>() / x.len() as f64) as f32 }
fn deviation(x: &[f32]) -> f32 { let m = mean(x); (x.iter().map(|v| ((v - m) as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt() as f32 }

fn alike(a: &[f32], b: &[f32]) -> f32 {
    let (ma, mb) = (mean(a), mean(b));
    let sum = a.iter().zip(b).map(|(x, y)| ((x - ma) * (y - mb)) as f64).sum::<f64>() / a.len() as f64;
    sum as f32 / (deviation(a) * deviation(b)).max(1e-9)
}

/// The picture taken apart by size: fine grain first, then twice as large each time.
fn bands(x: &[f32], n: usize) -> Vec<Vec<f32>> {
    let mut fine = x.to_vec();
    (0..7).map(|k| {
        let r = 0.8 * (1 << k) as f64 / n as f64;
        let soft = blur(&fine, n, r, r);
        let band = fine.iter().zip(&soft).map(|(a, b)| a - b).collect();
        fine = soft;
        band
    }).collect()
}

#[derive(Clone, Debug)]
pub struct Traits {
    /// How strong the lightness changes at each size, from 1 to 64 pixels of 512.
    pub light: [f32; 7],
    /// The same for the height, in thousandths of a tile.
    pub height: [f32; 7],
    /// How far the hue strays, apart from the lightness.
    pub hue: f32,
    /// Whether the detail comes in busy and calm places (high), or is the same all over (0).
    pub uneven: f32,
    /// Whether what lies high is also light: 1 always, 0 no connection.
    pub hollows: f32,
    pub rough: f32,
    /// Whether the roughness goes with the colour or the height at all.
    pub rough_with: f32,
    /// Few strong marks on a calm ground (high) or an even mix like noise (0).
    pub marks: f32,
}

pub fn traits(s: &Surface) -> Traits {
    let s = s.small(N);
    let n = s.n;
    let [l, a, b] = oklab(&s.color);
    let light = bands(&l, n);
    let height = bands(&s.height, n);
    let seven = |list: &[Vec<f32>], k: f32| std::array::from_fn(|i| deviation(&list[i]) * k);
    // Where is there much detail, and where little?
    let busy: Vec<f32> = (0..n * n).map(|i| light[0][i].powi(2) + light[1][i].powi(2) + light[2][i].powi(2)).collect();
    let around: Vec<f32> = blur(&busy, n, 0.045, 0.045).iter().map(|x| x.max(0.0).sqrt()).collect();
    let mid = |list: &[Vec<f32>]| -> Vec<f32> { (0..n * n).map(|i| list[1][i] + list[2][i] + list[3][i] + list[4][i]).collect() };
    let (lm, hm) = (mid(&light), mid(&height));
    let mut order: Vec<f32> = s.rough.iter().step_by(5).copied().collect();
    order.sort_by(f32::total_cmp);
    let part = |q: f32| order[((order.len() - 1) as f32 * q) as usize];
    let rm = mid(&bands(&s.rough, n));
    Traits {
        light: seven(&light, 1.0), height: seven(&height, 1000.0),
        hue: deviation(&a).hypot(deviation(&b)),
        uneven: deviation(&around) / mean(&around).max(1e-6),
        hollows: alike(&lm, &hm),
        rough: part(0.95) - part(0.05),
        rough_with: alike(&rm, &lm).abs().max(alike(&rm, &hm).abs()),
        marks: deviation(&lm) / mean(&lm.iter().map(|x| x.abs()).collect::<Vec<_>>()).max(1e-6) - 1.2533,
    }
}

/// Measured on 24 photo textures of ground and rock (Poly Haven and ambientCG, CC0): what they show, and
/// how strong the lightness changes in fine grain, middle and large shapes (in % of white), how far
/// the lightness goes with the height, how far the hue strays (in %), and the single strong marks.
const PHOTOS: [(&str, [f32; 6]); 24] = [
    ("sand", [1.39, 0.46, 0.14, 0.35, 0.40, 0.03]),
    ("soil", [6.63, 3.30, 2.13, -0.06, 1.60, 0.07]),
    ("rock", [2.57, 2.46, 1.01, 0.06, 1.40, 0.08]),
    ("rock", [3.55, 2.02, 1.15, 0.29, 1.00, 0.01]),
    ("rock", [2.91, 2.48, 1.42, 0.53, 0.50, 0.03]),
    ("leaves", [4.75, 3.79, 0.80, 0.20, 1.50, -0.02]),
    ("rock", [5.63, 3.97, 1.70, 0.01, 1.20, -0.03]),
    ("soil", [5.67, 2.90, 1.05, 0.33, 0.90, 0.07]),
    ("leaves", [4.92, 2.77, 1.63, 0.26, 1.80, 0.03]),
    ("moss leaves", [3.52, 1.49, 0.43, 0.08, 2.80, 0.07]),
    ("soil stones", [3.54, 1.75, 0.52, 0.37, 0.70, 0.04]),
    ("snow", [0.91, 1.08, 0.85, 0.02, 0.10, 0.63]),
    ("rock", [3.09, 2.89, 1.91, 0.06, 1.50, 0.00]),
    ("moss", [4.63, 2.18, 0.65, 0.61, 3.60, 0.03]),
    ("moss leaves", [4.89, 2.89, 1.40, 0.10, 2.30, 0.04]),
    ("rock", [3.94, 3.44, 1.50, 0.18, 2.40, 0.03]),
    ("rock", [4.29, 3.98, 3.46, -0.02, 2.50, 0.02]),
    ("rock", [2.08, 2.32, 1.93, 0.24, 1.70, 0.02]),
    ("stones", [3.01, 4.51, 2.57, 0.46, 1.20, -0.01]),
    ("rock", [2.09, 1.87, 1.33, 0.34, 0.90, 0.03]),
    ("stones soil", [5.07, 3.73, 2.76, 0.40, 1.30, 0.10]),
    ("soil stones", [1.85, 0.94, 0.40, 0.16, 0.70, 0.12]),
    ("soil", [3.00, 2.55, 1.68, 0.03, 0.40, 0.02]),
    ("rock", [3.61, 4.67, 4.98, 0.41, 0.60, 0.04]),
];

const KINDS: [(&str, &[&str]); 7] = [
    ("snow", &["snow", "frost", "snowy"]),
    ("sand", &["sand", "dune", "dunes", "beach", "desert", "sandy"]),
    ("leaves", &["leaf", "leaves", "litter", "needle", "needles", "straw", "hay", "twigs", "mulch"]),
    ("moss", &["moss", "mossy", "grass", "lawn", "lichen", "clover", "turf", "meadow"]),
    ("stones", &["gravel", "pebble", "pebbles", "cobble", "cobblestone", "scree", "rubble", "stones"]),
    ("soil", &["soil", "dirt", "earth", "mud", "clay", "ground", "forest", "trail", "path", "compost", "swamp", "ash"]),
    ("rock", &["rock", "rocks", "rocky", "cliff", "boulder", "granite", "basalt", "slate", "limestone", "sandstone", "strata", "mountain", "cave", "stone"]),
];

/// Which photos a material can be held against. Nothing for bark and what people make: there are no photos of that here.
pub fn kind(m: &Material) -> Option<&'static str> {
    let p = &m.program;
    let known = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphabetic()).find_map(|w| KINDS.iter().find(|k| k.1.contains(&w)).map(|k| k.0));
    const MADE: [&str; 26] = ["bark", "asphalt", "road", "pavement", "paving", "tiles", "tile", "brick", "bricks", "plaster", "concrete", "wood", "plank", "planks", "wall", "metal", "crystal", "crystals", "glass", "lava", "ice", "gem", "ore", "agate", "obsidian", "glow"];
    let name = m.name.replace(['_', '-'], " ");
    if !["Ground", "Rock", "Nature", "Wood", "Yours"].contains(&p.group.as_str()) || name.split(' ').any(|w| MADE.contains(&w.to_lowercase().as_str())) { return None }
    known(&name).or_else(|| if ["Ground", "Rock"].contains(&p.group.as_str()) { known(&p.about) } else { None })
}

/// How a texture differs from photos of the same kind of surface: the numbers, and what to do about it.
pub fn compare(s: &Surface, kind: &str) -> (Value, Vec<String>) {
    let t = traits(s);
    let sum = |list: &[f32]| list.iter().map(|x| (x * 100.0).powi(2)).sum::<f32>().sqrt();
    let own = [sum(&t.light[..2]), sum(&t.light[2..5]), sum(&t.light[5..]), t.hollows, t.hue * 100.0, t.marks];
    let like: Vec<&[f32; 6]> = PHOTOS.iter().filter(|p| p.0.split(' ').any(|k| k == kind)).map(|p| &p.1).collect();
    // Few photos say little about how far such surfaces can differ, so they get more room.
    let room = if like.len() < 3 { 1.7 } else { 1.2 };
    let span = |k: usize| like.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[k]), b.max(p[k])));
    let (fine, middle, large) = (span(0), span(1), span(2));
    let mut say = vec![];
    let of = |k: usize| if like.len() == 1 { format!("{:.1} against {:.1} in a photo of {kind}", own[k], span(k).0) } else { format!("{:.1} against {:.1} to {:.1} in photos of {kind}", own[k], span(k).0, span(k).1) };
    if own[0] < fine.0 / room { say.push(format!("Too smooth: the fine grain in the colour is {}. Give each part a grain of its own: multiply its colour by 1 + 0.3 * grain with grain = noise(\"grain\", 220, octaves = 3, gain = 0.9), and add about 0.0004 * grain to its height. One noise over everything looks like a film on top.", of(0))) }
    if own[0] > fine.1 * room { say.push(format!("Too noisy: the fine grain in the colour is {}. Make it weaker.", of(0))) }
    if own[1] < middle.0 / room { say.push(format!("The middle sizes are missing (stones, clumps, stains of 1 to 10 % of the tile): {}. Add shapes or patches 15 to 60 across.", of(1))) }
    if own[1] > middle.1 * room { say.push(format!("Shapes of 1 to 10 % of the tile are too strong in the colour: {}. Bring their shades closer together; let the height make them visible.", of(1))) }
    if own[2] < large.0 / room / 1.5 { say.push(format!("From far away it is one flat colour: large patches are {}. Add soft patches, noise 2 to 6 across.", of(2))) }
    if own[2] > large.1 * room { say.push(format!("Large patches are too strong and will show as a grid when it repeats: {}.", of(2))) }
    if own[3] > 0.78 { say.push(format!("The colour is nearly a copy of the height (they agree by {:.0} %, in photos by {:.0} to {:.0} %). Give the colour stains, patches and grain of its own.", own[3] * 100.0, span(3).0.max(0.0) * 100.0, span(3).1 * 100.0)) }
    if own[4] > span(4).1 * room * 1.3 { say.push(format!("Too colourful: the hue strays by {}. Real ones stay closer to one hue.", of(4))) }
    if own[5] > 0.22 && kind != "snow" { say.push("A few strong marks on an empty ground. In photos something small is going on everywhere: add faint detail between the marks.".into()) }
    let line = |k: usize| json!({"yours": round(own[k], 1), "photos": [round(span(k).0, 1), round(span(k).1, 1)]});
    let part = |k: usize| json!({"yours": round(own[k], 2), "photos": [round(span(k).0, 2), round(span(k).1, 2)]});
    (json!({
        "photos": format!("{} of {kind}", like.len()), "fine_grain": line(0), "middle_shapes": line(1), "large_patches": line(2), "color_follows_height": part(3), "hue": line(4),
        "verdict": match say.len() { 0 => "grain, patches and hue are in the range of photos. This says nothing about the shapes: look at the picture and judge whether they are those of the real thing", 1 => "one thing differs from real photos, see advice", _ => "differs from real photos, see advice" },
    }), say)
}
