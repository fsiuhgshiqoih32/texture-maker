//! The drawing engine. A material becomes a graph of small steps, and this file runs it.
//!
//! * Everything lives on a torus: coordinates wrap at 0 and 1, so what comes out has no seam.
//! * Sizes are fractions of the tile, never pixels, so a small preview shows the same texture as
//!   a large export.
//! * Steps that look at one pixel at a time run together in short strips that fit the processor
//!   cache. Steps that need a whole picture (blur, coverage) split the work into stages.

use crate::rng::Rng;
use crate::whole;
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub type Field = Arc<Vec<f32>>;

/// Pixels handled at a time.
const STRIP: usize = 512;

/// The drawing was given up because its settings are out of date.
#[derive(Debug)]
pub struct Stopped;

// ------------------------------------------------------------------ the graph

/// One number per pixel: either the same everywhere, or output `.1` of node `.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum S {
    C(f64),
    N(u32, u8),
}

impl Default for S { fn default() -> S { S::C(0.0) } }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Un { Neg, Not, Abs, Floor, Ceil, Round, Sqrt, Exp, Ln, Sin, Cos, Tan, Atan, Tanh, Asin, Sign, Square, ToLinear, ToSrgb }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bin { Add, Sub, Mul, Div, Mod, Pow, Min, Max, Lt, Le, Gt, Ge, Eq, Ne, And, Or, Atan2, Hypot }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tri { Lerp, Smooth, Clamp, Select }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stat { Min, Max, Mean, Deviation }

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// 0 = u, 1 = v
    Coord(u8),
    Un(Un),
    Bin(Bin),
    Tri(Tri),
    /// args u, v
    Noise { tag: String, fx: u32, fy: u32, octaves: u32, gain: f64 },
    /// args u, v; gives near, edge, id, x, y
    Cells { tag: String, nx: u32, ny: u32, jitter: f64, edges: bool },
    /// A random number per whole-number id. arg id
    PerId { tag: String, skip: u64 },
    /// A curve through evenly spaced points between lo and hi. arg x
    Curve { points: Arc<Vec<f32>>, lo: f32, hi: f32 },
    /// Read a finished picture somewhere else. args field, u, v
    At,
    /// Ready numbers, one per scattered piece.
    Data(Field, u64),
    // From here on: steps that need or make a whole picture.
    Blur { sx: f64, sy: f64 },
    Drip { length: f64 },
    Slope { down: bool },
    Quantile { q: f64 },
    Stat(Stat),
    Strokes { tag: String, count: u32, length: f64, width: f64, angle: f64, spread: f64, curve: f64 },
    /// args: whole::PIECE per layer
    Pile { layers: u32 },
    Photo { path: String, stamp: u64, zoom: f64, even: f64 },
    Hand(Arc<Vec<crate::hand::Stroke>>),
}

impl Op {
    fn whole(&self) -> bool {
        matches!(self, Op::Blur { .. } | Op::Drip { .. } | Op::Slope { .. } | Op::Quantile { .. } | Op::Stat(_)
            | Op::Strokes { .. } | Op::Pile { .. } | Op::Photo { .. } | Op::Hand(_))
    }
    fn single(&self) -> bool {
        matches!(self, Op::Quantile { .. } | Op::Stat(_))
    }
    /// Worth keeping instead of working out again.
    fn heavy(&self) -> bool {
        matches!(self, Op::Noise { .. } | Op::Cells { .. })
    }
    fn outs(&self) -> u8 {
        match self {
            Op::Cells { .. } => 5,
            Op::Pile { .. } => whole::PILE_OUT as u8,
            Op::Photo { .. } => 3,
            _ => 1,
        }
    }
    fn mark(&self, h: &mut impl Hasher) {
        std::mem::discriminant(self).hash(h);
        let mut f = |xs: &[f64]| xs.iter().for_each(|x| x.to_bits().hash(h));
        match self {
            Op::Coord(a) => a.hash(h),
            Op::Un(a) => a.hash(h),
            Op::Bin(a) => a.hash(h),
            Op::Tri(a) => a.hash(h),
            Op::Stat(a) => a.hash(h),
            Op::Noise { tag, fx, fy, octaves, gain } => { f(&[*gain]); (tag, fx, fy, octaves).hash(h) }
            Op::Cells { tag, nx, ny, jitter, edges } => { f(&[*jitter]); (tag, nx, ny, edges).hash(h) }
            Op::PerId { tag, skip } => (tag, skip).hash(h),
            Op::Curve { points, lo, hi } => { points.iter().chain([lo, hi]).for_each(|x| x.to_bits().hash(h)) }
            Op::Data(_, mark) => mark.hash(h),
            Op::Blur { sx, sy } => f(&[*sx, *sy]),
            Op::Drip { length } => f(&[*length]),
            Op::Slope { down } => down.hash(h),
            Op::Quantile { q } => f(&[*q]),
            Op::Strokes { tag, count, length, width, angle, spread, curve } => {
                f(&[*length, *width, *angle, *spread, *curve]);
                (tag, count).hash(h)
            }
            Op::Pile { layers } => layers.hash(h),
            Op::Photo { path, stamp, zoom, even } => { f(&[*zoom, *even]); (path, stamp).hash(h) }
            Op::Hand(list) => crate::hand::write(list).hash(h),
            Op::At => {}
        }
    }
}

