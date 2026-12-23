//! A texture as a player sees it: a large floor from eye height, or a long wall while walking past.
//!
//! A ball and a few tiles flatter a texture. What gives it away in a game, a pattern that repeats
//! all the way to the horizon or bumps that look like plastic in low sun, only shows here.

use crate::core::Surface;
use crate::graph::to_srgb;
use crate::materials::Material;
use crate::preview::{Maps, Studio, V3, cross, dot, each, lerp, outside, smooth, tonemap, unit};
use image::RgbImage;
use rayon::prelude::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stand { Floor, Wall }

/// How wide one tile is in the scene, in metres, unless somebody says otherwise.
pub const METRES: f32 = 2.0;
const EYE: f32 = 1.7;

impl Stand {
    pub fn read(name: &str) -> Result<Stand, String> {
        match name { "floor" => Ok(Stand::Floor), "wall" => Ok(Stand::Wall), _ => Err(format!("as must be floor or wall, got {name}")) }
    }

    /// Where a material usually is.
    pub fn of(m: &Material) -> Stand {
        const LIES: [&str; 26] = ["floor", "ground", "path", "road", "street", "pavement", "parquet", "sand", "soil", "dirt", "mud", "gravel", "grass", "lawn", "snow", "ice", "leaves", "straw", "petals", "lava", "water", "moon", "moss", "trail", "carpet", "terrain"];
        const STANDS: [&str; 6] = ["wall", "side", "roof", "cliff", "face", "shingles"];
        let name = m.name.to_lowercase();
        let has = |list: &[&str], t: &str| t.split(|c: char| !c.is_alphanumeric()).any(|w| list.contains(&w));
        let group = m.program.group.as_str();
        if has(&STANDS, &name) { Stand::Wall }
        else if group == "Ground" || group == "Tiles" || has(&LIES, &name) || !m.built_in && has(&LIES, &m.program.about.to_lowercase()) { Stand::Floor }
        else { Stand::Wall }
    }
}

/// The same texture at every distance, each half as fine as the one before.
pub struct Far(Vec<Maps>);

/// How a preview shows a texture in use, and what it is held against.
pub struct Place<'a> {
    pub stand: Stand,
    /// The width of one tile.
    pub metres: f32,
    /// A finished texture of the library to compare with.
    pub example: Option<(&'a str, &'a Surface)>,
}

impl Far {
    pub fn new(near: Maps) -> Far {
        let mut all = vec![near];
        while all.last().unwrap().side() > 4 { let next = all.last().unwrap().half(); all.push(next) }
        Far(all)
    }

    pub(crate) fn first(&self) -> &Maps { &self.0[0] }

    /// The right one for a pixel that covers this share of a tile. `facing` is 1 straight on, 0 along the surface.
    fn at(&self, share: f32, facing: f32, which: usize) -> &Maps {
        let across = share * self.0[0].side() as f32;
        let along = across / facing.max(0.02);
        let level = (across.max(along / 4.0) * 0.75).max(1.0).log2() + which as f32 * 0.25;
        &self.0[(level as usize).min(self.0.len() - 1)]
    }
}

struct Day { light: Studio, high: V3, low: V3, haze: V3 }

fn day(evening: bool, stand: Stand) -> Day {
    let floor = stand == Stand::Floor;
    if evening {
        // Low sun from the side: every bump shows, and so does everything that shines too much.
        let (high, low) = ([0.16, 0.24, 0.42], [0.95, 0.62, 0.38]);
        Day { light: outside(if floor { [-0.80, 0.27, -0.55] } else { [-0.30, 0.34, -0.90] }, [4.1, 2.55, 1.40], [0.15, 0.13, 0.115], [0.28, 0.31, 0.40], [0.10, 0.08, 0.07], [0.42, 0.40, 0.42]), high, low, haze: [0.62, 0.45, 0.33] }
    } else {
        let (high, low) = ([0.20, 0.36, 0.66], [0.62, 0.72, 0.82]);
        Day { light: outside(if floor { [-0.50, 0.78, -0.25] } else { [-0.62, 0.66, 0.42] }, [2.75, 2.62, 2.40], [0.20, 0.19, 0.18], [0.40, 0.45, 0.53], [0.17, 0.16, 0.15], [0.55, 0.63, 0.74]), high, low, haze: [0.60, 0.68, 0.76] }
    }
}

