//! What somebody painted with a brush: kept as strokes, not as a picture. So it is short text, it is
//! sharp at every size, and it goes on across the border of the tile.
//!
//! One stroke is `size soft strength: x y, x y, ...`, and `;` parts them. Everything is in
//! thousandths of the tile, soft and strength are percent. A strength below 0 rubs out. A stroke
//! without places covers the whole tile.

use rayon::prelude::*;

#[derive(Clone, PartialEq, Debug)]
pub struct Stroke {
    /// Half as wide as the stroke, in tiles.
    pub size: f32,
    /// 0 has a sharp border, 1 fades from the middle on.
    pub soft: f32,
    /// How much it covers, 0 to 1. Below 0 it rubs out.
    pub power: f32,
    /// May lie outside of the tile, where a stroke crosses its border.
    pub points: Vec<[f32; 2]>,
}

pub const MOST: usize = 3000;
const MOST_POINTS: usize = 60_000;

/// Up to one digit after the point, and no more than needed.
fn short(x: f32) -> String { let s = format!("{:.1}", x); s.strip_suffix(".0").map(String::from).unwrap_or(s) }

pub fn write(strokes: &[Stroke]) -> String {
    strokes.iter().map(|s| {
        let points: Vec<String> = s.points.iter().map(|p| format!("{} {}", short(p[0] * 1000.0), short(p[1] * 1000.0))).collect();
        format!("{} {} {}:{}{}", short(s.size * 1000.0), short(s.soft * 100.0), short(s.power * 100.0), if points.is_empty() { "" } else { " " }, points.join(", "))
    }).collect::<Vec<_>>().join("; ")
}

pub fn read(text: &str) -> Result<Vec<Stroke>, String> {
    let numbers = |s: &str| s.split_whitespace().map(|x| x.parse::<f32>().ok().filter(|x| x.is_finite())).collect::<Option<Vec<f32>>>();
    let mut total = 0;
    let list = text.split(';').map(str::trim).filter(|s| !s.is_empty()).enumerate().map(|(k, s)| {
        let bad = || format!("stroke {} is not understood. Write \"size soft strength: x y, x y\" in thousandths of the tile, for example \"60 40 100: 200 300, 500 320\"", k + 1);
        let (how, places) = s.split_once(':').ok_or_else(bad)?;
        let how = numbers(how).filter(|h| h.len() == 3).ok_or_else(bad)?;
        let points = places.split(',').map(str::trim).filter(|p| !p.is_empty())
            .map(|p| numbers(p).filter(|p| p.len() == 2).map(|p| [(p[0] / 1000.0).clamp(-20.0, 20.0), (p[1] / 1000.0).clamp(-20.0, 20.0)])).collect::<Option<Vec<_>>>().ok_or_else(bad)?;
        total += points.len();
        Ok(Stroke { size: (how[0] / 1000.0).clamp(0.001, 0.5), soft: (how[1] / 100.0).clamp(0.0, 1.0), power: (how[2] / 100.0).clamp(-1.0, 1.0), points })
    }).collect::<Result<Vec<_>, String>>()?;
    if list.len() > MOST || total > MOST_POINTS { return Err(format!("too much is painted: at most {MOST} strokes and {MOST_POINTS} places")) }
    Ok(list)
}

/// Leave out the places that lie on the way anyway.
pub fn thin(points: &[[f32; 2]], off: f32) -> Vec<[f32; 2]> {
    if points.len() < 3 { return points.to_vec() }
    let (a, b) = (points[0], points[points.len() - 1]);
    let (k, far) = points.iter().enumerate().skip(1).take(points.len() - 2).map(|(k, p)| (k, away(*p, a, b))).fold((0, 0.0), |x, y| if y.1 > x.1 { y } else { x });
    if far <= off { return vec![a, b] }
    let mut left = thin(&points[..=k], off);
    left.pop();
    left.extend(thin(&points[k..], off));
    left
}

