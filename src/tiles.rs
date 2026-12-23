//! Several tiles of one material that fit together in any order. They all have the border of the
//! first one, and something else inside, so that a large floor does not repeat visibly.
//!
//! Between border and inside runs a cut. It is not a straight frame: it takes the way on which both
//! pictures differ least, along the joints of a wall or the gaps between stones.

use crate::core::{Recipe, Surface};
use crate::graph::{Live, to_srgb};
use crate::preview::shrink;
use crate::run::Oops;
use crate::whole::blur;
use rayon::prelude::*;

pub const MOST: usize = 9;

/// The cut is found on a picture of this size, so that every resolution has the same one.
const N: usize = 256;
/// Where the cut may run, measured from the middle. The border is at 0.5.
const NEAR: f32 = 0.10;
const FAR: f32 = 0.494;
/// From here on there is little room up to the border. Only a joint is worth going there, such as
/// in a wall of large stones, whose only one in a row lies on the border itself.
const TIGHT: f32 = 0.462;
const STEPS: usize = 1024;
const LEVELS: usize = 96;
/// How much a cut near the border is worth: the more is new inside, the less repeats.
const PULL: f32 = 0.055;
/// What it costs to leave the joints and cut through something.
const WHOLE: f32 = 0.06;
/// Large patches of light and dark go over into each other this softly.
const WIDE: f32 = 0.036;

/// Colour in the eyes' scale, roughness and height, all small.
struct Small { planes: Vec<Vec<f32>> }

impl Small {
    fn new(s: &Surface) -> Small {
        let mut planes: Vec<Vec<f32>> = s.color.iter().map(|p| shrink(p, s.n, N).iter().map(|x| to_srgb(*x)).collect()).collect();
        planes.push(shrink(&s.rough, s.n, N).iter().map(|x| x * 0.5).collect());
        let h = shrink(&s.height, s.n, N);
        let mean = h.iter().sum::<f32>() / h.len() as f32;
        let spread = (h.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / h.len() as f32).sqrt();
        planes.push(h.iter().map(|x| x * 0.14 / spread.max(2e-4)).collect());
        if let Some(a) = &s.alpha { planes.push(shrink(a, s.n, N)) }
        Small { planes }
    }
}

/// How far out the cut is, all the way around, how much both sides differ along it, and what it costs.
struct Cut { out: Vec<f32>, off: f32, cost: f32 }

/// Where a way around a square of size 1 is after `t` of it.
fn around(t: f32) -> [f32; 2] {
    let (side, x) = (((t * 4.0).floor() as i32).rem_euclid(4), (t * 4.0).fract() * 2.0 - 1.0);
    match side { 0 => [x, -1.0], 1 => [1.0, x], 2 => [-x, 1.0], _ => [-1.0, -x] }
}

/// The other way: which part of the way belongs to a place, and how far out it is.
fn part(x: f32, y: f32) -> (f32, f32) {
    let m = x.abs().max(y.abs()).max(1e-9);
    let (a, b) = (x / m, y / m);
    let t = if b <= -1.0 { (a + 1.0) / 8.0 } else if a >= 1.0 { 0.25 + (b + 1.0) / 8.0 } else if b >= 1.0 { 0.5 + (1.0 - a) / 8.0 } else { 0.75 + (1.0 - b) / 8.0 };
    (t, m)
}

