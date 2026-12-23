//! Turn any picture into a seamless one, with plain image maths and no AI.
//!
//! 1. Even out the lighting, so one bright corner does not repeat across a wall.
//! 2. Hide the edges: overlap opposite sides and cut along the path where they differ least
//!    (the image quilting cut of Efros and Freeman).

use crate::graph::to_linear;
use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageReader, Rgb, Rgb32FImage, imageops, imageops::FilterType};
use rayon::prelude::*;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub fn stamp(path: &Path) -> u64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

/// Read a picture the right way up.
pub fn open(path: &Path) -> Result<DynamicImage, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let bad = |_| format!("{name} is not a picture that can be read. Use JPG, PNG, WebP, BMP, GIF or TIFF.");
    if !path.is_file() { return Err(format!("there is no file at {}", path.display())) }
    let mut decoder = ImageReader::open(path).map_err(|e| format!("{name} could not be opened: {e}"))?
        .with_guessed_format().map_err(|e| format!("{name} could not be read: {e}"))?
        .into_decoder().map_err(bad)?;
    let turn = decoder.orientation().map_err(bad)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(bad)?;
    picture.apply_orientation(turn);
    if picture.width().min(picture.height()) < 64 {
        return Err(format!("{name} is too small: a picture must be at least 64 pixels wide and high"));
    }
    Ok(picture)
}

/// Last picture read, cut to a square.
fn square(path: &str) -> Option<Arc<image::RgbImage>> {
    static LAST: Mutex<Option<(String, u64, Arc<image::RgbImage>)>> = Mutex::new(None);
    let when = stamp(Path::new(path));
    let mut last = LAST.lock().unwrap();
    if let Some((p, w, img)) = &*last && p == path && *w == when {
        return Some(img.clone());
    }
    let img = open(Path::new(path)).ok()?.into_rgb8();
    let side = img.width().min(img.height());
    let mut img = imageops::crop_imm(&img, (img.width() - side) / 2, (img.height() - side) / 2, side, side).to_image();
    if side > 4096 {
        img = imageops::resize(&img, 4096, 4096, FilterType::Lanczos3);
    }
    let img = Arc::new(img);
    *last = Some((path.to_string(), when, img.clone()));
    Some(img)
}

type Picture = Vec<[f32; 3]>;

fn shrink(img: &Picture, w: usize, h: usize, cells: usize) -> Rgb32FImage {
    ImageBuffer::from_par_fn(cells as u32, cells as u32, |cx, cy| {
        let (x0, x1) = (cx as usize * w / cells, (cx as usize + 1) * w / cells);
        let (y0, y1) = (cy as usize * h / cells, (cy as usize + 1) * h / cells);
        let mut sum = [0.0f64; 3];
        for y in y0..y1 {
            for p in &img[y * w + x0..y * w + x1] {
                (0..3).for_each(|k| sum[k] += p[k] as f64);
            }
        }
        Rgb(sum.map(|s| (s / ((x1 - x0) * (y1 - y0)) as f64) as f32))
    })
}

/// Only the slow changes in brightness and colour.
fn broad(img: &Picture, w: usize, h: usize) -> Picture {
    imageops::resize(&shrink(img, w, h, 24), w as u32, h as u32, FilterType::CatmullRom).pixels().map(|p| p.0).collect()
}

/// Per row, the column of the connected top-to-bottom path of least cost.
fn cheapest(cost: &[f64], cols: usize) -> Vec<usize> {
    let rows = cost.len() / cols;
    let mut total = cost.to_vec();
    for y in 1..rows {
        let (done, rest) = total.split_at_mut(y * cols);
        let up = &done[(y - 1) * cols..];
        for x in 0..cols {
            let mut best = up[x];
            if x > 0 { best = best.min(up[x - 1]) }
            if x + 1 < cols { best = best.min(up[x + 1]) }
            rest[x] += best;
        }
    }
    let least = |y: usize, from: usize, to: usize| (from..to).min_by(|a, b| total[y * cols + a].total_cmp(&total[y * cols + b])).unwrap();
    let mut path = vec![0; rows];
    path[rows - 1] = least(rows - 1, 0, cols);
    for y in (0..rows - 1).rev() {
        path[y] = least(y, path[y + 1].saturating_sub(1), (path[y + 1] + 2).min(cols));
    }
    path
}