/// `metres` is the width of what `far` holds.
pub fn game(far: &Far, stand: Stand, metres: f32, evening: bool, w: usize, h: usize) -> RgbImage { stage(far, stand, metres, None, evening, w, h) }

/// The same, with a floor of its own in front of a wall.
pub fn stage(far: &Far, stand: Stand, metres: f32, ground: Option<(&Far, f32)>, evening: bool, w: usize, h: usize) -> RgbImage {
    let Day { light, high, low, haze } = day(evening, stand);
    // The camera looks along -z, a little down at a floor, or turned toward a wall on its right.
    let (ahead, wide) = match stand { Stand::Floor => (unit([0.0, -0.36, -1.0]), 0.88f32), Stand::Wall => (unit([0.95, -0.04, -1.0]), 0.88) };
    let right = unit(cross(ahead, [0.0, 1.0, 0.0]));
    let up = cross(right, ahead);
    let tall = wide * h as f32 / w as f32;
    let pixel = 2.0 * wide / w as f32;
    const WALL: f32 = 2.4; // how far away it is
    const TOP: f32 = 4.0;
    let sky = |d: V3| { let t = smooth(-0.02, 0.55, d[1]); each(|k| lerp(low[k], high[k], t)) };
    let one = |x: f32, y: f32, which: usize| -> V3 {
        let d = unit(each(|k| ahead[k] + right[k] * (x * 2.0 - 1.0) * wide + up[k] * (1.0 - y * 2.0) * tall));
        let back = sky(d);
        let to_ground = if d[1] < -1e-4 { EYE / -d[1] } else { f32::MAX };
        let (dist, u, v, t, n) = match stand {
            Stand::Floor => {
                if to_ground > 400.0 { return back }
                (to_ground, d[0] * to_ground, d[2] * to_ground, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
            }
            Stand::Wall => {
                let dist = if d[0] > 1e-4 { WALL / d[0] } else { f32::MAX };
                let high = EYE + d[1] * dist;
                if dist > 400.0 || high > TOP || dist > to_ground {
                    // Plain ground in front of the wall.
                    if to_ground > 400.0 { return back }
                    let fade = 1.0 - (-to_ground / 90.0).exp();
                    let near = smooth(0.0, 0.7, WALL - d[0] * to_ground); // darker at the foot of the wall
                    if let Some((floor, metres)) = ground {
                        let (n, t) = ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
                        let view = d.map(|x| -x);
                        let m = floor.at(pixel * to_ground / metres, dot(view, n), which);
                        let (c, _) = light.shade(m, d[0] * to_ground / metres, d[2] * to_ground / metres, t, cross(n, t), n, view);
                        return each(|k| lerp(c[k] * lerp(0.55, 1.0, near), haze[k], fade));
                    }
                    return each(|k| lerp([0.17, 0.165, 0.155][k] * (light_of(evening)[k]) * lerp(0.55, 1.0, near), haze[k], fade));
                }
                (dist, d[2] * dist, -high, [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0])
            }
        };
        let view = d.map(|x| -x);
        let m = far.at(pixel * dist / metres, dot(view, n), which);
        let (c, solid) = light.shade(m, u / metres, v / metres, t, cross(n, t), n, view);
        let fade = 1.0 - (-dist / 160.0).exp();
        each(|k| lerp(back[k], lerp(c[k], haze[k], fade), solid))
    };
    let rows: Vec<u8> = (0..w * h).into_par_iter().flat_map_iter(|i| {
        let mut sum = [0.0; 3];
        for (which, (dx, dy)) in [(0.375, 0.125), (0.875, 0.375), (0.125, 0.625), (0.625, 0.875)].into_iter().enumerate() {
            let c = tonemap(one(((i % w) as f32 + dx) / w as f32, ((i / w) as f32 + dy) / h as f32, which));
            (0..3).for_each(|k| sum[k] += c[k] * 0.25);
        }
        sum.map(|x| (to_srgb(x) * 255.0 + 0.5) as u8)
    }).collect();
    RgbImage::from_raw(w as u32, h as u32, rows).unwrap()
}

fn light_of(evening: bool) -> V3 { if evening { [0.95, 0.72, 0.56] } else { [1.05, 1.05, 1.05] } }
