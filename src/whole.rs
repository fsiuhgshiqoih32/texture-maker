//! Steps that need the whole picture at once: blur, coverage, scratches, scattered pieces.

use crate::graph::{Field, Live, Stat, Stopped};
use crate::rng::Rng;
use rayon::prelude::*;
use rustfft::{FftPlanner, num_complex::Complex32};
use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicU64, Ordering};

fn transpose(img: &[f32], n: usize) -> Vec<f32> {
    let mut out = vec![0.0; n * n];
    out.par_chunks_mut(n * 16).enumerate().for_each(|(b, rows)| {
        for by in (0..n).step_by(16) {
            for (r, row) in rows.chunks_mut(n).enumerate() {
                for y in by..(by + 16).min(n) {
                    row[y] = img[y * n + b * 16 + r];
                }
            }
        }
    });
    out
}

/// Filter every row, wrapping around. `response` gives the gain for a whole number of waves.
fn rows(img: &mut [f32], n: usize, response: impl Fn(f32) -> Complex32) {
    let mut plan = FftPlanner::new();
    let (there, back) = (plan.plan_fft_forward(n), plan.plan_fft_inverse(n));
    let gain: Vec<Complex32> = (0..n)
        .map(|k| {
            let half = 2 * k == n;
            let g = response(if 2 * k <= n { k as f32 } else { k as f32 - n as f32 });
            (if half { Complex32::new(g.re, 0.0) } else { g }) / n as f32
        })
        .collect();
    // The filters keep real numbers real, so two rows can share one transform.
    img.par_chunks_mut(2 * n).for_each_init(
        || (vec![Complex32::default(); n], vec![Complex32::default(); there.get_inplace_scratch_len().max(back.get_inplace_scratch_len())]),
        |(line, scratch), pair| {
            let (a, b) = pair.split_at_mut(n);
            for (i, x) in line.iter_mut().enumerate() {
                *x = Complex32::new(a[i], b[i]);
            }
            there.process_with_scratch(line, scratch);
            for (x, g) in line.iter_mut().zip(&gain) {
                *x *= g;
            }
            back.process_with_scratch(line, scratch);
            for (i, x) in line.iter().enumerate() {
                (a[i], b[i]) = (x.re, x.im);
            }
        },
    );
}

/// Wrapping gaussian blur. The radius is a tile fraction.
pub fn blur(img: &[f32], n: usize, sx: f64, sy: f64) -> Vec<f32> {
    let bell = |s: f64| move |k: f32| Complex32::new((-0.5 * (TAU * k * s as f32).powi(2)).exp(), 0.0);
    let mut out = img.to_vec();
    if sx > 0.0 {
        rows(&mut out, n, bell(sx));
    }
    if sy > 0.0 {
        out = transpose(&out, n);
        rows(&mut out, n, bell(sy));
        out = transpose(&out, n);
    }
    out
}

/// Smear downward with a fading tail, like water run-off.
pub fn drip(img: &[f32], n: usize, length: f64) -> Vec<f32> {
    let mut out = transpose(img, n);
    rows(&mut out, n, |k| Complex32::new(1.0, TAU * k * length as f32).inv());
    transpose(&out, n)
}

/// How fast the height changes to the right, or downward, per tile width.
pub fn slope(img: &[f32], n: usize, down: bool) -> Vec<f32> {
    let half = 0.5 * n as f32;
    let mut out = vec![0.0; n * n];
    out.par_chunks_mut(n).enumerate().for_each(|(y, row)| {
        let (up, low) = (((y + n - 1) % n) * n, ((y + 1) % n) * n);
        for x in 0..n {
            row[x] = half * if down { img[low + x] - img[up + x] } else { img[y * n + (x + 1) % n] - img[y * n + (x + n - 1) % n] };
        }
    });
    out
}

/// The value that a share `q` of the picture lies below.
pub fn quantile(img: &[f32], n: usize, q: f64) -> f32 {
    let step = (n / 256).max(1);
    let mut some: Vec<f32> = (0..n).step_by(step).flat_map(|y| (0..n).step_by(step).map(move |x| img[y * n + x])).collect();
    let at = q.clamp(0.0, 1.0) * (some.len() - 1) as f64;
    let (i, part) = (at as usize, at.fract() as f32);
    let (_, low, above) = some.select_nth_unstable_by(i, f32::total_cmp);
    let low = *low;
    let high = above.iter().copied().fold(f32::INFINITY, f32::min);
    if part > 0.0 { low + (high - low) * part } else { low }
}