pub struct Node {
    pub op: Op,
    pub args: Vec<S>,
    hash: u64,
    /// How many whole-picture steps come before this one.
    level: u32,
    /// 0 = the pixels; others are sets of scattered pieces.
    pub domain: u32,
}

pub struct Graph {
    pub n: usize,
    pub seed: u32,
    pub nodes: Vec<Node>,
    seen: HashMap<u64, u32>,
    /// How many values each domain has. The first is the picture.
    pub domains: Vec<usize>,
}

pub fn hash_of(x: impl Hash) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

impl Graph {
    pub fn new(n: usize, seed: u32) -> Graph {
        Graph { n, seed, nodes: vec![], seen: HashMap::new(), domains: vec![n * n] }
    }

    fn info(&self, s: S) -> (u32, u32) {
        match s {
            S::C(_) => (0, 0),
            S::N(i, _) => { let n = &self.nodes[i as usize]; (n.level, n.domain) }
        }
    }

    pub fn domain(&self, s: S) -> u32 {
        self.info(s).1
    }

    /// Add a step, or find the same one if it is already there.
    pub fn add(&mut self, op: Op, args: Vec<S>, domain: u32) -> S {
        let mut h = std::hash::DefaultHasher::new();
        (self.n, self.seed, domain, self.domains[domain as usize]).hash(&mut h);
        op.mark(&mut h);
        for a in &args {
            match a {
                S::C(x) => (0u8, x.to_bits()).hash(&mut h),
                S::N(i, port) => (1u8, self.nodes[*i as usize].hash, port).hash(&mut h),
            }
        }
        let hash = h.finish();
        if let Some(i) = self.seen.get(&hash) {
            return S::N(*i, 0);
        }
        let level = args.iter().enumerate()
            .map(|(k, a)| self.info(*a).0 + (op.whole() || op == Op::At && k == 0) as u32).max().unwrap_or(0)
            .max(op.whole() as u32);
        let id = self.nodes.len() as u32;
        self.nodes.push(Node { op, args, hash, level, domain });
        self.seen.insert(hash, id);
        S::N(id, 0)
    }

    fn join(&self, args: &[S]) -> u32 {
        args.iter().map(|a| self.info(*a).1).max().unwrap_or(0)
    }

    pub fn un(&mut self, op: Un, a: S) -> S {
        match a {
            S::C(x) => S::C(un64(op, x)),
            _ => { let d = self.join(&[a]); self.add(Op::Un(op), vec![a], d) }
        }
    }

    pub fn bin(&mut self, op: Bin, a: S, b: S) -> S {
        use Bin::*;
        match (op, a, b) {
            (_, S::C(x), S::C(y)) => return S::C(bin64(op, x, y)),
            (Add | Sub, _, S::C(0.0)) | (Mul | Div, _, S::C(1.0)) | (Pow, _, S::C(1.0)) => return a,
            (Add, S::C(0.0), _) | (Mul, S::C(1.0), _) => return b,
            (Mul, S::C(0.0), _) | (Mul, _, S::C(0.0)) => return S::C(0.0),
            (Pow, _, S::C(2.0)) => return self.un(Un::Square, a),
            (Pow, _, S::C(0.5)) => return self.un(Un::Sqrt, a),
            _ => {}
        }
        let d = self.join(&[a, b]);
        self.add(Op::Bin(op), vec![a, b], d)
    }

    pub fn tri(&mut self, op: Tri, a: S, b: S, c: S) -> S {
        match (op, a, b, c) {
            (_, S::C(x), S::C(y), S::C(z)) => return S::C(tri64(op, x, y, z)),
            (Tri::Lerp, _, _, S::C(0.0)) => return a,
            (Tri::Lerp, _, _, S::C(1.0)) => return b,
            (Tri::Select, S::C(x), ..) => return if x != 0.0 { b } else { c },
            _ if op != Tri::Smooth && op != Tri::Clamp && b == c && op == Tri::Select => return b,
            _ => {}
        }
        let d = self.join(&[a, b, c]);
        self.add(Op::Tri(op), vec![a, b, c], d)
    }
}

pub fn un64(op: Un, x: f64) -> f64 {
    match op {
        Un::Neg => -x,
        Un::Not => (x == 0.0) as u8 as f64,
        Un::Abs => x.abs(),
        Un::Floor => x.floor(),
        Un::Ceil => x.ceil(),
        Un::Round => x.round_ties_even(),
        Un::Sqrt => x.max(0.0).sqrt(),
        Un::Exp => x.exp(),
        Un::Ln => x.max(1e-30).ln(),
        Un::Sin => x.sin(),
        Un::Cos => x.cos(),
        Un::Tan => x.tan(),
        Un::Atan => x.atan(),
        Un::Tanh => x.tanh(),
        Un::Asin => x.clamp(-1.0, 1.0).asin(),
        Un::Sign => if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 },
        Un::Square => x * x,
        Un::ToLinear => if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) },
        Un::ToSrgb => { let x = x.clamp(0.0, 1.0); if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 } }
    }
}

