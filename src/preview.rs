//! The preview picture: a lit ball, a wall of 2 x 2 tiles, a close-up, and the maps.
//!
//! A small physically based renderer (GGX, softbox studio, parallax and height shadows), so the
//! picture shows what a game engine would show.

use crate::core::Surface;
use crate::graph::{exp, to_srgb};
use crate::scene::{Far, Place, Stand, game};
use crate::whole::{normals, occlusion};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgb, RgbImage, imageops};
use rayon::prelude::*;

pub(crate) type V3 = [f32; 3];
const PAD: u32 = 12;
const BIG: usize = 500;
const BACKDROP: Rgb<u8> = Rgb([30, 31, 34]);

pub(crate) fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
pub(crate) fn cross(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
pub(crate) fn unit(a: V3) -> V3 { let l = 1.0 / dot(a, a).sqrt().max(1e-9); a.map(|x| x * l) }
pub(crate) fn each(f: impl FnMut(usize) -> f32) -> V3 { std::array::from_fn(f) }
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
pub(crate) fn smooth(lo: f32, hi: f32, x: f32) -> f32 { let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

/// Average down to `size` when the picture is a whole multiple larger.
pub fn shrink(img: &[f32], n: usize, size: usize) -> Vec<f32> {
    let k = n / size;
    if k <= 1 {
        return img.to_vec();
    }
    (0..size * size).into_par_iter().map(|i| {
        let (x, y) = (i % size * k, i / size * k);
        (y..y + k).map(|y| img[y * n + x..][..k].iter().sum::<f32>()).sum::<f32>() / (k * k) as f32
    }).collect()
}

/// Everything about one pixel, side by side for quick reading: colour, normal, rough, metal, open sky, glow, alpha.
pub struct Maps {
    n: usize,
    all: Vec<[f32; 13]>,
    height: Vec<f32>,
    top: f32,
    span: f32,
}

impl Maps {
    /// Half as many pixels a side: what an engine shows from further away.
    pub(crate) fn half(&self) -> Maps {
        let (n, k) = (self.n / 2, self.n);
        let four = |i: usize| { let at = i / n * 2 * k + i % n * 2; [at, at + 1, at + k, at + k + 1] };
        let all = (0..n * n).into_par_iter().map(|i| { let f = four(i); std::array::from_fn(|c| f.iter().map(|p| self.all[*p][c]).sum::<f32>() * 0.25) }).collect();
        let height: Vec<f32> = (0..n * n).into_par_iter().map(|i| four(i).iter().map(|p| self.height[*p]).sum::<f32>() * 0.25).collect();
        let (low, top) = height.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
        Maps { n, all, height, top, span: top - low }
    }

    pub(crate) fn side(&self) -> usize { self.n }
}

impl Maps {
    pub fn new(s: &Surface, size: usize) -> Maps {
        let size = size.min(s.n);
        let small = |f: &[f32]| shrink(f, s.n, size);
        let height = small(&s.height);
        let nor = match &s.normal {
            Some(given) => given.each_ref().map(|f| small(f)),
            None => normals(&height, size),
        };
        let open = occlusion(&height, size);
        let (col, rough, metal) = (s.color.each_ref().map(|f| small(f)), small(&s.rough), small(&s.metal));
        let glow = s.glow.as_ref().map(|g| g.each_ref().map(|f| small(f)));
        let alpha = s.alpha.as_ref().map(|a| small(a));
        let all = (0..size * size).into_par_iter().map(|i| {
            let m = unit([nor[0][i], nor[1][i], nor[2][i]]);
            let g = glow.as_ref().map_or([0.0; 3], |g| each(|k| g[k][i]));
            [col[0][i], col[1][i], col[2][i], m[0], m[1], m[2], rough[i], metal[i], open[i], g[0], g[1], g[2], alpha.as_ref().map_or(1.0, |a| a[i])]
        }).collect();
        let (low, top) = height.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
        Maps { n: size, all, height, top, span: top - low }
    }

    fn peek(&self, u: f32, v: f32) -> f32 {
        let m = self.n as i32 - 1;
        let at = |x: f32| ((x * self.n as f32).floor() as i32 & m) as usize;
        self.height[at(v) * self.n + at(u)]
    }

    fn peek_soft(&self, u: f32, v: f32) -> f32 {
        let (x, y) = (u * self.n as f32 - 0.5, v * self.n as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let m = self.n as i32 - 1;
        let g = |dx: i32, dy: i32| self.height[((y0 as i32 + dy) & m) as usize * self.n + ((x0 as i32 + dx) & m) as usize];
        lerp(lerp(g(0, 0), g(1, 0), x - x0), lerp(g(0, 1), g(1, 1), x - x0), y - y0)
    }

    fn at(&self, u: f32, v: f32) -> [f32; 13] {
        let (x, y) = (u * self.n as f32 - 0.5, v * self.n as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let m = self.n as i32 - 1;
        let g = |dx: i32, dy: i32| &self.all[((y0 as i32 + dy) & m) as usize * self.n + ((x0 as i32 + dx) & m) as usize];
        let (a, b, c, d) = (g(0, 0), g(1, 0), g(0, 1), g(1, 1));
        std::array::from_fn(|k| lerp(lerp(a[k], b[k], fx), lerp(c[k], d[k], fx), fy))
    }
}

struct Lamp { z: V3, x: V3, y: V3, w: f32, h: f32, color: V3 }

/// The light around a texture: soft lamps, one strong light (`key`), and what comes from all sides.
pub(crate) struct Studio { lamps: Vec<Lamp>, key: V3, key_color: V3, below: V3, above: V3, side: V3, ground: V3, sky: V3 }

const KEY_COLOR: V3 = [2.15, 2.07, 1.95];

fn studio() -> Studio {
    let lamp = |to: V3, up: V3, w, h, color| { let z = unit(to); let x = unit(cross(up, z)); Lamp { z, x, y: cross(z, x), w, h, color } };
    Studio {
        lamps: vec![
            lamp([-0.75, 0.75, 0.75], [0.0, 1.0, 0.0], 0.42, 0.42, [2.7, 2.6, 2.45]),
            lamp([1.0, 0.15, 0.10], [0.0, 1.0, 0.0], 0.16, 0.95, [1.7, 1.85, 2.1]),
            lamp([0.25, 1.0, 0.05], [0.0, 0.0, 1.0], 0.9, 0.12, [1.2, 1.2, 1.2]),
        ],
        key: unit([-0.62, 0.62, 0.72]),
        key_color: KEY_COLOR, below: [0.17, 0.165, 0.16], above: [0.45, 0.475, 0.51], side: [0.20, 0.23, 0.28], ground: [0.13, 0.12, 0.115], sky: [0.50, 0.53, 0.58],
    }
}

/// Out of doors: the sun, the sky, and light thrown back by the ground.
pub(crate) fn outside(sun: V3, sun_color: V3, below: V3, above: V3, ground: V3, sky: V3) -> Studio {
    Studio { lamps: vec![], key: unit(sun), key_color: sun_color, below, above, side: [0.0; 3], ground, sky }
}

impl Studio {
    /// Light arriving from direction r, blurred to match the roughness.
    fn seen(&self, r: V3, rough: f32) -> V3 {
        let blur = 0.12 + 0.9 * rough;
        let sky = smooth(-blur, blur, r[1]);
        let base = 0.75 + 0.35 * r[1].abs();
        let mut out = each(|k| lerp(self.ground[k], self.sky[k], sky) * base);
        let edge = 0.02 + 1.5 * rough * rough;
        for l in &self.lamps {
            let f = dot(r, l.z);
            if f <= 0.0 { continue }
            let f = f.max(1e-3);
            let lit = smooth(l.w + edge, l.w - edge, (dot(r, l.x) / f).abs()) * smooth(l.h + edge, l.h - edge, (dot(r, l.y) / f).abs());
            let lit = lit * (l.w / (l.w + 0.45 * edge)) * (l.h / (l.h + 0.45 * edge));
            (0..3).for_each(|k| out[k] += l.color[k] * lit);
        }
        out
    }

    /// Light leaving a point with tangent frame (t, b, n) toward `view`. The last value is how solid it is.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shade(&self, m: &Maps, mut u: f32, mut v: f32, t: V3, b: V3, n: V3, view: V3) -> (V3, f32) {
        // Slide the lookup toward the eye until it meets the height field.
        let vz = dot(view, n).max(0.3);
        let (su, sv) = (dot(view, t) / vz, -dot(view, b) / vz);
        let deep = m.span > 0.002;
        if deep {
            // A height map has no undersides, so very tall shapes would smear. Hold them back a little.
            let slide = (0.016 / m.span).min(1.0);
            let (su, sv, step) = (su * slide, sv * slide, m.span / STEPS as f32);
            const STEPS: usize = 28;
            let mut gap = m.peek_soft(u, v) - m.top; // how far the ray is below the surface; meets at 0
            for i in 1..=STEPS {
                let d = step * i as f32;
                let next = m.peek_soft(u - su * d, v - sv * d) - m.top + d;
                if next >= 0.0 {
                    let d = d - step * next / (next - gap).max(1e-9);
                    (u, v) = (u - su * d, v - sv * d);
                    break;
                }
                gap = next;
            }
        }
        let s = m.at(u, v);
        let tn = unit([s[3], s[4], s[5]]);
        let (rough, metal, open) = (s[6].clamp(0.045, 1.0), s[7], s[8]);
        let nn = unit(each(|k| t[k] * tn[0] + b[k] * tn[1] + n[k] * tn[2]));

        // Shadows cast by the texture's own height.
        let lz = dot(n, self.key).max(0.12);
        let (lu, lv) = (dot(t, self.key) / lz, -dot(b, self.key) / lz);
        let mut block = 0.0f32;
        if deep {
            let here = m.peek(u, v);
            for i in 1..9 {
                let rise = m.span * (i as f32 / 8.0).powf(1.5);
                block = block.max(m.peek(u + lu * rise, v + lv * rise) - here - rise);
            }
        }
        let shadow = 1.0 - 0.85 * smooth(0.0, 0.12 * m.span + 1e-6, block);

        let nv = dot(nn, view).max(0.05);
        let nl = dot(nn, self.key).max(0.0) * smooth(-0.05, 0.15, dot(n, self.key));
        let hv = unit(each(|k| view[k] + self.key[k]));
        let (nh, vh) = (dot(nn, hv).max(0.0), dot(hv, view).max(0.0));
        let a = rough * rough;
        let ggx = a * a / (std::f32::consts::PI * ((nh * nh) * (a * a - 1.0) + 1.0).powi(2));
        let k = (rough + 1.0).powi(2) / 8.0;
        let vis = 1.0 / (4.0 * (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
        let glance = (1.0 - vh).powi(5);
        let up = 0.5 + 0.5 * nn[1];
        let side = self.lamps.get(1).map_or(0.0, |l| dot(nn, l.z).max(0.0));
        let r = each(|k| 2.0 * dot(nn, view) * nn[k] - view[k]);
        // Fit of the split-sum BRDF integral (Karis).
        let q = [1.0 - rough, 0.0425 - 0.0275 * rough, 1.04 - 0.572 * rough, 0.022 * rough - 0.04];
        let a004 = (q[0] * q[0]).min(exp(-9.28 * nv * std::f32::consts::LN_2)) * q[0] + q[1];
        let (s1, s2) = (-1.04 * a004 + q[2], 1.04 * a004 + q[3]);
        let sky = self.seen(r, rough);
        let out = each(|c| {
            let base = s[c];
            let f0 = lerp(0.04, base, metal);
            let albedo = base * (1.0 - metal);
            let direct = (albedo / std::f32::consts::PI + (f0 + (1.0 - f0) * glance) * (ggx * vis).min(30.0)) * nl * shadow * self.key_color[c];
            let ambient = lerp(self.below[c], self.above[c], up) + side * self.side[c];
            direct + albedo * ambient * open + sky[c] * (f0 * s1 + s2) * open * lerp(1.0, shadow, 0.3) + s[9 + c] * 1.6
        });
        (out, s[12])
    }
}

/// Leaves colours alone up to 0.76, then rolls off highlights toward white.
pub(crate) fn tonemap(c: V3) -> V3 {
    let peak = c[0].max(c[1]).max(c[2]).max(1e-6);
    if peak < 0.76 { return c }
    let new = 1.0 - 0.24 * 0.24 / (peak + 0.24 - 0.76);
    let g = 1.0 - 1.0 / (0.15 * (peak - new) + 1.0);
    c.map(|x| lerp(x * new / peak, new, g))
}

fn render(size: usize, f: impl Fn(f32, f32) -> V3 + Sync) -> RgbImage {
    let ss = (size * 2) as f32;
    let rows: Vec<u8> = (0..size * size).into_par_iter().flat_map_iter(|i| {
        let mut sum = [0.0; 3];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let c = tonemap(f(((i % size * 2 + dx) as f32 + 0.5) / ss, ((i / size * 2 + dy) as f32 + 0.5) / ss));
            (0..3).for_each(|k| sum[k] += c[k] * 0.25);
        }
        sum.map(|x| (to_srgb(x) * 255.0 + 0.5) as u8)
    }).collect();
    RgbImage::from_raw(size as u32, size as u32, rows).unwrap()
}

pub fn ball(m: &Maps, size: usize) -> RgbImage {
    const TILES: f32 = 1.5;
    let light = studio();
    render(size, |sx, sy| {
        let (x, y) = ((sx * 2.0 - 1.0) * 1.07, (1.0 - sy * 2.0) * 1.07);
        let fall = (1.0 - 0.55 * ((x * 0.8).powi(2) + (y * 0.8 - 0.15).powi(2)).sqrt()).clamp(0.0, 1.0);
        let back = [0.05 * fall, 0.052 * fall, 0.057 * fall];
        let rr = x * x + y * y;
        if rr >= 1.0 { return back }
        let n = [x, y, (1.0 - rr).sqrt()];
        let (lat, lon) = (y.clamp(-1.0, 1.0).asin(), x.atan2(n[2]));
        let t = [lon.cos(), 0.0, -lon.sin()];
        let (u, v) = (lon / std::f32::consts::PI * TILES + 0.5, 0.5 - lat / std::f32::consts::PI * TILES);
        let (c, solid) = light.shade(m, u, v, t, cross(n, t), n, [0.0, 0.0, 1.0]);
        each(|k| lerp(back[k], c[k], solid))
    })
}

/// A wall that leans back so it catches the light. `repeat` is how many tiles it shows.
pub fn wall(m: &Maps, size: usize, start: [f32; 2], repeat: f32) -> RgbImage {
    let light = studio();
    let (s, c) = 0.95f32.sin_cos();
    let (t, b, n) = ([1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]);
    render(size, |x, y| {
        let lift = (y - 0.5) * 0.5 + 0.2;
        let ahead = unit([-(x - 0.5) * 0.5, 0.0, 1.0]);
        let view = each(|k| ahead[k] + b[k] * lift);
        let (c, solid) = light.shade(m, start[0] + x * repeat, start[1] + y * repeat, t, b, n, view);
        each(|k| lerp(0.03, c[k], solid))
    })
}

// --------------------------------------------------------------------- pages

/// The text, or as much of it as fits.
fn fitting(text: &str, size: f32, wide: f32) -> String {
    let font = FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).unwrap();
    let scaled = font.as_scaled(PxScale::from(size * 1.15));
    let long = |t: &str| t.chars().map(|ch| scaled.h_advance(font.glyph_id(ch))).sum::<f32>();
    let mut out = text.to_string();
    while long(&out) > wide {
        out = out.trim_end_matches('.').to_string();
        out.pop();
        out = out.trim_end().to_string() + "...";
    }
    out
}

fn write(img: &mut RgbImage, x: u32, y: u32, size: f32, color: [u8; 3], text: &str) {
    let font = FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).unwrap();
    let scaled = font.as_scaled(PxScale::from(size * 1.15));
    let (mut at, line) = (x as f32, y as f32 + scaled.ascent());
    for ch in text.chars() {
        let glyph = font.glyph_id(ch).with_scale_and_position(scaled.scale, ab_glyph::point(at, line));
        at += scaled.h_advance(font.glyph_id(ch));
        if let Some(o) = font.outline_glyph(glyph) {
            let b = o.px_bounds();
            o.draw(|gx, gy, c| {
                let (px, py) = (b.min.x as i64 + gx as i64, b.min.y as i64 + gy as i64);
                if px >= 0 && py >= 0 && px < img.width() as i64 && py < img.height() as i64 {
                    let p = img.get_pixel_mut(px as u32, py as u32);
                    (0..3).for_each(|k| p[k] = (p[k] as f32 + (color[k] as f32 - p[k] as f32) * (c * 1.25).min(1.0)) as u8);
                }
            });
        }
    }
}

fn flat(m: &Maps, size: u32, f: impl Fn(&[f32; 13], f32) -> V3 + Sync) -> RgbImage {
    let n = m.n;
    let data: Vec<u8> = (0..n * n).into_par_iter().flat_map_iter(|i| f(&m.all[i], m.height[i]).map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)).collect();
    imageops::resize(&RgbImage::from_raw(n as u32, n as u32, data).unwrap(), size, size, imageops::FilterType::Triangle)
}

/// The preview of one texture. With a reference picture, that one comes first.
/// `close` is what the close-up shows: its middle, and how much of the tile.
/// `used` is a sticker on its ground, and `many` are fitting tiles, four by four.
/// `place` adds how it looks in a game: by day and in the evening, or next to a finished example.
#[allow(clippy::too_many_arguments)]
pub fn sheet(s: &Surface, used: Option<&Surface>, many: Option<&Surface>, title: &str, reference: Option<&RgbImage>, close: [f32; 3], place: Option<&Place>) -> RgbImage {
    let lit = used.unwrap_or(s);
    let (near, far) = rayon::join(|| Maps::new(lit, if close[2] < 0.3 && s.n >= 2048 { 2048 } else { 1024 }), || Maps::new(s, 512));
    let big = BIG as u32;
    let thumb = (3 * big + 2 * PAD - 5 * PAD) / 6;
    let (half, high) = ((3 * big + PAD) / 2, 420);
    let more = if place.is_some() { 20 + high + PAD } else { 0 };
    let mut out = RgbImage::from_pixel(3 * big + 4 * PAD, PAD + 24 + 20 + big + PAD + more + 20 + thumb + PAD, BACKDROP);
    write(&mut out, PAD, 8, 15.0, [225, 225, 228], title);
    let all = many.map(|m| Maps::new(m, 2048));
    let round = |size| ball(&near, size);
    let mut panels: Vec<(&str, RgbImage)> = vec![];
    match reference {
        Some(r) => panels.push(("reference", imageops::resize(r, big, big, imageops::FilterType::Triangle))),
        None => panels.push(("on a ball", round(BIG))),
    }
    panels.push(match (many, used) {
        (Some(_), _) => (if used.is_some() { "different ones" } else { "4 x 4 tiles that fit together" }, wall(all.as_ref().unwrap(), BIG, [0.0; 2], 1.0)),
        (None, Some(_)) => ("on a wall", wall(&near, BIG, [0.0; 2], 1.0)),
        (None, None) => ("2 x 2 tiles", wall(&far, BIG, [0.0; 2], 2.0)),
    });
    let [x, y, w] = close;
    let label = format!("close-up, {} % of a tile", (w * 100.0).round());
    panels.push((&label, wall(&near, BIG, [x - w / 2.0, y - w / 2.0], w)));
    let top = PAD + 24;
    for (i, (name, img)) in panels.iter().enumerate() {
        let x = PAD + i as u32 * (big + PAD);
        write(&mut out, x, top, 13.0, [170, 171, 176], name);
        imageops::replace(&mut out, img, x as i64, top as i64 + 20);
    }
    let grey = |x: f32| [x; 3];
    let low = far.top - far.span;
    let mut small: Vec<(&str, RgbImage)> = vec![
        ("color", flat(&far, thumb, |p, _| [to_srgb(p[0]), to_srgb(p[1]), to_srgb(p[2])])),
        ("normal", flat(&far, thumb, |p, _| [p[3] * 0.5 + 0.5, p[4] * 0.5 + 0.5, p[5] * 0.5 + 0.5])),
        ("roughness (white = matte)", flat(&far, thumb, |p, _| grey(p[6]))),
        ("height", flat(&far, thumb, |_, h| grey((h - low) / far.span.max(1e-9)))),
    ];
    let example = place.and_then(|p| p.example).map(|(name, s)| (name, Maps::new(s, 1024)));
    if let Some((_, m)) = &example {
        if s.metal.iter().filter(|x| **x > 0.5).count() * 20 > s.metal.len() { small[1] = ("metallic", flat(&far, thumb, |p, _| grey(p[7]))) }
        small.push(("example: on a ball", ball(m, thumb as usize)));
        small.push(("example: close-up", wall(m, thumb as usize, [0.3; 2], 0.4)));
    }
    if reference.is_some() { small.insert(0, ("on a ball", round(thumb as usize))) }
    if s.glow.is_some() { small.push(("glow", flat(&far, thumb, |p, _| [to_srgb(p[9]), to_srgb(p[10]), to_srgb(p[11])]))) }
    if s.alpha.is_some() { small.push(("alpha", flat(&far, thumb, |p, _| grey(p[12])))) }
    small.push(("metallic", flat(&far, thumb, |p, _| grey(p[7]))));
    small.push(("occlusion", flat(&far, thumb, |p, _| grey(p[8]))));
    let mut y = top + 20 + big + PAD;
    if let Some(p) = place {
        let (own, wide) = match all { Some(m) => (Far::new(m), 4.0), None => (Far::new(near), 1.0) };
        let view = |far: &Far, metres, evening| game(far, p.stand, metres, evening, half as usize, high as usize);
        let first = view(&own, p.metres * wide, false);
        let second = match example {
            Some((name, m)) => (format!("the finished example from the library: {name}"), view(&Far::new(m), p.metres, false)),
            None => ("the same in the evening, low sun".to_string(), view(&own, p.metres * wide, true)),
        };
        let what = if p.stand == Stand::Floor { "as a floor" } else { "as a wall" };
        for (i, (name, img)) in [(format!("in a game, {what}, one tile is {} m wide", p.metres), first), second].iter().enumerate() {
            let x = PAD + i as u32 * (half + PAD);
            write(&mut out, x, y, 13.0, [170, 171, 176], &fitting(name, 13.0, half as f32));
            imageops::replace(&mut out, img, x as i64, y as i64 + 20);
        }
        y += more;
    }
    for (i, (name, img)) in small.iter().take(6).enumerate() {
        let x = PAD + i as u32 * (thumb + PAD);
        write(&mut out, x, y, 13.0, [170, 171, 176], name);
        imageops::replace(&mut out, img, x as i64, y as i64 + 20);
    }
    out
}

/// Several versions side by side: each as a ball and as a wall.
pub fn versions(list: &[(String, Surface, Option<Surface>, Option<(Stand, f32)>)]) -> RgbImage {
    let cols = if list.len() <= 4 { 2 } else { 3 };
    let half: u32 = if cols == 2 { 378 } else { 250 };
    let rows = list.len().div_ceil(cols) as u32;
    let high = if list.iter().any(|x| x.3.is_some()) { half * 3 / 4 } else { 0 };
    let (w, h) = (half * 2 + PAD, half + high + 22 + PAD);
    let mut out = RgbImage::from_pixel(cols as u32 * w + PAD, rows * h + PAD, BACKDROP);
    for (i, (name, s, used, place)) in list.iter().enumerate() {
        let m = Maps::new(used.as_ref().unwrap_or(s), 512);
        let (x, y) = (PAD + (i % cols) as u32 * w, PAD + (i / cols) as u32 * h);
        write(&mut out, x, y - 2, 14.0, [225, 225, 228], name);
        imageops::replace(&mut out, &ball(&m, half as usize), x as i64, y as i64 + 20);
        imageops::replace(&mut out, &wall(&m, half as usize, [0.0; 2], if used.is_some() { 1.0 } else { 2.0 }), (x + half) as i64, y as i64 + 20);
        if let Some((stand, metres)) = place { imageops::replace(&mut out, &game(&Far::new(m), *stand, *metres, false, half as usize * 2, high as usize), x as i64, (y + 20 + half) as i64) }
    }
    out
}

/// Single steps of a material as pictures, each stretched from its lowest to its highest value.
pub fn steps(list: &[(String, Vec<Vec<f32>>)], n: usize) -> RgbImage {
    let cols = list.len().min(3) as u32;
    let side: u32 = 500;
    let rows = (list.len() as u32).div_ceil(cols);
    let mut out = RgbImage::from_pixel(cols * (side + PAD) + PAD, rows * (side + 22 + PAD) + PAD, BACKDROP);
    for (i, (name, planes)) in list.iter().enumerate() {
        let (lo, hi) = planes.iter().flatten().filter(|x| x.is_finite()).fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        let data: Vec<u8> = (0..n * n).flat_map(|p| each(|k| {
            let x = planes[k.min(planes.len() - 1)][p];
            if planes.len() == 3 { to_srgb(x) } else { (x - lo) / (hi - lo).max(1e-12) }
        }).map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8)).collect();
        let img = imageops::resize(&RgbImage::from_raw(n as u32, n as u32, data).unwrap(), side, side, imageops::FilterType::Triangle);
        let (x, y) = (PAD + i as u32 % cols * (side + PAD), PAD + i as u32 / cols * (side + 22 + PAD));
        write(&mut out, x, y - 2, 14.0, [225, 225, 228], &if planes.len() == 3 { name.clone() } else { format!("{name}   black {lo:.4}   white {hi:.4}") });
        imageops::replace(&mut out, &img, x as i64, y as i64 + 20);
    }
    out
}