fn cut(a: &Small, b: &Small) -> Cut {
    let off: Vec<f32> = (0..N * N).map(|i| a.planes.iter().zip(&b.planes).map(|(a, b)| (a[i] - b[i]).abs()).sum()).collect();
    // A cut hides in a groove that one of them has anyway, or where there is an edge.
    let groove = |s: &Small| { let h = &s.planes[4]; let mean = blur(h, N, 0.045, 0.045); h.iter().zip(&mean).map(|(h, m)| ((m - h) * 4.0).clamp(0.0, 1.0)).collect::<Vec<f32>>() };
    let edge = |s: &Small| -> Vec<f32> { (0..N * N).map(|i| { let (x, y) = (i % N, i / N); s.planes[..3].iter().map(|p| (p[y * N + (x + 1) % N] - p[y * N + (x + N - 1) % N]).abs() + (p[(y + 1) % N * N + x] - p[(y + N - 1) % N * N + x]).abs()).sum::<f32>() }).collect() };
    let ((ga, gb), (ea, eb)) = ((groove(a), groove(b)), (edge(a), edge(b)));
    // And it does not go through the middle of a stone, even if both stones look much alike.
    let top: Vec<f32> = ga.iter().zip(&gb).map(|(a, b)| 1.0 - a.max(*b)).collect();
    let off: Vec<f32> = (0..N * N).map(|i| off[i] * (0.15 + 0.85 * top[i]) / (1.0 + 1.5 * ea[i].max(eb[i]))).collect();
    // Large patches cannot go over softly close to the border.
    let patch: Vec<Vec<f32>> = a.planes.iter().zip(&b.planes).map(|(a, b)| blur(&a.iter().zip(b).map(|(a, b)| a - b).collect::<Vec<_>>(), N, WIDE as f64 * 0.7, WIDE as f64 * 0.7)).collect();
    let far = |k: usize| NEAR + (FAR - NEAR) * k as f32 / (LEVELS - 1) as f32;
    let place = |s: usize, k: usize| {
        let at = |v: f32| (((0.5 + v * far(k)) * N as f32) as usize).min(N - 1);
        let [x, y] = around((s as f32 + 0.5) / STEPS as f32);
        at(y) * N + at(x)
    };
    let cost: Vec<[f32; LEVELS]> = (0..STEPS).map(|s| std::array::from_fn(|k| {
        let i = place(s, k);
        let tight = ((far(k) - TIGHT) / (0.5 - TIGHT)).max(0.0);
        off[i] + top[i] * (WHOLE + tight * (0.01 + 0.15 * patch.iter().map(|p| p[i].abs()).sum::<f32>()))
    })).collect();
    // The cheapest way around that ends where it began, for every place to begin.
    let (cost, best) = (0..LEVELS).into_par_iter().step_by(2).map(|start| {
        let mut sum = [f32::INFINITY; LEVELS];
        sum[start] = cost[0][start];
        // Where on the step before each way came from. It may run any distance outward or inward on
        // one step, and pays for every place that it passes.
        let mut from = vec![[0u8; LEVELS]; STEPS];
        for s in 1..STEPS {
            let step: [f32; LEVELS] = std::array::from_fn(|k| cost[s][k] + 0.012 + PULL * ((TIGHT - far(k)) / (TIGHT - NEAR)).max(0.0));
            let mut came: [u8; LEVELS] = std::array::from_fn(|k| k as u8);
            for k in 0..LEVELS { sum[k] += step[k] }
            for k in 1..LEVELS { let c = sum[k - 1] + step[k] * 0.9; if c < sum[k] { (sum[k], came[k]) = (c, came[k - 1]) } }
            for k in (0..LEVELS - 1).rev() { let c = sum[k + 1] + step[k] * 0.9; if c < sum[k] { (sum[k], came[k]) = (c, came[k + 1]) } }
            from[s] = came;
        }
        let mut way = vec![start; STEPS];
        for s in (1..STEPS).rev() { way[s - 1] = from[s][way[s]] as usize }
        (sum[start], way)
    }).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    let off = best.iter().enumerate().map(|(s, k)| off[place(s, *k)]).sum::<f32>() / STEPS as f32;
    Cut { out: best.iter().map(|k| far(*k)).collect(), off, cost }
}

impl Cut {
    /// How far a place lies inside of the cut, and how much room the cut has up to the border there.
    fn inside(&self, u: f32, v: f32) -> (f32, f32) {
        let (t, m) = part(u - 0.5, v - 0.5);
        let x = t * STEPS as f32 - 0.5;
        let k = x.floor();
        let at = |k: f32| self.out[(k as i64).rem_euclid(STEPS as i64) as usize];
        let out = at(k) + (at(k + 1.0) - at(k)) * (x - k);
        (out - m, 0.5 - out)
    }
}