pub fn bin64(op: Bin, a: f64, b: f64) -> f64 {
    let yes = |x: bool| x as u8 as f64;
    match op {
        Bin::Add => a + b,
        Bin::Sub => a - b,
        Bin::Mul => a * b,
        Bin::Div => a / b,
        Bin::Mod => a - (a / b).floor() * b,
        Bin::Pow => a.powf(b),
        Bin::Min => a.min(b),
        Bin::Max => a.max(b),
        Bin::Lt => yes(a < b),
        Bin::Le => yes(a <= b),
        Bin::Gt => yes(a > b),
        Bin::Ge => yes(a >= b),
        Bin::Eq => yes(a == b),
        Bin::Ne => yes(a != b),
        Bin::And => yes(a != 0.0 && b != 0.0),
        Bin::Or => yes(a != 0.0 || b != 0.0),
        Bin::Atan2 => a.atan2(b),
        Bin::Hypot => a.hypot(b),
    }
}

pub fn tri64(op: Tri, a: f64, b: f64, c: f64) -> f64 {
    match op {
        Tri::Lerp => a + (b - a) * c,
        Tri::Smooth => { let t = ((c - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }
        Tri::Clamp => a.max(b).min(c),
        Tri::Select => if a != 0.0 { b } else { c },
    }
}

// ----------------------------------------------------------------- live memory

/// Finished steps from earlier drawings, so a moved slider only redoes what it changes.
pub struct Memory {
    limit: usize,
    inner: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    size: usize,
    clock: u64,
    items: HashMap<(u64, u8), (u64, Field)>,
}

impl Memory {
    pub fn new(limit: usize) -> Memory {
        Memory { limit, inner: Mutex::default() }
    }

    fn get(&self, key: (u64, u8)) -> Option<Field> {
        let mut m = self.inner.lock().unwrap();
        m.clock += 1;
        let now = m.clock;
        m.items.get_mut(&key).map(|kept| { kept.0 = now; kept.1.clone() })
    }

    fn put(&self, key: (u64, u8), field: Field) {
        let mut m = self.inner.lock().unwrap();
        m.clock += 1;
        m.size += field.len() * 4;
        let now = m.clock;
        if let Some((_, old)) = m.items.insert(key, (now, field)) {
            m.size -= old.len() * 4;
        }
        while m.size > self.limit {
            let Some(oldest) = m.items.iter().min_by_key(|(_, v)| v.0).map(|(k, _)| *k) else { break };
            let (_, old) = m.items.remove(&oldest).unwrap();
            m.size -= old.len() * 4;
        }
    }

    pub fn bytes(&self) -> usize {
        self.inner.lock().unwrap().size
    }
}

/// How to run: an optional memory, and an optional flag that gives up the work.
#[derive(Clone, Copy, Default)]
pub struct Live<'a> {
    pub memory: Option<&'a Memory>,
    pub stop: Option<&'a AtomicBool>,
}

impl Live<'_> {
    pub fn check(&self) -> Result<(), Stopped> {
        if self.stop.is_some_and(|s| s.load(Ordering::Relaxed)) { Err(Stopped) } else { Ok(()) }
    }
}

// ------------------------------------------------------------ prepared numbers

/// Random tables are the same for every drawing with that seed, so they are kept.
struct Tables {
    size: usize,
    items: HashMap<(u32, String, usize, u8), Field>,
}
static TABLES: Mutex<Option<Tables>> = Mutex::new(None);

fn table(seed: u32, tag: &str, count: usize, kind: u8, make: impl FnOnce() -> Vec<f32>) -> Field {
    let key = (seed, tag.to_string(), count, kind);
    if let Some(t) = TABLES.lock().unwrap().get_or_insert_with(|| Tables { size: 0, items: HashMap::new() }).items.get(&key) {
        return t.clone();
    }
    let made = Arc::new(make());
    let mut guard = TABLES.lock().unwrap();
    let t = guard.as_mut().unwrap();
    if t.size > 256 << 20 {
        *t = Tables { size: 0, items: HashMap::new() };
    }
    t.size += made.len() * 4;
    t.items.insert(key, made.clone());
    made
}

const IDS: usize = 1 << 16;

struct Octave {
    fx: i32,
    fy: i32,
    amp: f32,
    grad: Field,
}

enum Ready {
    Nothing,
    Noise(Vec<Octave>),
    Cells(Field),
    Table(Field),
    Field(Field),
}

/// Standard deviation of one octave of unit-gradient Perlin noise.
const PERLIN: f64 = 0.2163;

fn octaves(n: usize, seed: u32, tag: &str, fx: u32, fy: u32, count: u32, gain: f64) -> Vec<Octave> {
    let (mut amp, mut power, mut list) = (1.0, 0.0, vec![]);
    for i in 0..count {
        // Octaves too fine for this resolution are left out, not aliased.
        let f = (fx.max(fy) as f64) * (1u64 << i) as f64;
        let fade = ((0.55 * n as f64 - f) / (0.2 * n as f64)).clamp(0.0, 1.0);
        if i > 0 && fade <= 0.0 {
            break;
        }
        power += amp * amp;
        if fade > 0.0 {
            list.push((i, amp * fade));
        }
        amp *= gain;
    }
    let scale = 1.0 / (3.0 * PERLIN * f64::sqrt(power));
    list.into_par_iter().map(|(i, amp)| {
        let (fx, fy) = ((fx as usize) << i, (fy as usize) << i);
        let grad = table(seed, &format!("{tag}/{i}"), fx * fy, 0, || {
            let mut r = Rng::new(seed, &format!("{tag}/{i}"));
            (0..fx * fy).flat_map(|_| { let (s, c) = (r.next() * std::f64::consts::TAU).sin_cos(); [c as f32, s as f32] }).collect()
        });
        Octave { fx: fx as i32, fy: fy as i32, amp: (amp * scale) as f32, grad }
    }).collect()
}