pub fn stat(img: &[f32], which: Stat) -> f32 {
    let sum = |f: &(dyn Fn(f32) -> f64 + Sync)| img.par_chunks(8192).map(|c| c.iter().map(|x| f(*x)).sum::<f64>()).sum::<f64>() / img.len() as f64;
    match which {
        Stat::Min => img.par_iter().copied().reduce(|| f32::INFINITY, f32::min),
        Stat::Max => img.par_iter().copied().reduce(|| f32::NEG_INFINITY, f32::max),
        Stat::Mean => sum(&|x| x as f64) as f32,
        Stat::Deviation => { let mean = sum(&|x| x as f64); sum(&|x| (x as f64 - mean).powi(2)).sqrt() as f32 }
    }
}

/// Scratches: tapered lines at random places. Returns 0..1.
#[allow(clippy::too_many_arguments)]
pub fn strokes(n: usize, seed: u32, tag: &str, count: u32, length: f64, width: f64, angle: f64, spread: f64, curve: f64) -> Vec<f32> {
    struct Line { cx: f64, cy: f64, c: f32, s: f32, half: f32, w: f32, bend: f32, power: f32, rx: f64, ry: f64 }
    let mut r = Rng::new(seed, tag);
    let floor = 0.75 / n as f64;
    let lines: Vec<Line> = (0..count).map(|_| {
        let (cx, cy) = (r.next(), r.next());
        let a = angle + (r.next() - 0.5) * 2.0 * spread;
        let half = 0.5 * length * (0.25 + 1.5 * r.next().powi(2));
        let w = width * (0.5 + r.next());
        let power = (0.35 + 0.65 * r.next()) * (w / floor).min(1.0);
        let w = w.max(floor);
        let bend = curve * (r.next() - 0.5) / half.max(1e-3);
        let (s, c) = a.sin_cos();
        let pad = w + bend.abs() * half * half;
        Line { cx, cy, c: c as f32, s: s as f32, half: half as f32, w: w as f32, bend: bend as f32, power: power as f32,
            rx: c.abs() * half + pad, ry: s.abs() * half + pad }
    }).collect();
    let size = n as f64;
    let band = (n / 64).max(8);
    let mut out = vec![0.0f32; n * n];
    out.par_chunks_mut(band * n).enumerate().for_each(|(b, rows)| {
        let (top, high) = ((b * band) as i64, (rows.len() / n) as i64);
        for l in &lines {
            let (y0, y1) = (((l.cy - l.ry) * size).floor() as i64, ((l.cy + l.ry) * size).ceil() as i64);
            let (x0, x1) = (((l.cx - l.rx) * size).floor() as i64, ((l.cx + l.rx) * size).ceil() as i64);
            let (y1, x1) = (y1.min(y0 + n as i64 - 1), x1.min(x0 + n as i64 - 1));
            for lap in y0.div_euclid(n as i64)..=y1.div_euclid(n as i64) {
                let shift = lap * n as i64;
                for y in y0.max(top + shift)..=y1.min(top + high - 1 + shift) {
                    let dy = ((y as f64 + 0.5) / size - l.cy) as f32;
                    let row = (y - shift - top) as usize * n;
                    for x in x0..=x1 {
                        let dx = ((x as f64 + 0.5) / size - l.cx) as f32;
                        let along = dx * l.c + dy * l.s;
                        let across = dy * l.c - dx * l.s - l.bend * along * along;
                        let body = (1.0 - (across / l.w).powi(2)).max(0.0) * (1.0 - (along / l.half).powi(2)).max(0.0).sqrt() * l.power;
                        let p = &mut rows[row + x.rem_euclid(n as i64) as usize];
                        *p = p.max(body);
                    }
                }
            }
        }
    });
    out
}

// ----------------------------------------------------------- scattered pieces