fn smooth(w: f32, x: f32) -> f32 { let t = (x / w * 0.5 + 0.5).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

/// Read a small picture between its pixels.
fn soft(p: &[f32], u: f32, v: f32) -> f32 {
    let (x, y) = (u * N as f32 - 0.5, v * N as f32 - 0.5);
    let (i, j) = (x.floor(), y.floor());
    let (a, b) = (x - i, y - j);
    let at = |i: f32, j: f32| p[(j as i64).rem_euclid(N as i64) as usize * N + (i as i64).rem_euclid(N as i64) as usize];
    (at(i, j) * (1.0 - a) + at(i + 1.0, j) * a) * (1.0 - b) + (at(i, j + 1.0) * (1.0 - a) + at(i + 1.0, j + 1.0) * a) * b
}

/// The border of `a` with the inside of `b`.
fn join(a: &Surface, mut b: Surface, c: &Cut) -> Surface {
    let n = a.n;
    let size = n as f32;
    let place = |i: usize| (((i % n) as f32 + 0.5) / size, ((i / n) as f32 + 0.5) / size);
    // The outermost pixels are always those of the first tile.
    let rim = |u: f32, v: f32| ((0.5 - (u - 0.5).abs().max((v - 0.5).abs()) - 2.0 / size) / 0.004).clamp(0.0, 1.0);
    let (low, high) = a.height.par_iter().map(|h| (*h, *h)).reduce(|| (f32::MAX, f32::MIN), |x, y| (x.0.min(y.0), x.1.max(y.1)));
    // What lies deeper wins, so the cut ends in a joint and not beside it.
    let sharp: Vec<f32> = (0..n * n).into_par_iter().map(|i| {
        let (u, v) = place(i);
        let lift = ((a.height[i] - b.height[i]) / (high - low).max(1e-4)).clamp(-1.0, 1.0) * 0.008;
        smooth(0.004f32.max(1.5 / size), c.inside(u, v).0 + lift) * rim(u, v)
    }).collect();
    // Where both differ along the cut, large patches of light and dark go over softly. Where they
    // are alike, as in the joints of a wall, that would only smear the bricks.
    let even = ((c.off - 0.05) / 0.12).clamp(0.0, 1.0);
    let lows = |x: &[f32], y: &[f32]| -> Option<Vec<f32>> {
        if even == 0.0 { return None }
        let (x, y) = (shrink(x, n, N), shrink(y, n, N));
        Some(blur(&x.iter().zip(&y).map(|(a, b)| a - b).collect::<Vec<_>>(), N, WIDE as f64, WIDE as f64))
    };
    let mix = |a: &[f32], b: &mut [f32], level: bool, least: f32| {
        let low = if level { lows(a, b) } else { None };
        b.par_iter_mut().enumerate().for_each(|(i, b)| {
            let m = sharp[i];
            let mut x = a[i] * (1.0 - m) + *b * m;
            if let Some(l) = &low {
                let (u, v) = place(i);
                let (inside, room) = c.inside(u, v);
                x += soft(l, u, v) * (m - smooth(WIDE.min(room), inside) * rim(u, v)) * even;
            }
            *b = x.max(least);
        });
    };
    for k in 0..3 { mix(&a.color[k], &mut b.color[k], true, 0.0) }
    mix(&a.rough, &mut b.rough, true, 0.0);
    mix(&a.metal, &mut b.metal, false, 0.0);
    mix(&a.height, &mut b.height, true, f32::MIN);
    if let (Some(x), Some(y)) = (&a.normal, &mut b.normal) {
        for k in 0..3 { mix(&x[k], &mut y[k], false, -1.0) }
        let [p, q, r] = y;
        p.par_iter_mut().zip(q.par_iter_mut()).zip(r.par_iter_mut()).for_each(|((x, y), z)| { let l = (*x * *x + *y * *y + *z * *z).sqrt().max(1e-6); *x /= l; *y /= l; *z /= l; });
    } else { b.normal = None }
    if let (Some(x), Some(y)) = (&a.glow, &mut b.glow) { for k in 0..3 { mix(&x[k], &mut y[k], false, 0.0) } }
    if let (Some(x), Some(y)) = (&a.alpha, &mut b.alpha) { mix(x, y, false, 0.0) }
    b
}

/// The shade in the hollows comes from everything around, also from beyond the border. There it goes
/// over into that of the first tile, so that no edge shows.
pub fn shade(first: &[f32], own: &mut [f32], n: usize) {
    own.par_iter_mut().enumerate().for_each(|(i, x)| {
        let (u, v) = (((i % n) as f32 + 0.5) / n as f32, ((i / n) as f32 + 0.5) / n as f32);
        let near = 0.5 - (u - 0.5).abs().max((v - 0.5).abs()) - 0.5 / n as f32;
        *x = first[i] + (*x - first[i]) * smooth(0.02, near - 0.02);
    });
}

/// Draw the tiles of a recipe and hand over one after the other, with the lowest and highest point
/// of all of them. The first one is the texture as it always is. Stickers have no border to share:
/// each is simply another one.
pub fn draw(r: &Recipe, n: usize, live: Live, mut each: impl FnMut(usize, &Surface, (f32, f32)) -> Result<(), Oops>) -> Result<(), Oops> {
    let ends = |s: &Surface| s.height.par_iter().map(|h| (*h, *h)).reduce(|| (f32::MAX, f32::MIN), |x, y| (x.0.min(y.0), x.1.max(y.1)));
    let first = r.draw(n, live)?;
    let mut span = ends(&first);
    let count = r.tiles.min(MOST);
    if count < 2 { return each(0, &first, span) }
    let other = |k: usize, t: usize| r.seed.wrapping_add((k * 7 + t * 101 + 13) as u32);
    let mut more = |s: &Surface| { let (a, b) = ends(s); let room = 0.04 * (b - a); span = (span.0.min(a - room), span.1.max(b + room)) };
    // Small drawings first: they say which arrangement fits and where to cut, the same at every
    // size, and how high the highest stone is.
    let small = if r.sticker() || n == N { Small::new(&first) } else { Small::new(&r.draw(N, live)?) };
    let mut seeds = vec![];
    for k in 1..count {
        if r.sticker() {
            seeds.push((other(k, 0), None));
            more(&Recipe { seed: other(k, 0), ..r.clone() }.draw(N, live)?);
            continue;
        }
        let mut best: Option<(u32, Cut, Surface)> = None;
        for seed in (0..8).map(|t| other(k, t)) {
            let s = Recipe { seed, ..r.clone() }.draw(N, live)?;
            let c = cut(&small, &Small::new(&s));
            if best.as_ref().is_none_or(|b| c.cost < b.1.cost) { best = Some((seed, c, s)) }
        }
        let (seed, c, s) = best.unwrap();
        seeds.push((seed, Some(c)));
        more(&s);
    }
    each(0, &first, span)?;
    for (k, (seed, c)) in seeds.into_iter().enumerate() {
        let s = Recipe { seed, ..r.clone() }.draw(n, live)?;
        let s = match c { Some(c) => join(&first, s, &c), None => s };
        each(k + 1, &s, span)?;
    }
    Ok(())
}

/// Can this texture have more than one tile? Without chance in it, all would look the same.
pub fn varies(r: &Recipe) -> bool {
    let one = |seed: u32| Recipe { seed, ..r.clone() }.make(64);
    let (Ok(a), Ok(b)) = (one(r.seed), one(r.seed.wrapping_add(20))) else { return true };
    let off = |a: &[f32], b: &[f32], most: f32| a.iter().zip(b).any(|(a, b)| (a - b).abs() > most);
    a.color.iter().zip(&b.color).any(|(a, b)| off(a, b, 0.004)) || off(&a.height, &b.height, 1e-5) || off(&a.rough, &b.rough, 0.004)
        || matches!((&a.alpha, &b.alpha), (Some(a), Some(b)) if off(a, b, 0.004))
}

/// Which tile lies where in a square of `across` by `across`: no tile beside itself where that can be.
pub fn lay(count: usize, across: usize) -> Vec<usize> {
    let mut out: Vec<usize> = vec![];
    let mut r = crate::rng::Rng::new(5, "lay");
    for i in 0..across * across {
        let (x, y) = (i % across, i / across);
        let mut near = vec![];
        if x > 0 { near.push(out[i - 1]) }
        if y > 0 { near.push(out[i - across]) }
        if x == across - 1 && x > 0 { near.push(out[i - x]) }
        if y == across - 1 && y > 0 { near.push(out[x]) }
        let seen = |k: usize| out.iter().filter(|o| **o == k).count();
        let free: Vec<usize> = (0..count).filter(|k| !near.contains(k)).collect();
        let from = if free.is_empty() { (0..count).collect() } else { free };
        let least = from.iter().map(|k| seen(*k)).min().unwrap();
        let from: Vec<usize> = from.into_iter().filter(|k| seen(*k) <= least + (count > 2) as usize).collect();
        out.push(from[(r.next() * from.len() as f64) as usize % from.len()]);
    }
    out
}

/// Tiles beside each other as one picture that is `across` tiles wide.
pub fn floor(tiles: &[Surface], across: usize) -> Surface {
    let (n, plan) = (tiles[0].n, lay(tiles.len(), across));
    let side = n * across;
    let put = |of: &(dyn Fn(&Surface) -> &[f32] + Sync), k: f32| -> Vec<f32> {
        let mut out = vec![0.0; side * side];
        out.par_chunks_mut(side).enumerate().for_each(|(y, row)| for x in 0..across {
            let from = &of(&tiles[plan[y / n * across + x]])[y % n * n..][..n];
            for (o, f) in row[x * n..][..n].iter_mut().zip(from) { *o = f * k }
        });
        out
    };
    let three = |of: fn(&Surface) -> Option<&[Vec<f32>; 3]>| of(&tiles[0]).map(|_| std::array::from_fn(|k| put(&|s| &of(s).unwrap()[k], 1.0)));
    Surface {
        n: side, color: std::array::from_fn(|k| put(&|s| &s.color[k], 1.0)), rough: put(&|s| &s.rough, 1.0), metal: put(&|s| &s.metal, 1.0),
        // A bump is a smaller part of this larger tile.
        height: put(&|s| &s.height, 1.0 / across as f32),
        normal: three(|s| s.normal.as_ref()), glow: three(|s| s.glow.as_ref()), alpha: tiles[0].alpha.as_ref().map(|_| put(&|s| s.alpha.as_ref().unwrap(), 1.0)),
        notes: vec![], cartoon: tiles[0].cartoon, sticker: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back_around_the_square() {
        for k in 0..400 {
            let t = (k as f32 + 0.5) / 400.0;
            let [x, y] = around(t);
            let (back, m) = part(x * 0.3, y * 0.3);
            assert!((back - t).abs() < 1e-4 && (m - 0.3).abs() < 1e-5, "{t} {back}");
        }
    }

    #[test]
    fn no_tile_lies_beside_itself() {
        for count in 2..=MOST {
            for across in [2, 4, 6] {
                let plan = lay(count, across);
                let at = |x: usize, y: usize| plan[y % across * across + x % across];
                let twins = (0..across * across).filter(|i| { let (x, y) = (i % across, i / across); at(x, y) == at(x + 1, y) || at(x, y) == at(x, y + 1) }).count();
                assert!(twins <= if count > 3 { 1 } else { across }, "{count} {across} {twins} {plan:?}");
                assert!((0..count.min(across * across)).all(|k| plan.contains(&k)) || across * across < count * 2, "{count} {across} {plan:?}");
            }
        }
    }
}