#[inline(always)]
fn wrap(i: i32, n: i32) -> i32 {
    if (i as u32) < n as u32 { i } else { i.rem_euclid(n) }
}

fn perlin(out: &mut [f32], u: &[f32], v: &[f32], o: &Octave) {
    let (fx, fy, grad) = (o.fx as f32, o.fy as f32, &o.grad[..]);
    for ((out, &u), &v) in out.iter_mut().zip(u).zip(v) {
        let (x, y) = (u * fx, v * fy);
        let (x0, y0) = (x.floor(), y.floor());
        let (xf, yf) = (x - x0, y - y0);
        let (x0, y0) = (wrap(x0 as i32, o.fx), wrap(y0 as i32, o.fy));
        let x1 = if x0 + 1 == o.fx { 0 } else { x0 + 1 };
        let y1 = if y0 + 1 == o.fy { 0 } else { y0 + 1 };
        let corner = |ix: i32, iy: i32, dx: f32, dy: f32| {
            let k = (iy * o.fx + ix) as usize * 2;
            let g = &grad[k..k + 2];
            g[0] * dx + g[1] * dy
        };
        let sx = xf * xf * xf * (xf * (xf * 6.0 - 15.0) + 10.0);
        let sy = yf * yf * yf * (yf * (yf * 6.0 - 15.0) + 10.0);
        let (a, b) = (corner(x0, y0, xf, yf), corner(x1, y0, xf - 1.0, yf));
        let (c, d) = (corner(x0, y1, xf, yf - 1.0), corner(x1, y1, xf - 1.0, yf - 1.0));
        let (top, bot) = (a + (b - a) * sx, c + (d - c) * sx);
        *out += o.amp * (top + (bot - top) * sy);
    }
}

fn cells(out: [&mut [f32]; 5], u: &[f32], v: &[f32], nx: i32, ny: i32, points: &[f32], edges: bool) {
    let [near, edge, ident, ox, oy] = out;
    for i in 0..u.len() {
        let (x, y) = (u[i] * nx as f32, v[i] * ny as f32);
        let (xi, yi) = (x.floor(), y.floor());
        let (xf, yf) = (x - xi, y - yi);
        let cols: [i32; 5] = std::array::from_fn(|k| wrap(xi as i32 + k as i32 - 2, nx));
        let rows: [i32; 5] = std::array::from_fn(|k| wrap(yi as i32 + k as i32 - 2, ny) * nx);
        let at = |i: usize, j: usize| {
            let k = (rows[j] + cols[i]) as usize;
            let p = &points[2 * k..2 * k + 2];
            (i as f32 - 2.0 + p[0] - xf, j as f32 - 2.0 + p[1] - yf, k)
        };
        let (mut best, mut bx, mut by, mut id) = (1e9f32, 0.0, 0.0, 0);
        for j in 1..4 {
            for i in 1..4 {
                let (dx, dy, k) = at(i, j);
                let d = dx * dx + dy * dy;
                if d < best {
                    (best, bx, by, id) = (d, dx, dy, k);
                }
            }
        }
        near[i] = best.sqrt();
        ident[i] = id as f32;
        (ox[i], oy[i]) = (-bx, -by);
        edge[i] = near[i];
        if edges {
            let mut e = 1e9f32;
            for j in 0..5 {
                for i in 0..5 {
                    let (dx, dy, _) = at(i, j);
                    let (ex, ey) = (dx - bx, dy - by);
                    let len = (ex * ex + ey * ey).sqrt();
                    if len > 1e-4 {
                        e = e.min((0.5 * (bx + dx) * ex + 0.5 * (by + dy) * ey) / len);
                    }
                }
            }
            edge[i] = e;
        }
    }
}

/// Wrapping, smooth lookup in a finished picture.
#[inline]
pub fn sample(field: &[f32], n: usize, u: f32, v: f32) -> f32 {
    let (x, y) = (u * n as f32 - 0.5, v * n as f32 - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let m = n as i32;
    let (x0, y0) = (wrap(x0 as i32, m), wrap(y0 as i32, m));
    let x1 = if x0 + 1 == m { 0 } else { x0 + 1 } as usize;
    let y1 = if y0 + 1 == m { 0 } else { y0 + 1 } as usize;
    let (x0, y0) = (x0 as usize, y0 as usize);
    let g = |x: usize, y: usize| field[y * n + x];
    let (a, b, c, d) = (g(x0, y0), g(x1, y0), g(x0, y1), g(x1, y1));
    let (top, bot) = (a + (b - a) * fx, c + (d - c) * fx);
    top + (bot - top) * fy
}

// ------------------------------------------------------------------- running

#[derive(Clone, Copy)]
enum Arg {
    C(f32),
    Slot(u32),
}

struct Step<'g> {
    op: &'g Op,
    args: Vec<Arg>,
    out: Vec<u32>,
    ready: Ready,
}

#[derive(Clone, Copy)]
struct Target(*mut f32);
unsafe impl Sync for Target {}
unsafe impl Send for Target {}

pub struct Run<'g> {
    g: &'g Graph,
    live: Live<'g>,
    fields: HashMap<(u32, u8), Field>,
    singles: HashMap<u32, f64>,
}