/// What describes one piece, in this order.
pub const PIECE: usize = 20;
pub const KEEP: usize = 0;
pub const SHAPE: usize = 1;
pub const X: usize = 2;
pub const Y: usize = 3;
pub const ANGLE: usize = 4;
pub const LENGTH: usize = 5;
pub const WIDTH: usize = 6;
pub const BEND: usize = 7;
pub const RISE: usize = 8;
pub const DROOP: usize = 9;
pub const Z: usize = 10;
pub const CREASE: usize = 11;
pub const RGB: usize = 12;
pub const TIP_RGB: usize = 15;
pub const TIP: usize = 18;
pub const ROUGH: usize = 19;

/// cover, r, g, b, rough, height, normal x y z
pub const PILE_OUT: usize = 9;
pub type Layer = Vec<Field>;
pub const SHAPES: [&str; 11] = ["blade", "clover", "petal", "disc", "leaf", "stick", "strand", "chip", "oak", "maple", "dry"];
const OAK: usize = 8;
const MAPLE: usize = 9;
pub const MOST_PIECES: usize = 1 << 20;

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Half-width along the piece, from its foot (0) to its tip (1).
fn outline(shape: usize, t: f32) -> f32 {
    match shape {
        0 => (0.55 + 2.2 * t).min(1.0) * (1.0 - t.powf(2.6)).max(0.0).powf(0.8),
        1 => (t * 1.25).min(1.0).powf(0.75) * (1.0 - t.powi(7)).max(0.0).powf(0.6),
        2 => (0.35 + 0.65 * t.powf(0.6)) * (1.0 - t.powi(9)).max(0.0).sqrt(),
        3 => (1.0 - (2.0 * t - 1.0).powi(2)).max(0.0).sqrt(),
        4 => (PI * t.powf(0.8)).sin().max(0.0).powf(0.8) * (1.0 - 0.25 * t),
        5 => (1.0 - (2.0 * t - 1.0).powi(16)).max(0.0).sqrt(),
        6 => (1.0 - t.powi(3)).max(0.0).sqrt(),
        _ => if (0.002..0.998).contains(&t) { 1.0 } else { 0.9 },
    }
}

/// Light and dark along and across a piece.
fn paint(shape: usize, t: f32, s: f32) -> f32 {
    let side = s.abs();
    match shape {
        0 => (0.42 + 0.62 * smooth(0.0, 0.55, t) + 0.12 * t) * (1.0 + 0.20 * smooth(0.22, 0.0, side)) * (1.0 + 0.07 * (s * 11.0).sin())
            * (1.0 - 0.07 * s.signum()),
        1 => (0.80 + 0.28 * t) * (1.0 + 0.45 * smooth(0.075, 0.03, (t - 0.62 + 0.28 * side).abs())) * (1.0 + 0.12 * smooth(0.12, 0.0, side)),
        2 => (0.72 + 0.30 * smooth(0.0, 0.5, t)) * (1.0 - 0.10 * smooth(0.25, 0.0, (side - 0.4).abs())),
        3 => 0.82 + 0.35 * (1.0 - side) * (1.0 - (2.0 * t - 1.0).abs()),
        4 => {
            let vein = (t * 9.0 - side * 2.2).fract();
            let vein = smooth(0.14, 0.0, vein.min(1.0 - vein)) * smooth(1.0, 0.6, side);
            (0.88 + 0.12 * t) * (1.0 - 0.16 * side) * (1.0 + 0.32 * smooth(0.10, 0.02, side) + 0.16 * vein)
        }
        5 => (0.72 + 0.34 * (1.0 - side * side)) * (1.0 + 0.10 * (s * 7.0 + 3.0 * (t * 9.0).sin()).sin()),
        6 => 0.62 + 0.30 * smooth(0.0, 0.7, t) + 0.16 * (1.0 - side * side),
        _ => (0.90 + 0.10 * (s * 9.0).sin()) * (1.0 - 0.18 * smooth(0.8, 1.0, side)),
    }
}

/// A number from 0 to 1 for a whole-number place on a piece.
fn chance(id: usize, a: i32, b: i32) -> f32 {
    let mut h = (id as u32).wrapping_mul(0x9E37_79B1) ^ (a as u32).wrapping_mul(0x85EB_CA77) ^ (b as u32).wrapping_mul(0xC2B2_AE3D);
    h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
    ((h ^ h >> 15) >> 8) as f32 / (1u32 << 24) as f32
}