/// Make columns wrap: `img` is n + m wide, the result is n wide.
fn join(img: &Picture, w: usize, n: usize, closed: bool) -> Picture {
    let (m, h) = (w - n, img.len() / w);
    let mut cost: Vec<f64> = (0..h * m).map(|i| {
        let (a, b) = (img[i / m * w + i % m], img[i / m * w + n + i % m]);
        (0..3).map(|k| ((a[k] - b[k]) as f64).powi(2)).sum::<f64>() + 1e-6
    }).collect();
    // The seam should not hug the border of the overlap.
    let mean = cost.iter().sum::<f64>() / cost.len() as f64;
    for (i, c) in cost.iter_mut().enumerate() {
        *c += mean * 4.0 * ((i % m) as f64 / (m - 1) as f64 * 2.0 - 1.0).abs().powi(8);
    }
    if closed { // the path itself must meet up when the tile repeats
        let gate = cheapest(&[&cost[..], &cost[..]].concat(), m)[h];
        for x in 0..m {
            if x != gate { cost[x] = 1e9 }
            if x.abs_diff(gate) > 1 { cost[(h - 1) * m + x] = 1e9 }
        }
    }
    let path = cheapest(&cost, m);
    let slow = broad(img, w, h);
    let smooth = |lo: f32, hi: f32, x: f32| { let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    let feather = (0.006 * n as f32).max(1.0);
    (0..h * n).into_par_iter().map(|i| {
        let (x, y) = (i % n, i / n);
        let here = y * w + x;
        if x >= m {
            return img[here];
        }
        // Fine detail switches at the cut; broad brightness fades over the whole overlap.
        let t = smooth(-feather, feather, x as f32 - path[y] as f32);
        let wide = smooth(0.0, (m - 1) as f32, x as f32);
        std::array::from_fn(|k| {
            let (l, r, sl, sr) = (img[here][k], img[here + n][k], slow[here][k], slow[here + n][k]);
            let fine = (r - sr) + ((l - sl) - (r - sr)) * t;
            (fine + sr + (sl - sr) * wide).max(0.0)
        })
    }).collect()
}

fn flip(img: &Picture, w: usize) -> Picture {
    let h = img.len() / w;
    (0..w * h).into_par_iter().map(|i| img[(i % h) * w + i / h]).collect()
}

/// Red, green and blue of the picture as an n by n tile without a seam.
pub fn seamless(path: &str, n: usize, zoom: f64, even: f64) -> [Vec<f32>; 3] {
    let Some(source) = square(path) else { return std::array::from_fn(|_| vec![0.5; n * n]) };
    let side = n + ((0.18 * n as f64).round() as usize).max(8);
    let keep = ((source.width() as f64 * (1.0 - 0.85 * zoom)) as u32).max(16);
    let edge = (source.width() - keep) / 2;
    let part = imageops::crop_imm(&*source, edge, edge, keep, keep).to_image();
    let part = imageops::resize(&part, side as u32, side as u32, FilterType::Lanczos3);
    let light: Vec<f32> = (0..256).map(|i| to_linear(i as f32 / 255.0)).collect();
    let mut img: Picture = part.pixels().map(|p| p.0.map(|x| light[x as usize])).collect();

    if even > 0.0 {
        let grey = |p: [f32; 3]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
        const C: i32 = 64;
        let small: Vec<f32> = shrink(&img, side, side, C as usize).pixels().map(|p| grey(p.0)).collect();
        let bell: Vec<f32> = (-24..=24).map(|k| (-0.5 * (k as f32 / 8.0).powi(2)).exp()).collect();
        let total: f32 = bell.iter().sum();
        let mirror = |i: i32| { let i = i.rem_euclid(2 * (C - 1)); (if i < C { i } else { 2 * (C - 1) - i }) as usize };
        let pass = |src: &[f32]| -> Vec<f32> { // blur along x, then turn
            (0..C * C).map(|i| (-24..=24).map(|k| src[(i % C * C) as usize + mirror(i / C + k)] * bell[(k + 24) as usize]).sum::<f32>() / total).collect()
        };
        let soft = pass(&pass(&small));
        let mean = soft.iter().sum::<f32>() / soft.len() as f32;
        let soft = Rgb32FImage::from_fn(C as u32, C as u32, |x, y| Rgb([soft[(y * C as u32 + x) as usize]; 3]));
        let soft = imageops::resize(&soft, side as u32, side as u32, FilterType::CatmullRom);
        img.par_iter_mut().zip(soft.as_raw().par_chunks(3)).for_each(|(p, s)| {
            let gain = (mean / s[0].max(1e-3)).clamp(0.25, 4.0).powf(even as f32);
            *p = p.map(|x| x * gain);
        });
    }
    let img = join(&img, side, n, false);
    let img = flip(&join(&flip(&img, n), side, n, true), n);
    std::array::from_fn(|k| img.par_iter().map(|p| p[k].clamp(0.0, 1.0)).collect())
}