impl<'g> Run<'g> {
    /// Work out the given values as full pictures.
    pub fn all(g: &'g Graph, wanted: &[S], live: Live<'g>) -> Result<Vec<Field>, Stopped> {
        let mut run = Run { g, live, fields: HashMap::new(), singles: HashMap::new() };
        let last = wanted.iter().map(|s| g.info(*s).0).max().unwrap_or(0);

        // What each stage must leave behind for later ones.
        let mut leave: Vec<Vec<(u32, u8)>> = vec![vec![]; last as usize + 1];
        let mut whole: Vec<Vec<u32>> = vec![vec![]; last as usize + 1];
        let mut seen = vec![false; g.nodes.len()];
        let mut todo: Vec<u32> = wanted.iter().filter_map(|s| if let S::N(i, _) = s { Some(*i) } else { None }).collect();
        while let Some(i) = todo.pop() {
            if std::mem::replace(&mut seen[i as usize], true) {
                continue;
            }
            let node = &g.nodes[i as usize];
            if node.op.whole() {
                whole[node.level as usize].push(i);
                if run.remember(i) {
                    continue;
                }
            }
            for (k, a) in node.args.iter().enumerate() {
                if let S::N(j, port) = *a {
                    todo.push(j);
                    let from = &g.nodes[j as usize];
                    if (node.op.whole() || node.op == Op::At && k == 0) && !from.op.whole() {
                        leave[from.level as usize].push((j, port));
                    }
                }
            }
        }
        let ends: Vec<(u32, u8)> = wanted.iter().filter_map(|s| match s {
            S::N(i, p) if !g.nodes[*i as usize].op.whole() => Some((*i, *p)),
            _ => None,
        }).collect();
        leave[last as usize].extend(ends);

        // Heavy steps that more than one stage reads are kept from their first use to their last.
        let mut uses: HashMap<u32, (usize, usize)> = HashMap::new();
        let mut last_read: HashMap<u32, usize> = HashMap::new();
        for (s, targets) in leave.iter().enumerate() {
            for i in run.below(targets.iter().map(|t| t.0)) {
                if g.nodes[i as usize].op.heavy() {
                    uses.entry(i).or_insert((s, s)).1 = s;
                }
                for a in &g.nodes[i as usize].args {
                    if let S::N(j, _) = a { last_read.insert(*j, s); }
                }
            }
        }
        for (s, list) in whole.iter().enumerate() {
            for i in list {
                for a in &g.nodes[*i as usize].args {
                    if let S::N(j, _) = a { let e = last_read.entry(*j).or_insert(s); *e = (*e).max(s); }
                }
            }
        }
        let final_ones: Vec<u32> = wanted.iter().filter_map(|s| if let S::N(i, _) = s { Some(*i) } else { None }).collect();

        for s in 0..=last as usize {
            for &i in &whole[s] {
                run.live.check()?;
                run.do_whole(i)?;
            }
            let mut targets = std::mem::take(&mut leave[s]);
            for (&i, &(first, end)) in &uses {
                if first == s && (end > s || live.memory.is_some()) {
                    targets.extend((0..g.nodes[i as usize].op.outs()).map(|p| (i, p)));
                }
            }
            targets.sort();
            targets.dedup();
            targets.retain(|t| !run.fields.contains_key(t));
            let domains: std::collections::BTreeSet<u32> = targets.iter().map(|t| g.nodes[t.0 as usize].domain).collect();
            for d in domains {
                let mine: Vec<_> = targets.iter().copied().filter(|t| g.nodes[t.0 as usize].domain == d).collect();
                run.stage(&mine, d)?;
            }
            // Let go of pictures nobody reads any more.
            run.fields.retain(|(i, _), _| final_ones.contains(i) || last_read.get(i).is_some_and(|l| *l > s));
        }
        Ok(wanted.iter().map(|w| run.full(*w)).collect())
    }

    fn full(&self, s: S) -> Field {
        let one = |x: f64| Arc::new(vec![x as f32; self.g.domains[0]]);
        match s {
            S::C(x) => one(x),
            S::N(i, _) if self.singles.contains_key(&i) => one(self.singles[&i]),
            S::N(i, p) => self.fields[&(i, p)].clone(),
        }
    }

    /// Fetch a step from the live memory.
    fn remember(&mut self, i: u32) -> bool {
        let Some(m) = self.live.memory else { return false };
        let node = &self.g.nodes[i as usize];
        let kept: Option<Vec<Field>> = (0..node.op.outs()).map(|p| m.get((node.hash, p))).collect();
        let Some(kept) = kept else { return false };
        if node.op.single() {
            self.singles.insert(i, kept[0][0] as f64);
        } else {
            self.fields.extend(kept.into_iter().enumerate().map(|(p, f)| ((i, p as u8), f)));
        }
        true
    }

    fn keep(&self, i: u32, p: u8, f: &Field) {
        if let Some(m) = self.live.memory {
            m.put((self.g.nodes[i as usize].hash, p), f.clone());
        }
    }