/// Soft blotches on a piece, 0 to 1.
fn blotch(id: usize, x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (smooth(0.0, 1.0, x - ix), smooth(0.0, 1.0, y - iy));
    let c = |a: i32, b: i32| chance(id, ix as i32 + a, iy as i32 + b);
    let (top, low) = (c(0, 0) + (c(1, 0) - c(0, 0)) * fx, c(0, 1) + (c(1, 1) - c(0, 1)) * fx);
    top + (low - top) * fy
}

/// Real leaves fill a rectangle (t from the end of the stem to the tip, s across) and are cut out of it.
fn is_cut(shape: usize) -> bool {
    shape >= OAK
}

const STEM: f32 = 0.13; // this part of a real leaf is its stem
/// The five lobes of a maple leaf: direction and length.
const LOBES: [(f32, f32); 5] = [(0.0, 1.0), (0.80, 0.90), (-0.80, 0.90), (1.75, 0.58), (-1.75, 0.58)];

/// How far inside a real leaf a point lies, in half-widths; below 0 it is outside. `long` is length by half-width.
fn inside(shape: usize, id: usize, t: f32, s: f32, long: f32) -> f32 {
    if t < STEM + 0.03 && s.abs() < 0.035 {
        return 0.02;
    }
    let one = (t - STEM) / (1.0 - STEM);
    if one <= 0.0 {
        return -1.0;
    }
    let half = if shape == MAPLE {
        let (x, y) = ((t - 0.34) * long, s);
        let (r, a) = (x.hypot(y), y.atan2(x));
        let reach = LOBES.iter().enumerate().map(|(k, (way, far))| {
            let far = far * (0.88 + 0.2 * chance(id, k as i32, 90)) * 0.66 * long;
            let off = (a - way).abs();
            // Every lobe ends in a point with two smaller teeth beside it.
            let teeth = 1.0 + 0.13 * smooth(0.12, 0.0, (off - 0.23).abs());
            far * teeth * (0.70 + 0.30 * smooth(0.20, 0.0, off)) / (1.0 + (off / 0.46).powi(4))
        }).fold(0.30 * long * smooth(PI, 2.3, a.abs()), f32::max);
        reach - r
    } else {
        let side = if s > 0.0 { 1 } else { 0 };
        let edge = if shape == OAK {
            let body = (PI * one.powf(1.25)).sin().max(0.0).powf(0.55) * (0.45 + 0.60 * one);
            let many = 3.6 + 1.4 * chance(id, 1, 91);
            let bay = 0.5 + 0.5 * (std::f32::consts::TAU * (one * many + 0.35 * chance(id, side, 92))).cos();
            body * (1.0 - 0.52 * bay.powf(1.6) * smooth(0.0, 0.2, one) * smooth(1.02, 0.8, one))
        } else {
            let saw = (one * 15.0).fract();
            (PI * one.powf(0.82)).sin().max(0.0).powf(0.85) * (1.0 - 0.05 * saw)
        };
        edge * (0.90 + 0.12 * blotch(id, t * 4.0, side as f32 * 7.0)) - s.abs()
    };
    // Old leaves are torn at the rim and eaten through.
    let age = chance(id, 0, 93);
    let bite = blotch(id, t * 6.0 + 20.0, s * 2.6 + 9.0) * 0.7 + 0.3 * blotch(id, t * 17.0, s * 7.0 + 30.0);
    let hole = (bite - 0.80 + 0.22 * smooth(0.45, 1.0, age)) * smooth(0.04, 0.12, s.abs());
    half.min(if hole > 0.0 { -hole } else { 1.0 })
}

/// How a dry leaf curls up: the height over its lowest line, in half-widths.
fn curl(id: usize, t: f32, s: f32) -> f32 {
    let turn = chance(id, 2, 94) * std::f32::consts::TAU;
    let waves = 1.0 + 1.3 * chance(id, 3, 94);
    let lean = chance(id, 4, 94) - 0.5;
    0.75 * s * s + 0.30 * s.abs() * (std::f32::consts::TAU * waves * t + turn + s.signum() * 0.8).sin() + 0.35 * lean * s
        + 0.22 * blotch(id, t * 5.0 + 40.0, s * 2.5 + 40.0) + 0.05 * smooth(0.10, 0.0, s.abs())
}