/// Pictures in a row, each with a name.
pub fn row(list: &[(String, RgbImage)]) -> RgbImage {
    let side = (1548 - PAD * (list.len() as u32 + 1)) / list.len() as u32;
    let mut out = RgbImage::from_pixel(1548, side + 22 + 2 * PAD, BACKDROP);
    for (i, (name, img)) in list.iter().enumerate() {
        let x = PAD + i as u32 * (side + PAD);
        write(&mut out, x, PAD - 2, 14.0, [225, 225, 228], name);
        imageops::replace(&mut out, &imageops::resize(img, side, side, imageops::FilterType::Triangle), x as i64, PAD as i64 + 22);
    }
    out
}

/// Pictures of the same size in rows, each with its name above.
pub fn cells(list: &[(String, RgbImage)], across: u32, w: u32, h: u32) -> RgbImage {
    let rows = (list.len() as u32).div_ceil(across);
    let mut out = RgbImage::from_pixel(across.min(list.len() as u32) * (w + PAD) + PAD, rows * (h + 22 + PAD) + PAD, BACKDROP);
    for (i, (name, img)) in list.iter().enumerate() {
        let (x, y) = (PAD + i as u32 % across * (w + PAD), PAD + i as u32 / across * (h + 22 + PAD));
        write(&mut out, x, y - 2, 14.0, [225, 225, 228], &fitting(&name.replace('_', " "), 14.0, w as f32));
        imageops::replace(&mut out, img, x as i64, y as i64 + 20);
    }
    out
}

/// Small pictures in rows, each with its name below.
pub fn grid(list: &[(String, RgbImage)], across: u32, side: u32) -> RgbImage {
    let across = across.min(list.len() as u32).max(1);
    let mut out = RgbImage::from_pixel(across * (side + PAD) + PAD, (list.len() as u32).div_ceil(across) * (side + 24) + PAD, BACKDROP);
    for (i, (name, img)) in list.iter().enumerate() {
        let (x, y) = (PAD + i as u32 % across * (side + PAD), PAD + i as u32 / across * (side + 24));
        imageops::replace(&mut out, img, x as i64, y as i64);
        write(&mut out, x + 2, y + side, 12.5, [225, 225, 228], &fitting(&name.replace('_', " "), 12.5, (side + PAD - 6) as f32));
    }
    out
}

/// A small ball for the shelf.
pub fn thumb(s: &Surface, size: usize) -> RgbImage {
    ball(&Maps::new(s, 512), size)
}