    /// The pixel steps needed for these, inputs first. Finished pictures end the search.
    fn below(&self, from: impl Iterator<Item = u32>) -> Vec<u32> {
        let mut state: HashMap<u32, bool> = HashMap::new();
        let mut order = vec![];
        let mut stack: Vec<(u32, bool)> = from.map(|i| (i, false)).collect();
        while let Some((i, done)) = stack.pop() {
            if done {
                order.push(i);
                continue;
            }
            if state.insert(i, true).is_some() || self.g.nodes[i as usize].op.whole() {
                continue;
            }
            stack.push((i, true));
            if self.fields.contains_key(&(i, 0)) {
                continue;
            }
            let node = &self.g.nodes[i as usize];
            for (k, a) in node.args.iter().enumerate() {
                if let S::N(j, _) = a && !(node.op == Op::At && k == 0) {
                    stack.push((*j, false));
                }
            }
        }
        order
    }

    fn do_whole(&mut self, i: u32) -> Result<(), Stopped> {
        if self.fields.contains_key(&(i, 0)) || self.singles.contains_key(&i) {
            return Ok(());
        }
        let node = &self.g.nodes[i as usize];
        let n = self.g.n;
        let input = |k: usize| self.full(node.args[k]);
        let made: Vec<Field> = match &node.op {
            Op::Blur { sx, sy } => vec![Arc::new(whole::blur(&input(0), n, *sx, *sy))],
            Op::Drip { length } => vec![Arc::new(whole::drip(&input(0), n, *length))],
            Op::Slope { down } => vec![Arc::new(whole::slope(&input(0), n, *down))],
            Op::Quantile { q } => vec![Arc::new(vec![whole::quantile(&input(0), n, *q)])],
            Op::Stat(s) => vec![Arc::new(vec![whole::stat(&input(0), *s)])],
            Op::Strokes { tag, count, length, width, angle, spread, curve } =>
                vec![Arc::new(whole::strokes(n, self.g.seed, tag, *count, *length, *width, *angle, *spread, *curve))],
            Op::Hand(list) => vec![Arc::new(crate::hand::draw(n, list))],
            Op::Pile { layers } => {
                let layers: Vec<whole::Layer> = (0..*layers as usize).map(|l| {
                    let args = &node.args[l * whole::PIECE..][..whole::PIECE];
                    let count = args.iter().map(|a| self.g.domain(*a)).max().filter(|d| *d > 0).map_or(0, |d| self.g.domains[d as usize]);
                    args.iter().map(|a| match *a {
                        S::C(x) => Arc::new(vec![x as f32; count]),
                        S::N(j, _) if self.singles.contains_key(&j) => Arc::new(vec![self.singles[&j] as f32; count]),
                        S::N(j, p) => self.fields[&(j, p)].clone(),
                    }).collect()
                }).collect();
                whole::pile(n, &layers, self.live)?.into_iter().map(Arc::new).collect()
            }
            Op::Photo { path, zoom, even, .. } => crate::photo::seamless(path, n, *zoom, *even).into_iter().map(Arc::new).collect(),
            _ => unreachable!(),
        };
        for (p, f) in made.iter().enumerate() {
            self.keep(i, p as u8, f);
        }
        if node.op.single() {
            self.singles.insert(i, made[0][0] as f64);
        } else {
            self.fields.extend(made.into_iter().enumerate().map(|(p, f)| ((i, p as u8), f)));
        }
        Ok(())
    }