/// Veins, blotches and dry rims of a real leaf.
fn paint_leaf(shape: usize, id: usize, t: f32, s: f32, long: f32) -> f32 {
    let rim = inside(shape, id, t, s, long);
    let mut vein = smooth(0.045, 0.012, s.abs());
    let fork;
    if shape == MAPLE {
        let (x, y) = ((t - 0.34) * long, s);
        let (r, a) = (x.hypot(y), y.atan2(x));
        for (way, _) in LOBES {
            let off = (a - way).abs();
            if off < 1.2 { vein = vein.max(smooth(0.040, 0.010, r * off.sin()) * smooth(1.35, 0.7, r)); }
        }
        fork = (r * 7.0 - 3.0 * (a * 2.0).cos().abs()).fract();
    } else {
        fork = (t * 11.0 - s.abs() * if shape == OAK { 3.0 } else { 3.6 } * (1.0 - 0.35 * s.abs())).fract();
    }
    let side = smooth(0.11, 0.0, fork.min(1.0 - fork)) * smooth(0.0, 0.10, rim);
    let net = 0.55 * blotch(id, t * 46.0, s * 15.0) + 0.45 * blotch(id, t * 90.0 + 7.0, s * 30.0);
    let patch = 0.6 * blotch(id, t * 4.0 + 60.0, s * 2.0 + 60.0) + 0.4 * blotch(id, t * 11.0 + 70.0, s * 5.0 + 70.0);
    let spot = smooth(0.80, 0.90, blotch(id, t * 19.0 + 80.0, s * 8.0 + 80.0));
    (0.70 + 0.52 * patch) * (0.90 + 0.20 * net) * (1.0 + 0.26 * vein + 0.12 * side) * (1.0 - 0.32 * spot) * (1.0 - 0.22 * smooth(0.10, 0.0, rim))
}

fn is_round(shape: usize) -> bool {
    shape == 5 || shape == 6
}