/// How far a place is from a line.
fn away(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = d[0] * d[0] + d[1] * d[1];
    let t = if long > 0.0 { ((e[0] * d[0] + e[1] * d[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
    ((e[0] - t * d[0]).powi(2) + (e[1] - t * d[1]).powi(2)).sqrt()
}

/// The strokes as a picture, 0 to 1. A stroke that crosses itself does not get stronger there.
pub fn draw(n: usize, strokes: &[Stroke]) -> Vec<f32> {
    let (size, whole) = (n as f32, n as i64);
    let band = (n / 32).max(8);
    let mut out = vec![0.0f32; n * n];
    out.par_chunks_mut(band * n).enumerate().for_each(|(b, rows)| {
        let (top, high) = ((b * band) as i64, (rows.len() / n) as i64);
        let mut near = vec![f32::INFINITY; rows.len()];
        for s in strokes {
            let to = if s.power < 0.0 { 0.0 } else { 1.0 };
            let power = s.power.abs();
            if s.points.is_empty() { for x in rows.iter_mut() { *x += (to - *x) * power } continue }
            // One pixel of the border is always half covered, so that no size has stairs.
            let (inner, outer) = (s.size * (1.0 - s.soft) - 0.5 / size, s.size + 0.5 / size);
            let reach = outer + 0.5 / size;
            let (mut first, mut last) = (rows.len(), 0);
            for k in 0..s.points.len().max(2) - 1 {
                let (a, c) = (s.points[k], *s.points.get(k + 1).unwrap_or(&s.points[k]));
                let edge = |x: f32, y: f32| ((x.min(y) - reach) * size).floor() as i64;
                let far = |x: f32, y: f32| ((x.max(y) + reach) * size).ceil() as i64;
                let (x0, x1, y0, y1) = (edge(a[0], c[0]), far(a[0], c[0]), edge(a[1], c[1]), far(a[1], c[1]));
                let (d, long) = ([c[0] - a[0], c[1] - a[1]], (c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2));
                let turn = if long > 0.0 { 1.0 / long } else { 0.0 };
                for lap in y0.div_euclid(whole)..=y1.div_euclid(whole) {
                    let shift = lap * whole;
                    for y in y0.max(top + shift)..=y1.min(top + high - 1 + shift) {
                        let ey = (y as f32 + 0.5) / size - a[1];
                        // Only as far to the sides as the stroke reaches in this row.
                        let row = (y - shift - top) as usize * n;
                        (first, last) = (first.min(row), last.max(row + n));
                        let mut x = x0;
                        while x <= x1 {
                            // Up to the border of the tile in one go.
                            let at = x.rem_euclid(whole);
                            let run = (whole - at).min(x1 - x + 1);
                            for (i, p) in near[row + at as usize..][..run as usize].iter_mut().enumerate() {
                                let ex = ((x + i as i64) as f32 + 0.5) / size - a[0];
                                let t = ((ex * d[0] + ey * d[1]) * turn).clamp(0.0, 1.0);
                                let (fx, fy) = (ex - t * d[0], ey - t * d[1]);
                                *p = p.min(fx * fx + fy * fy);
                            }
                            x += run;
                        }
                    }
                }
            }
            if first >= last { continue }
            for (x, d) in rows[first..last].iter_mut().zip(&mut near[first..last]) {
                if *d < outer * outer {
                    let t = ((outer - d.sqrt()) / (outer - inner)).clamp(0.0, 1.0);
                    *x += (to - *x) * power * t * t * (3.0 - 2.0 * t);
                }
                *d = f32::INFINITY;
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[[f32; 2]]) -> Stroke { Stroke { size: 0.05, soft: 0.4, power: 1.0, points: points.to_vec() } }

    #[test]
    fn strokes_survive_being_written_down() {
        let list = vec![line(&[[0.1, 0.2], [0.5123, 1.25]]), Stroke { size: 0.2, soft: 0.0, power: -0.5, points: vec![] }, line(&[[-0.3, 0.9999]])];
        let text = write(&list);
        assert_eq!(text, "50 40 100: 100 200, 512.3 1250; 200 0 -50:; 50 40 100: -300 999.9");
        assert_eq!(write(&read(&text).unwrap()), text);
        assert_eq!(read("").unwrap(), vec![]);
        for bad in ["5", "5 5: 1 2", "5 5 5: 1", "a b c: 1 2", "5 5 5: 1 2 3", "5 5 NaN: 1 2"] { assert!(read(bad).unwrap_err().contains("stroke 1"), "{bad}") }
    }

    #[test]
    fn a_stroke_goes_on_across_the_border() {
        let n = 128;
        let (a, b) = (draw(n, &[line(&[[0.9, 0.5], [1.1, 0.55]])]), draw(n, &[line(&[[-0.1, 0.5], [0.1, 0.55]])]));
        assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-3));
        assert!(a[n / 2 * n] > 0.99 && a[n / 2 * n + n - 1] > 0.99 && a[n / 2 * n + n / 2] == 0.0);
        // A brush wider than the tile covers it, and nothing goes wrong far outside.
        assert!(draw(n, &[Stroke { size: 0.5, soft: 0.0, ..line(&[[5.0, -3.0], [6.0, -3.0]]) }]).iter().filter(|x| **x > 0.9).count() > n * n * 9 / 10);
    }

    #[test]
    fn painting_and_rubbing_out() {
        let n = 128;
        let at = |list: &[Stroke], x: f32, y: f32| draw(n, list)[(y * n as f32) as usize * n + (x * n as f32) as usize];
        let on = line(&[[0.2, 0.5], [0.8, 0.5]]);
        let off = Stroke { power: -1.0, ..line(&[[0.5, 0.2], [0.5, 0.8]]) };
        assert!(at(&[on.clone(), off.clone()], 0.5, 0.5) < 0.01 && at(&[off.clone(), on.clone()], 0.5, 0.5) > 0.99 && at(&[on.clone(), off], 0.25, 0.5) > 0.99);
        // Half strength stays half where a stroke crosses itself, and two strokes add up.
        let half = Stroke { power: 0.5, ..line(&[[0.2, 0.5], [0.8, 0.5], [0.2, 0.5]]) };
        assert!((at(&[half.clone()], 0.5, 0.5) - 0.5).abs() < 0.01 && (at(&[half.clone(), half], 0.5, 0.5) - 0.75).abs() < 0.01);
        assert!((at(&[Stroke { power: 0.3, ..line(&[]) }], 0.1, 0.9) - 0.3).abs() < 1e-4);
    }

    #[test]
    fn every_size_shows_the_same() {
        let list = [line(&[[0.1, 0.1], [0.4, 0.7], [0.95, 0.3]]), Stroke { soft: 0.0, size: 0.004, ..line(&[[0.2, 0.9], [0.9, 0.8]]) }];
        let (a, b) = (draw(256, &list), draw(512, &list));
        let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
        assert!((mean(&a) - mean(&b)).abs() < 0.0015, "{} {}", mean(&a), mean(&b));
        let off = (0..256 * 256).map(|i| { let (x, y) = (i % 256 * 2, i / 256 * 2); (a[i] - (b[y * 512 + x] + b[y * 512 + x + 1] + b[(y + 1) * 512 + x] + b[(y + 1) * 512 + x + 1]) / 4.0).abs() }).fold(0.0, f32::max);
        assert!(off < 0.12, "{off}");
    }

    #[test]
    fn straight_ways_need_few_places() {
        let way: Vec<[f32; 2]> = (0..200).map(|k| [k as f32 / 200.0, if k < 100 { 0.2 } else { 0.2 + (k - 100) as f32 / 200.0 }]).collect();
        let few = thin(&way, 0.0005);
        assert!(few.len() == 3 && few[0] == way[0] && few[2] == way[199], "{few:?}");
    }
}