    /// Run the pixel steps for these targets, strip by strip, on every processor core.
    fn stage(&mut self, targets: &[(u32, u8)], domain: u32) -> Result<(), Stopped> {
        let g = self.g;
        for i in targets.iter().map(|t| t.0).collect::<Vec<_>>() {
            if g.nodes[i as usize].op.heavy() && !self.fields.contains_key(&(i, 0)) {
                self.remember(i);
            }
        }
        let targets: Vec<_> = targets.iter().copied().filter(|t| !self.fields.contains_key(t)).collect();
        if targets.is_empty() {
            return Ok(());
        }
        let order = self.below(targets.iter().map(|t| t.0));
        let mut last: HashMap<u32, usize> = HashMap::new();
        for (at, i) in order.iter().enumerate() {
            last.insert(*i, at);
            if !self.fields.contains_key(&(*i, 0)) {
                for a in &g.nodes[*i as usize].args {
                    if let S::N(j, _) = a { last.insert(*j, at); }
                }
            }
        }
        let held: std::collections::HashSet<u32> = targets.iter().map(|t| t.0).collect();

        // Give every value a slot, and reuse slots once their value is no longer read.
        let (mut slots, mut free, mut count) = (HashMap::<(u32, u8), u32>::new(), Vec::<u32>::new(), 0u32);
        let mut steps: Vec<Step> = vec![];
        let mut take = |free: &mut Vec<u32>| free.pop().unwrap_or_else(|| { count += 1; count - 1 });
        for (at, &i) in order.iter().enumerate() {
            let node = &g.nodes[i as usize];
            // Finished pictures come in through a step of their own.
            let mut load = |key: (u32, u8), slots: &mut HashMap<(u32, u8), u32>, free: &mut Vec<u32>, steps: &mut Vec<Step<'g>>| {
                *slots.entry(key).or_insert_with(|| {
                    let out = take(free);
                    steps.push(Step { op: &Op::Coord(9), args: vec![], out: vec![out], ready: Ready::Field(self.fields[&key].clone()) });
                    out
                })
            };
            if self.fields.contains_key(&(i, 0)) {
                continue; // read on demand, port by port
            }
            let mut args = vec![];
            for (k, a) in node.args.iter().enumerate() {
                args.push(match *a {
                    S::C(x) => Arg::C(x as f32),
                    S::N(..) if node.op == Op::At && k == 0 => Arg::C(0.0),
                    S::N(j, _) if self.singles.contains_key(&j) => Arg::C(self.singles[&j] as f32),
                    S::N(j, p) if self.fields.contains_key(&(j, p)) => Arg::Slot(load((j, p), &mut slots, &mut free, &mut steps)),
                    S::N(j, p) => Arg::Slot(slots[&(j, p)]),
                });
            }
            let out: Vec<u32> = (0..node.op.outs()).map(|_| take(&mut free)).collect();
            slots.extend(out.iter().enumerate().map(|(p, s)| ((i, p as u8), *s)));
            let ready = match &node.op {
                Op::Noise { tag, fx, fy, octaves: count, gain } => Ready::Noise(octaves(g.n, g.seed, tag, *fx, *fy, *count, *gain)),
                Op::Cells { tag, nx, ny, jitter, .. } => {
                    let cells = (nx * ny) as usize;
                    let raw = table(g.seed, tag, cells, 1, || { let mut r = Rng::new(g.seed, tag); (0..2 * cells).map(|_| r.next() as f32).collect() });
                    let place = |x: f32| (0.5 + (x as f64 - 0.5) * jitter) as f32;
                    Ready::Cells(Arc::new((0..cells).flat_map(|k| [place(raw[k]), place(raw[cells + k])]).collect()))
                }
                Op::PerId { tag, skip } => Ready::Table(table(g.seed, &format!("{tag}\u{0}{skip}"), IDS, 2, || {
                    let mut r = Rng::new(g.seed, tag).skip(*skip);
                    (0..IDS).map(|_| r.next() as f32).collect()
                })),
                Op::Data(f, _) => Ready::Field(f.clone()),
                Op::At => Ready::Field(self.full(node.args[0])),
                _ => Ready::Nothing,
            };
            steps.push(Step { op: &node.op, args, out, ready });
            for a in &node.args {
                if let S::N(j, _) = a && last.get(j) == Some(&at) && !held.contains(j) {
                    for p in 0..g.nodes[*j as usize].op.outs() {
                        free.extend(slots.remove(&(*j, p)));
                    }
                }
            }
        }
        self.live.check()?;

        let total = g.domains[domain as usize];
        let mut out: Vec<Vec<f32>> = targets.iter().map(|_| vec![0.0; total]).collect();
        let into: Vec<(Target, u32)> = out.iter_mut().zip(&targets).map(|(v, t)| (Target(v.as_mut_ptr()), slots[t])).collect();
        let stop = self.live;
        (0..total.div_ceil(STRIP)).into_par_iter().try_for_each_init(
            || vec![0.0f32; (count as usize + 3) * STRIP],
            |scratch, b| {
                if b % 16 == 0 {
                    stop.check()?;
                }
                let (from, len) = (b * STRIP, STRIP.min(total - b * STRIP));
                for step in &steps {
                    run_step(step, scratch, count, g.n, from, len);
                }
                for (target, slot) in &into {
                    let target = *target;
                    // Every strip writes its own part, so no two threads touch the same number.
                    unsafe { std::ptr::copy_nonoverlapping(scratch.as_ptr().add(*slot as usize * STRIP), target.0.add(from), len) }
                }
                Ok(())
            },
        )?;
        for (t, v) in targets.iter().zip(out) {
            let f = Arc::new(v);
            if g.nodes[t.0 as usize].op.heavy() {
                self.keep(t.0, t.1, &f);
            }
            self.fields.insert(*t, f);
        }
        Ok(())
    }
}