/// Thousands of curved pieces seen from above, drawn with a depth buffer.
///
/// Each leaves the ground at `rise` radians and droops along its length, so upright ones look
/// short and bent ones long, as real blades do.
pub fn pile(n: usize, layers: &[Layer], live: Live) -> Result<Vec<Vec<f32>>, Stopped> {
    const STEP: f32 = 0.9; // samples are this many pixels apart
    const DEEP: f32 = ((1u32 << 28) - 1) as f32;
    let ss = if n <= 2048 { 2 } else { 1 };
    let side = n * ss;
    let pieces: Vec<[f32; PIECE]> = layers.iter()
        .flat_map(|l| (0..l[0].len()).filter(|i| l[KEEP][*i] > 0.0).map(|i| std::array::from_fn(|k| l[k][i])))
        .filter(|p: &[f32; PIECE]| p.iter().all(|x| x.is_finite()) && p[LENGTH] > 0.0 && p[WIDTH] > 0.0)
        .map(|mut p| {
            p[LENGTH] = p[LENGTH].min(1.0);
            p[WIDTH] = p[WIDTH].min(0.25);
            if p[DROOP].abs() < 0.05 { p[DROOP] = 0.05 }
            p
        })
        .take(MOST_PIECES).collect();
    let mut out = vec![vec![0.0; n * n]; PILE_OUT];
    if pieces.is_empty() {
        return Ok(out);
    }
    let low = pieces.iter().map(|p| p[Z]).fold(f32::INFINITY, f32::min) - 0.01;
    let span = pieces.iter().map(|p| p[Z] + p[LENGTH] + p[WIDTH]).fold(f32::NEG_INFINITY, f32::max) + 0.01 - low;

    let buffer: Vec<AtomicU64> = (0..side * side).into_par_iter().map(|_| AtomicU64::new(0)).collect();
    let size = side as f32;
    pieces.par_iter().enumerate().try_for_each(|(id, p)| {
        if id % 256 == 0 {
            live.check()?;
        }
        let shape = p[SHAPE] as usize;
        // A wide piece that bends is longer on its way than LENGTH says.
        let stretch = if p[WIDTH] * size < 12.0 { 1.0 } else { (1.0 + 4.0 * p[BEND] * p[BEND]).sqrt() + 2.0 * (p[BEND] * p[WIDTH] / p[LENGTH]).abs() };
        let nt = (p[LENGTH] * size * stretch / STEP).ceil() as usize + 2;
        let ns = (2.0 * p[WIDTH] * size / STEP).ceil() as usize + 2;
        let (sa, ca) = p[ANGLE].sin_cos();
        let (s0, c0) = p[RISE].sin_cos();
        for i in 0..nt {
            let t = i as f32 / (nt - 1) as f32;
            let (se, ce) = (p[RISE] - p[DROOP] * t).sin_cos();
            let (along, off, up) = (p[LENGTH] * (s0 - se) / p[DROOP], p[BEND] * p[LENGTH] * t * t, p[LENGTH] * (ce - c0) / p[DROOP]);
            let ds = 2.0 * p[BEND] * t;
            let norm = 1.0 / (ce * ce + ds * ds + 1e-6).sqrt();
            let w = if is_cut(shape) { p[WIDTH] } else { outline(shape, t) * p[WIDTH] };
            for j in 0..ns {
                let s = j as f32 / (ns - 1) as f32 * 2.0 - 1.0;
                if is_cut(shape) && inside(shape, id, t, s, p[LENGTH] / p[WIDTH]) < 0.0 { continue; }
                let (a, b) = (along - ds * norm * w * s, off + ce * norm * w * s);
                let x = ((p[X] + a * ca - b * sa) * size).floor() as i64;
                let y = ((p[Y] + a * sa + b * ca) * size).floor() as i64;
                let lift = if is_cut(shape) { curl(id, t, s) } else if is_round(shape) { (1.0 - s * s).max(0.0).sqrt() } else { s.abs() };
                let z = p[Z] + up + w * lift * p[CREASE];
                let depth = ((z - low) / span).clamp(1e-6, 1.0) * DEEP;
                let key = (depth as u64) << 36 | (id as u64) << 16 | ((t * 511.0) as u64) << 7 | ((s + 1.0) * 63.5) as u64;
                let at = y.rem_euclid(side as i64) as usize * side + x.rem_euclid(side as i64) as usize;
                buffer[at].fetch_max(key, Ordering::Relaxed);
            }
        }
        Ok(())
    })?;
    live.check()?;

    // Samples of a piece that lies aslant miss a pixel here and there. Such a hole has the same piece,
    // higher up, on both sides: it gets the middle of the two.
    let seen = |x: usize, y: usize| {
        let at = |x: usize, y: usize| buffer[(y & (side - 1)) * side + (x & (side - 1))].load(Ordering::Relaxed);
        let key = at(x, y);
        for (a, b) in [(at(x.wrapping_sub(1), y), at(x + 1, y)), (at(x, y.wrapping_sub(1)), at(x, y + 1))] {
            const ID: u64 = 0xF_FFFF << 16;
            if a != 0 && b != 0 && (a ^ b) & ID == 0 && (a ^ key) & ID != 0 && key < a.min(b) {
                let middle = |low: u32, bits: u32| { let part = |k: u64| k >> low & ((1 << bits) - 1); (part(a) + part(b)) / 2 << low };
                return middle(36, 28) | a & ID | middle(7, 9) | middle(0, 7);
            }
        }
        key
    };
    let mixed: Vec<[f32; PILE_OUT]> = (0..n * n).into_par_iter().map(|at| {
        let (px, py) = (at % n, at / n);
        let mut sum = [0.0f32; PILE_OUT];
        for k in 0..ss * ss {
            let key = seen(px * ss + k % ss, py * ss + k / ss);
            if key == 0 {
                continue;
            }
            let id = (key >> 16) as usize & 0xF_FFFF;
            let p = &pieces[id];
            let t = (key >> 7 & 0x1FF) as f32 / 511.0;
            let s = (key & 0x7F) as f32 / 63.5 - 1.0;
            let shape = p[SHAPE] as usize;
            let shade = if is_cut(shape) { paint_leaf(shape, id, t, s, p[LENGTH] / p[WIDTH]) } else { paint(shape, t, s) };
            let burnt = p[TIP].max(0.01);
            let ends = if p[TIP] > 0.0 { smooth(1.0 - burnt, 1.0 - 0.6 * burnt, t) } else { 0.0 };
            let mut e = p[RISE] - p[DROOP] * t;
            let (st, ct) = (p[ANGLE] + (2.0 * p[BEND] * t).atan()).sin_cos();
            let c = if is_cut(shape) {
                let d = 0.03;
                e += (p[CREASE] * p[WIDTH] / p[LENGTH] * (curl(id, t + d, s) - curl(id, t - d, s)) / (2.0 * d)).atan();
                (p[CREASE] * (curl(id, t, s + d) - curl(id, t, s - d)) / (2.0 * d)).atan()
            } else if is_round(shape) { -1.25 * s * p[CREASE].clamp(-1.0, 1.0) } else { p[CREASE] * (s * 2.5).clamp(-1.0, 1.0) };
            let ((se, ce), (sc, cc)) = (e.sin_cos(), c.sin_cos());
            sum[0] += 1.0;
            for c in 0..3 {
                let own = p[RGB + c] * shade;
                sum[1 + c] += own + (p[TIP_RGB + c] * (0.75 + 0.35 * shade) - own) * 0.85 * ends;
            }
            sum[4] += p[ROUGH] + 0.2 * ends;
            sum[5] += (key >> 36) as f32 / DEEP * span + low;
            sum[6] += -se * ct * cc + st * sc;
            sum[7] += se * st * cc + ct * sc;
            sum[8] += (ce * cc).abs() + 0.25;
        }
        let covered = sum[0].max(1e-4);
        for x in &mut sum[1..] {
            *x /= covered;
        }
        sum[0] /= (ss * ss) as f32;
        sum
    }).collect();
    out.par_iter_mut().enumerate().for_each(|(k, field)| {
        for (x, m) in field.iter_mut().zip(&mixed) {
            *x = m[k];
        }
    });
    Ok(out)
}