fn run_step(step: &Step, scratch: &mut [f32], spare: u32, n: usize, from: usize, len: usize) {
    let base = scratch.as_mut_ptr();
    // Slots are separate stretches of `scratch`, and an output slot is never also an input.
    let slot = |s: u32| unsafe { std::slice::from_raw_parts_mut(base.add(s as usize * STRIP), len) };
    let arg = |k: usize| -> &[f32] {
        match step.args[k] {
            Arg::Slot(s) => slot(s),
            Arg::C(x) => { let s = slot(spare + k as u32); s.fill(x); s }
        }
    };
    let out = slot(step.out[0]);
    macro_rules! un { ($f:expr) => {{ let a = arg(0); for i in 0..len { out[i] = $f(a[i]); } }}; }
    macro_rules! bin { ($f:expr) => {{ let (a, b) = (&arg(0)[..len], &arg(1)[..len]); for i in 0..len { out[i] = $f(a[i], b[i]); } }}; }
    let yes = |x: bool| if x { 1.0f32 } else { 0.0 };
    match (step.op, &step.ready) {
        (Op::Coord(9), Ready::Field(f)) | (Op::Data(..), Ready::Field(f)) => out.copy_from_slice(&f[from..from + len]),
        (Op::Coord(0), _) => for i in 0..len { out[i] = (((from + i) % n) as f32 + 0.5) / n as f32 },
        (Op::Coord(_), _) => for i in 0..len { out[i] = (((from + i) / n) as f32 + 0.5) / n as f32 },
        (Op::Un(op), _) => match op {
            Un::Neg => un!(|x: f32| -x),
            Un::Not => un!(|x: f32| yes(x == 0.0)),
            Un::Abs => un!(|x: f32| x.abs()),
            Un::Floor => un!(|x: f32| x.floor()),
            Un::Ceil => un!(|x: f32| x.ceil()),
            Un::Round => un!(|x: f32| x.round_ties_even()),
            Un::Sqrt => un!(|x: f32| x.max(0.0).sqrt()),
            Un::Exp => un!(exp),
            Un::Ln => un!(|x: f32| x.max(1e-30).ln()),
            Un::Sin => un!(|x: f32| x.sin()),
            Un::Cos => un!(|x: f32| x.cos()),
            Un::Tan => un!(|x: f32| x.tan()),
            Un::Atan => un!(|x: f32| x.atan()),
            Un::Tanh => un!(|x: f32| x.tanh()),
            Un::Asin => un!(|x: f32| x.clamp(-1.0, 1.0).asin()),
            Un::Sign => un!(|x: f32| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }),
            Un::Square => un!(|x: f32| x * x),
            Un::ToLinear => un!(to_linear),
            Un::ToSrgb => un!(to_srgb),
        },
        (Op::Bin(op), _) => match op {
            Bin::Add => bin!(|a: f32, b: f32| a + b),
            Bin::Sub => bin!(|a: f32, b: f32| a - b),
            Bin::Mul => bin!(|a: f32, b: f32| a * b),
            Bin::Div => bin!(|a: f32, b: f32| a / b),
            Bin::Mod => bin!(|a: f32, b: f32| { let r = a - (a / b).floor() * b; if r >= b { 0.0 } else { r } }),
            Bin::Pow => bin!(|a: f32, b: f32| a.powf(b)),
            Bin::Min => bin!(|a: f32, b: f32| if a < b { a } else { b }),
            Bin::Max => bin!(|a: f32, b: f32| if a > b { a } else { b }),
            Bin::Lt => bin!(|a, b| yes(a < b)),
            Bin::Le => bin!(|a, b| yes(a <= b)),
            Bin::Gt => bin!(|a, b| yes(a > b)),
            Bin::Ge => bin!(|a, b| yes(a >= b)),
            Bin::Eq => bin!(|a, b| yes(a == b)),
            Bin::Ne => bin!(|a, b| yes(a != b)),
            Bin::And => bin!(|a: f32, b: f32| yes(a != 0.0 && b != 0.0)),
            Bin::Or => bin!(|a: f32, b: f32| yes(a != 0.0 || b != 0.0)),
            Bin::Atan2 => bin!(|a: f32, b: f32| a.atan2(b)),
            Bin::Hypot => bin!(|a: f32, b: f32| (a * a + b * b).sqrt()),
        },
        (Op::Tri(op), _) => {
            let (a, b, c) = (&arg(0)[..len], &arg(1)[..len], &arg(2)[..len]);
            match op {
                Tri::Lerp => for i in 0..len { out[i] = a[i] + (b[i] - a[i]) * c[i] },
                Tri::Smooth => for i in 0..len {
                    let t = ((c[i] - a[i]) / (b[i] - a[i])).max(0.0).min(1.0);
                    out[i] = t * t * (3.0 - 2.0 * t);
                },
                Tri::Clamp => for i in 0..len { out[i] = a[i].max(b[i]).min(c[i]) },
                Tri::Select => for i in 0..len { out[i] = if a[i] != 0.0 { b[i] } else { c[i] } },
            }
        }
        (Op::Noise { .. }, Ready::Noise(octaves)) => {
            out.fill(0.0);
            for o in octaves {
                perlin(out, arg(0), arg(1), o);
            }
        }
        (Op::Cells { nx, ny, edges, .. }, Ready::Cells(points)) =>
            cells(std::array::from_fn(|k| slot(step.out[k])), arg(0), arg(1), *nx as i32, *ny as i32, points, *edges),
        (Op::PerId { .. }, Ready::Table(t)) => un!(|x: f32| t[(x as i32 as usize) & (IDS - 1)]),
        (Op::Curve { points, lo, hi }, _) => {
            let (last, scale) = (points.len() - 1, (points.len() - 1) as f32 / (hi - lo));
            un!(|x: f32| {
                let p = ((x - lo) * scale).max(0.0).min(last as f32);
                let i = (p as usize).min(last - 1);
                points[i] + (points[i + 1] - points[i]) * (p - i as f32)
            })
        }
        (Op::At, Ready::Field(f)) => {
            let (u, v) = (arg(1), arg(2));
            for i in 0..len { out[i] = sample(f, n, u[i], v[i]) }
        }
        _ => unreachable!("{:?}", step.op),
    }
}

/// e^x, written so the compiler can do several at once.
#[inline(always)]
pub fn exp(x: f32) -> f32 {
    let x = x.max(-87.0).min(88.0) * std::f32::consts::LOG2_E;
    let i = x.floor();
    let f = x - i;
    let p = 1.0 + f * (0.693_147_2 + f * (0.240_226_5 + f * (0.055_504_11 + f * (0.009_618_129 + f * (0.001_333_36 + f * 0.000_154_035)))));
    p * f32::from_bits((((i as i32) + 127) << 23) as u32)
}

#[inline]
pub fn to_linear(x: f32) -> f32 {
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

#[inline]
pub fn to_srgb(x: f32) -> f32 {
    let x = x.max(0.0).min(1.0);
    if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}