// ---------------------------------------------------------- maps from height

/// Which way each point faces, green up (OpenGL). Height is in tile widths.
pub fn normals(height: &[f32], n: usize) -> [Vec<f32>; 3] {
    let (hx, hy) = rayon::join(|| slope(height, n, false), || slope(height, n, true));
    let mut out = [hx, hy, vec![0.0; n * n]];
    let [a, b, c] = &mut out;
    a.par_iter_mut().zip(b.par_iter_mut()).zip(c.par_iter_mut()).for_each(|((x, y), z)| {
        let len = 1.0 / (*x * *x + *y * *y + 1.0).sqrt();
        (*x, *y, *z) = (-*x * len, *y * len, len);
    });
    out
}

/// How much of the sky the nearby height leaves open.
pub fn occlusion(height: &[f32], n: usize) -> Vec<f32> {
    let mut steps: Vec<usize> = [0.06, 0.16, 0.4, 1.0].iter().map(|k| ((0.03 * n as f64 * k).round_ties_even() as usize).max(1)).collect();
    steps.dedup();
    let looks: Vec<Vec<(usize, usize, f32)>> = (0..8).map(|a| {
        let (s, c) = (a as f64 * std::f64::consts::TAU / 8.0).sin_cos();
        steps.iter().map(|k| {
            let (ox, oy) = ((c * *k as f64).round_ties_even() as i64, (s * *k as f64).round_ties_even() as i64);
            let far = ((ox * ox + oy * oy) as f64).sqrt() / n as f64;
            (ox.rem_euclid(n as i64) as usize, oy.rem_euclid(n as i64) as usize, (1.0 / far) as f32)
        }).collect()
    }).collect();
    let mut out = vec![0.0; n * n];
    out.par_chunks_mut(n).enumerate().for_each(|(y, row)| {
        for look in &looks {
            for (x, sum) in row.iter_mut().enumerate() {
                let here = height[y * n + x];
                let mut top = 0.0f32;
                for (ox, oy, near) in look {
                    top = top.max((height[((y + oy) & (n - 1)) * n + ((x + ox) & (n - 1))] - here) * near);
                }
                *sum += top / (1.0 + top * top).sqrt();
            }
        }
        row.iter_mut().for_each(|x| *x = (1.0 - *x / 8.0).clamp(0.0, 1.0));
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_the_average_and_wraps() {
        let n = 64;
        let mut img = vec![0.0; n * n];
        img[0] = 1.0; // a dot in the corner
        let out = blur(&img, n, 0.05, 0.05);
        assert!((out.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert!((out[1] - out[n - 1]).abs() < 1e-6 && (out[n] - out[(n - 1) * n]).abs() < 1e-6);
        let run = drip(&img, n, 0.1);
        assert!(run[3 * n] > 3.0 * run[(n - 3) * n].abs(), "drips run down, not up");
        assert!((crate::graph::exp(1.0) - std::f32::consts::E).abs() < 1e-5);
    }
}
