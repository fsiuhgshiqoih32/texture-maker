//! Runs a material's code. The code does not touch pixels itself: it builds the graph of steps
//! that `graph.rs` then works out. It can reach nothing but its own controls, so a material from
//! somebody else is safe to open.

use crate::graph::{Bin, Field, Graph, Live, Op, Run, S, Stat, Stopped, Tri, Un, hash_of};
use crate::lang::{Do, Expr, Fault, Func, Kind, Res, Stmt, closest, fault, parse};
use crate::rng::Rng;
use crate::whole;
use rayon::prelude::*;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::sync::{Arc, LazyLock};

#[derive(Clone, Debug)]
pub enum Val {
    S(S),
    V([S; 3]),
    Str(Arc<str>),
    /// Several named results.
    T(Arc<Vec<(&'static str, Val)>>),
    /// Layers of scattered pieces, not drawn yet.
    Pile(Arc<Vec<Vec<S>>>),
}

pub fn num(x: f64) -> Val { Val::S(S::C(x)) }

impl Val {
    fn kind(&self) -> &'static str {
        match self {
            Val::S(S::C(_)) => "a number",
            Val::S(_) => "a field",
            Val::V(_) => "a colour",
            Val::Str(_) => "a text",
            Val::T(_) => "a group of results",
            Val::Pile(_) => "a pile (draw it with draw(...))",
        }
    }
}

/// What the maps are made of when the code has run.
#[derive(Default)]
pub struct Drawn {
    pub color: [Vec<f32>; 3],
    pub rough: Vec<f32>,
    pub metal: Vec<f32>,
    pub height: Vec<f32>,
    pub normal: Option<[Vec<f32>; 3]>,
    pub glow: Option<[Vec<f32>; 3]>,
    pub alpha: Option<Vec<f32>>,
    pub notes: Vec<String>,
}

pub enum Oops {
    Stopped,
    Fault(Fault),
}
impl From<Fault> for Oops { fn from(f: Fault) -> Oops { Oops::Fault(f) } }
impl From<Stopped> for Oops { fn from(_: Stopped) -> Oops { Oops::Stopped } }

/// name, parameters, what it does. `?` marks a parameter that may be left out.
pub struct Sig(pub &'static str, pub &'static str, pub &'static str);

pub const FUNCTIONS: &[(&str, &[Sig])] = &[
    ("Patterns", &[
        Sig("noise", "tag, across, down?=across, octaves?=5, gain?=0.5, u?, v?", "Fractal noise, about -1..1 with an average of 0. `across`/`down` are features per tile; different values stretch it (2, 80 gives long horizontal streaks). More octaves add finer detail; higher gain makes the detail stronger."),
        Sig("ridges", "tag, across, down?=across, octaves?=4, gain?=0.5, sharp?=6, u?, v?", "Thin bright lines, 0..1: veins, creases, wrinkles. Higher `sharp` is thinner."),
        Sig("cells", "tag, across, down?=across, jitter?=0.9, u?, v?", "Irregular cells: pebbles, cracks, scales. Gives .near (distance to the cell's centre, 0 to about 0.8), .edge (distance to its border, 0 to about 0.5), .id (whole number per cell), .x and .y (position from the centre). All of these are in cell widths: divide by `across` for tile widths. jitter 0 is a square grid."),
        Sig("warp", "tag, across, amount, octaves?=3, u?, v?", "Bends coordinates: `a, b = warp(\"w\", 5, 0.03)`, then pass u=a, v=b to other patterns. amount is a tile fraction. Bend the large outlines only; small detail drawn with bent coordinates gets stretched."),
        Sig("strokes", "tag, count, length, width, angle?=0, spread?=PI, curve?=0", "Scratches: tapered lines at random places, 0..1. spread 0 makes all follow the angle (0 = across, PI/2 = down)."),
        Sig("by_hand", "strokes", "What was painted with a brush, 0..1, with no seam. The text holds the strokes, parted by `;`. Each is \"size soft strength: x y, x y, ...\": half its width and its way in thousandths of the tile (0 0 is the upper left corner), soft and strength in percent. \"60 40 100: 200 300, 500 320\" is one stroke to the right. A strength below 0 rubs out, and a stroke without places covers everything."),
        Sig("photo", "picture, zoom?=0, even?=0.7", "The colours of a `picture` control, made seamless. `even` removes shadows and bright corners."),
    ]),
    ("Random numbers", &[
        Sig("per", "id, tag, lo?=0, hi?=1, skip?=0", "One random number for every whole-number id: give each brick or cell its own shade, height or tilt."),
        Sig("rand", "tag, index?=0, lo?=0, hi?=1", "One random number for the whole tile. Use `index` in a loop to get a new one each time."),
    ]),
    ("Masks and filters", &[
        Sig("cover", "field, amount, soft?=0.08", "Mask over the highest `amount` (0..1) of a field, measured by area: cover(f, 0.3) is always 30 % of the tile, whatever the seed. The best way to place rust, moss, wear or snow. To choose whole pieces, use `per(t.id, \"on\") < 0.3` instead: cover would leave a half-covered piece."),
        Sig("blur", "x, radius, down?=radius", "Soft, wrapping blur. The radius is a tile fraction."),
        Sig("drip", "x, length", "Smears downward with a fading tail: water stains and rust runs."),
        Sig("at", "x, u?, v?", "Reads a finished field or colour at other coordinates: shift, mirror, swirl or repeat it. at(x, u + 0.1, v) moves it left. at(x, u - t.x, v - t.y) gives every piece of a pattern t one value, read at its centre (for cells divide .x and .y by `across`). Inside scatter, at(x) reads it where the piece stands."),
        Sig("slope", "x", "How steeply a field rises: .x to the right and .y downward, as rise per tile width. For heights, 1 is a slope of 45 degrees."),
        Sig("lowest", "x", "The lowest value of a field in the whole tile."),
        Sig("highest", "x", "The highest value of a field in the whole tile."),
        Sig("average", "x", "The average of a field over the whole tile."),
        Sig("deviation", "x", "The standard deviation of a field over the whole tile."),
    ]),
    ("Shaping", &[
        Sig("smooth", "lo, hi, x", "0 below lo, 1 above hi, a soft step between. Swap lo and hi to turn it around."),
        Sig("mix", "a, b, t", "a where t is 0, b where t is 1. Works on numbers, fields and colours."),
        Sig("clamp", "x, lo?=0, hi?=1", "Keeps x between lo and hi."),
        Sig("min", "a, b, ...", "The lowest of its values."),
        Sig("max", "a, b, ...", "The highest of its values."),
        Sig("abs", "x", ""), Sig("sign", "x", ""), Sig("floor", "x", ""), Sig("ceil", "x", ""), Sig("round", "x", ""), Sig("frac", "x", "x minus floor(x)."),
        Sig("sqrt", "x", ""), Sig("exp", "x", ""), Sig("ln", "x", ""), Sig("tanh", "x", ""), Sig("sin", "x", ""), Sig("cos", "x", ""), Sig("tan", "x", ""),
        Sig("asin", "x", ""), Sig("atan", "x", ""), Sig("atan2", "y, x", ""), Sig("hypot", "x, y", "sqrt(x*x + y*y)."),
    ]),
    ("Colour", &[
        Sig("rgb", "r, g, b", "A colour from linear light, 0..1 each. Usually write #8a5a33 instead."),
        Sig("ramp", "t, place, color, place, color, ...", "Colour ramp: ramp(t, 0, #201a14, 0.5, #40362b, 1, #6b5c4a)."),
        Sig("tint", "color, value?=1, warmth?=0", "Brighter or darker (value), warmer (+) or cooler (-)."),
        Sig("hue", "color, degrees", "Turns the hue."),
        Sig("saturate", "color, amount", "0 is grey, 1 is unchanged, 2 is twice as strong."),
        Sig("grey", "color", "How bright a colour looks."),
    ]),
    ("Whole surfaces", &[
        Sig("material", "name, seed?=0, ...", "A material of the library as one surface, its controls as named values: `stone = material(\"cobblestone\", moss = 0.2)`. Gives .color .rough .metal .height, and .glow .alpha .normal if it has them. Another `seed` arranges it differently."),
        Sig("surface", "color, rough?=0.7, metal?=0, height?=0, glow?, alpha?, normal?", "Your own colour, roughness and height as one surface."),
        Sig("change", "surface, color?, rough?, metal?, height?, glow?, alpha?", "The same surface with some parts replaced: `change(stone, color = stone.color * 0.7)`."),
        Sig("blend", "under, over, mask, follow?=0", "Lays one surface over another where the mask is 1. follow 1 keeps the shape below (moss, snow, dust), 0 replaces it (another floor). Also takes what draw(...) gives: `blend(ground, p, p.cover)`."),
        Sig("stick", "under, sticker, x?=0.5, y?=0.5, size?=0.4, turn?=0", "Puts a surface once onto another, where its .alpha says so: a bullet hole, a stain, a leaf. x and y are its middle, size is in tile widths, turn in degrees: `wall = stick(wall, material(\"bullet_hole\"), 0.3, 0.6, 0.2)`. Without .alpha it is a whole square, such as a poster."),
        Sig("repeat", "x, times", "Repeats a field, colour or surface a whole number of times across the tile, that much smaller. at(x, u, v) moves or bends a surface too."),
    ]),
    ("Scattered pieces", &[
        Sig("draw", "pile, over?", "Draws what `scatter` made. Gives .cover (0..1), .color, .rough, .height and .normal."),
        Sig("rnd", "lo?=0, hi?=1, tag?", "Inside scatter: a random number for every piece."),
        Sig("same", "lo?=0, hi?=1, tag?", "Inside scatter: a random number shared by the pieces of one group (see each=)."),
        Sig("gauss", "spread?=1, tag?", "Inside scatter: a bell-curve random number around 0 for every piece."),
        Sig("same_gauss", "spread?=1, tag?", "Inside scatter: the same, shared by one group."),
    ]),
];

/// Functions that came later: a material that already has its own function of that name keeps it.
const LATER: [&str; 6] = ["material", "surface", "change", "blend", "stick", "repeat"];

/// The parts of a surface. The first four are always there.
const PARTS: [&str; 7] = ["color", "rough", "metal", "height", "glow", "alpha", "normal"];

/// The parts of a surface as numbers: a colour has three, the others one.
#[derive(Clone, Default)]
struct Skin { color: [S; 3], rough: S, metal: S, height: S, glow: Option<[S; 3]>, alpha: Option<S>, normal: Option<[S; 3]> }

impl Skin {
    fn val(self) -> Val {
        let list = [Some(Val::V(self.color)), Some(Val::S(self.rough)), Some(Val::S(self.metal)), Some(Val::S(self.height)), self.glow.map(Val::V), self.alpha.map(Val::S), self.normal.map(Val::V)];
        Val::T(Arc::new(PARTS.into_iter().zip(list).filter_map(|(n, v)| Some((n, v?))).collect()))
    }
}

fn signature(name: &str) -> Option<&'static Sig> {
    FUNCTIONS.iter().flat_map(|g| g.1).find(|s| s.0 == name)
}

pub const PRELUDE: &str = include_str!("../materials/prelude.material");

static LIBRARY: LazyLock<HashMap<String, Arc<Func>>> = LazyLock::new(|| {
    let p = parse(PRELUDE, true).expect("the built-in functions are valid");
    p.body.iter().filter_map(|s| if let Do::Fn(f) = &s.kind { Some((f.name.clone(), f.clone())) } else { None }).collect()
});

#[derive(Default)]
struct Frame {
    names: HashMap<String, Val>,
    /// The app's own functions must not see names of the material.
    closed: bool,
    /// A scatter block also sees the names around it.
    outer: Option<usize>,
}

struct Pieces {
    /// Which frame the block runs in.
    frame: usize,
    domain: u32,
    tag: String,
    groups: usize,
    each: usize,
    drawn: usize,
}

struct Machine {
    g: Graph,
    /// The last one is where the code is now. The first holds the material's own names.
    frames: Vec<Frame>,
    controls: HashMap<String, Val>,
    functions: HashMap<String, Arc<Func>>,
    outs: HashMap<String, (Val, usize)>,
    pieces: Option<Pieces>,
    piece_total: usize,
    budget: u64,
    /// The materials we are inside of, and what makes their patterns differ from those of others.
    inside: Vec<String>,
    salt: String,
}

const TOO_LONG: &str = "this material takes too many steps. Use fewer or shorter loops";

/// Run the code. This builds the steps, but draws nothing yet.
fn build(body: &[Stmt], controls: HashMap<String, Val>, n: usize, seed: u32) -> Res<Machine> {
    let mut m = Machine {
        g: Graph::new(n, seed), frames: vec![Frame::default()], controls, functions: LIBRARY.clone(),
        outs: HashMap::new(), pieces: None, piece_total: 0, budget: 0, inside: vec![], salt: String::new(),
    };
    m.program(body)?;
    Ok(m)
}

/// Is there a mistake in the code? Nothing is drawn.
pub fn check(body: &[Stmt], controls: HashMap<String, Val>) -> Res<()> { build(body, controls, 256, 1).map(|_| ()) }

/// Pictures of single steps: the final value of names in the code, one field each, or three for a colour.
pub fn look_inside(body: &[Stmt], controls: HashMap<String, Val>, n: usize, seed: u32, names: &[String], live: Live) -> Result<Vec<Vec<Vec<f32>>>, Oops> {
    let mut m = build(body, controls, n, seed)?;
    let mut wanted: Vec<S> = vec![];
    let mut parts = vec![];
    for name in names {
        let (first, part) = name.split_once('.').map_or((name.as_str(), None), |(a, b)| (a, Some(b)));
        let out = m.outs.get(first).map(|o| o.0.clone());
        let v = match m.frames[0].names.get(first).cloned().or(m.controls.get(first).cloned()).or(out) {
            Some(v) => v,
            None => {
                let mut known: Vec<&str> = m.frames[0].names.keys().map(String::as_str).collect();
                known.sort();
                return Err(Fault { line: 0, text: format!("the code has no name {first} to show.{} It has: {}. Names inside functions and scatter blocks cannot be shown", closest(first, known.iter().copied()), known.join(", ")) }.into());
            }
        };
        let v = match (part, &v) {
            (Some(p), Val::T(t)) => t.iter().find(|x| x.0 == p).map(|x| x.1.clone()),
            (Some(p), Val::V(c)) => ["r", "g", "b"].iter().position(|x| *x == p).map(|k| Val::S(c[k])),
            (Some(_), _) => None,
            (None, Val::T(t)) => return Err(Fault { line: 0, text: format!("{first} has several parts. Show one of them: {}", t.iter().map(|p| format!("{first}.{}", p.0)).collect::<Vec<_>>().join(", ")) }.into()),
            _ => Some(v),
        };
        let list = match v {
            Some(Val::S(x)) => vec![x],
            Some(Val::V(c)) => c.to_vec(),
            Some(v) => return Err(Fault { line: 0, text: format!("{name} is {}, which cannot be shown as a picture", v.kind()) }.into()),
            // Nothing said about it means that nothing is see-through.
            None if part == Some("alpha") && matches!(m.frames[0].names.get(first), Some(Val::T(_))) => vec![S::C(1.0)],
            None => return Err(Fault { line: 0, text: format!("{name} does not exist") }.into()),
        };
        parts.push(list.len());
        wanted.extend(list);
    }
    let mut fields = Run::all(&m.g, &wanted, live)?.into_iter();
    m.outs.clear();
    Ok(parts.into_iter().map(|k| fields.by_ref().take(k).map(|f| f.to_vec()).collect()).collect())
}

/// Run the code and draw every map.
pub fn draw(body: &[Stmt], controls: HashMap<String, Val>, n: usize, seed: u32, live: Live) -> Result<Drawn, Oops> {
    let m = build(body, controls, n, seed)?;
    let last = body.last().map_or(0, |s| s.line);
    let mut wanted: Vec<S> = vec![];
    let colour = |m: &Machine, name: &str| match m.outs.get(name) {
        Some((Val::V(c), _)) => Ok(Some(*c)),
        Some((Val::S(x), _)) if name != "normal" => Ok(Some([*x; 3])),
        Some((v, line)) => fault(*line, format!("the {name} map needs a colour, but this is {}", v.kind())),
        None => Ok(None),
    };
    let field = |m: &Machine, name: &str| match m.outs.get(name) {
        Some((Val::S(x), _)) => Ok(Some(*x)),
        Some((Val::V(_), line)) => fault(*line, format!("the {name} map needs one number per pixel, but this is a colour. Use grey(...) or .r")),
        Some((v, line)) => fault(*line, format!("the {name} map needs one number per pixel, but this is {}", v.kind())),
        None => Ok(None),
    };
    let Some(color) = colour(&m, "color")? else { return Err(Fault { line: last, text: "the material never says  out color = ...".into() }.into()) };
    let (normal, glow, alpha) = (colour(&m, "normal")?, colour(&m, "glow")?, field(&m, "alpha")?);
    wanted.extend(color);
    wanted.extend([field(&m, "rough")?.unwrap_or(S::C(0.7)), field(&m, "metal")?.unwrap_or(S::C(0.0)), field(&m, "height")?.unwrap_or(S::C(0.0))]);
    wanted.extend(normal.iter().chain(&glow).flatten().chain(&alpha));
    for (i, s) in wanted.iter().enumerate() {
        if m.g.domain(*s) != 0 {
            return Err(Fault { line: last, text: format!("map {i} uses numbers from inside a scatter block. Use draw(...) to turn pieces into a picture") }.into());
        }
    }

    let mut notes: Vec<String> = vec![];
    for (name, about) in [("rough", "roughness is 0.7 everywhere"), ("height", "the surface is perfectly flat")] {
        if !m.outs.contains_key(name) { notes.push(format!("There is no `out {name}`, so {about}.")) }
    }
    let mut fields = Run::all(&m.g, &wanted, live)?.into_iter();
    drop(m);
    let mut bad = [0usize; 1];
    let mut own = |f: Option<Field>, lo: f32, hi: f32, other: f32| {
        let mut v = Arc::try_unwrap(f.unwrap()).unwrap_or_else(|f| f.to_vec());
        bad[0] += v.iter().filter(|x| !x.is_finite()).count();
        v.iter_mut().for_each(|x| *x = if x.is_finite() { x.max(lo).min(hi) } else { other });
        v
    };
    let mut d = Drawn {
        color: std::array::from_fn(|_| own(fields.next(), 0.0, 1.0, 0.0)),
        rough: own(fields.next(), 0.03, 1.0, 0.7),
        metal: own(fields.next(), 0.0, 1.0, 0.0),
        height: own(fields.next(), -1.0, 1.0, 0.0),
        ..Drawn::default()
    };
    d.normal = normal.map(|_| std::array::from_fn(|k| own(fields.next(), -1.0, 1.0, (k == 2) as u8 as f32)));
    if let Some([x, y, z]) = &mut d.normal { // facing out, and one unit long
        x.par_iter_mut().zip(y).zip(z).for_each(|((x, y), z)| {
            *z = z.max(0.0);
            let len = (*x * *x + *y * *y + *z * *z).sqrt();
            (*x, *y, *z) = if len > 1e-6 { (*x / len, *y / len, *z / len) } else { (0.0, 0.0, 1.0) };
        });
    }
    d.glow = glow.map(|_| std::array::from_fn(|_| own(fields.next(), 0.0, 1.0, 0.0)));
    d.alpha = alpha.map(|_| own(fields.next(), 0.0, 1.0, 1.0));
    if bad[0] > 0 {
        notes.push(format!("{} values in the maps were not real numbers and were replaced. Look for a division by zero.", bad[0]));
    }
    d.notes = notes;
    Ok(d)
}

/// What a scattered piece is like if the code does not say.
fn piece_default(name: &str) -> f64 {
    match name { "keep" => 1.0, "length" => 0.05, "width" => 0.005, "droop" => 0.05, "rough" => 0.7, _ => 0.0 }
}

impl Machine {
    fn program(&mut self, body: &[Stmt]) -> Res<()> {
        for s in body { // functions may be used before the line that makes them
            if let Do::Fn(f) = &s.kind {
                self.define(f, s.line)?;
            }
        }
        self.block(body).map(|_| ())
    }

    fn define(&mut self, f: &Arc<Func>, line: usize) -> Res<()> {
        if signature(&f.name).is_some() && !LATER.contains(&f.name.as_str()) {
            return fault(line, format!("{} is already a built-in function. Pick another name", f.name));
        }
        self.functions.insert(f.name.clone(), f.clone());
        Ok(())
    }

    fn spend(&mut self, line: usize) -> Res<()> {
        self.budget += 1;
        if self.budget > 400_000 || self.g.nodes.len() > 60_000 { fault(line, TOO_LONG) } else { Ok(()) }
    }

    fn block(&mut self, body: &[Stmt]) -> Res<Option<Val>> {
        for s in body {
            self.spend(s.line)?;
            match &s.kind {
                Do::Let(names, op, e) => {
                    let mut v = self.eval(e)?;
                    if let Some(op) = op {
                        let old = self.lookup(&names[0], s.line)?;
                        v = self.arith(*op, old, v, s.line)?;
                    }
                    if names.len() == 1 {
                        self.frames.last_mut().unwrap().names.insert(names[0].clone(), v);
                        continue;
                    }
                    let parts: Vec<Val> = match &v {
                        Val::T(t) => t.iter().map(|p| p.1.clone()).collect(),
                        Val::V(c) => c.iter().map(|x| Val::S(*x)).collect(),
                        v => return fault(s.line, format!("{} names on the left, but the right side is only {}", names.len(), v.kind())),
                    };
                    if names.len() > parts.len() {
                        return fault(s.line, format!("{} names on the left, but only {} results on the right", names.len(), parts.len()));
                    }
                    for (n, p) in names.iter().zip(parts) {
                        self.frames.last_mut().unwrap().names.insert(n.clone(), p);
                    }
                }
                Do::If(arms, other) => {
                    let mut chosen = other;
                    for (test, body) in arms {
                        let v = self.eval(test)?;
                        if self.fixed(&v, "the test of an if", test.line)
                            .map_err(|f| Fault { text: format!("{}. To choose per pixel, write  test ? a : b", f.text), ..f })? != 0.0 {
                            chosen = body;
                            break;
                        }
                    }
                    if let Some(v) = self.block(chosen)? { return Ok(Some(v)) }
                }
                Do::For(name, from, to, body) => {
                    let (a, b) = (self.eval(from)?, self.eval(to)?);
                    let (a, b) = (self.fixed(&a, "the start of a loop", from.line)?, self.fixed(&b, "the end of a loop", to.line)?);
                    if !(b - a).is_finite() || b - a > 100_000.0 { return fault(s.line, TOO_LONG) }
                    let mut i = a;
                    while i < b {
                        self.spend(s.line)?;
                        self.frames.last_mut().unwrap().names.insert(name.clone(), num(i));
                        if let Some(v) = self.block(body)? { return Ok(Some(v)) }
                        i += 1.0;
                    }
                }
                Do::Fn(f) => self.define(f, s.line)?,
                Do::Return(all) => {
                    if self.frames.len() == 1 { return fault(s.line, "return only works inside a function") }
                    let mut v = all.iter().map(|e| self.eval(e)).collect::<Res<Vec<_>>>()?;
                    const NAMES: [&str; 8] = ["x", "y", "id", "d", "w", "h", "a", "b"];
                    if v.len() > NAMES.len() { return fault(s.line, "a function can return at most 8 results") }
                    return Ok(Some(if v.len() == 1 { v.remove(0) } else { Val::T(Arc::new(NAMES.into_iter().zip(v).collect())) }));
                }
                Do::Out(name, e) => {
                    let v = self.eval(e)?;
                    if name == "surface" {
                        let Val::T(parts) = self.skin(&v, "the surface", s.line)?.val() else { unreachable!() };
                        for (n, v) in parts.iter() { self.outs.insert(n.to_string(), (v.clone(), s.line)); }
                    } else { self.outs.insert(name.clone(), (v, s.line)); }
                }
                Do::Scatter(name, args, body) => self.scatter(name, args, body, s.line)?,
            }
        }
        Ok(None)
    }

    fn scatter(&mut self, name: &str, args: &[(Option<String>, Expr)], body: &[Stmt], line: usize) -> Res<()> {
        if self.pieces.is_some() { return fault(line, "a scatter block cannot stand inside another") }
        let given = self.bind("scatter", "across, each?=1, tag?", args, line)?;
        let across = self.whole(&given[0], None, "across", 1, 1000, line)? as usize;
        let each = self.whole(&given[1], Some(1.0), "each", 1, 1000, line)? as usize;
        let old = match self.frames.last().unwrap().names.get(name) { Some(Val::Pile(p)) => p.to_vec(), _ => vec![] };
        let tag = match &given[2] { Some(Val::Str(s)) => s.to_string(), None => format!("{name}{}", old.len()), _ => return fault(line, "the tag must be a text") } + &self.salt;
        let (groups, count) = (across * across, across * across * each);
        self.piece_total += count;
        if self.piece_total > whole::MOST_PIECES {
            return fault(line, format!("{} pieces are too many: across x across x each, over all scatters, may be up to {}", self.piece_total, whole::MOST_PIECES));
        }
        self.g.domains.push(count);
        let domain = self.g.domains.len() as u32 - 1;
        self.pieces = Some(Pieces { frame: self.frames.len(), domain, tag, groups, each, drawn: 0 });

        // One spot per square of a grid: evenly random, without clots and holes.
        let k = across as f64;
        let spot = |r: &mut Rng, g: usize, down: bool| ((if down { g / across } else { g % across }) as f64 + r.next()) / k;
        let x = self.numbers("spot x", true, |r, g| spot(r, g, false));
        let y = self.numbers("spot y", true, |r, g| spot(r, g, true));
        let i = Val::S(self.g.add(Op::Data(Arc::new((0..count).map(|i| (i % each) as f32).collect()), hash_of(("index", each))), vec![], domain));
        // Names around the block stay readable; what the block sets stays inside.
        let names = HashMap::from([("x".to_string(), x), ("y".to_string(), y), ("i".to_string(), i)]);
        self.frames.push(Frame { names, closed: self.frames.last().unwrap().closed, outer: Some(self.frames.len() - 1) });
        let done = self.block(body);
        let frame = self.frames.pop().unwrap().names;
        self.pieces = None;
        done?;

        let set = |p: &str| frame.get(p).cloned();
        let one = |p: &str| match set(p) {
            None => Ok(S::C(piece_default(p))),
            Some(Val::S(x)) => Ok(x),
            Some(v) => fault(line, format!("{p} of the scattered pieces must be a number, but it is {}", v.kind())),
        };
        let paint = |p: &str| match set(p) {
            None => Ok(None),
            Some(Val::V(c)) => Ok(Some(c)),
            Some(Val::S(x)) => Ok(Some([x; 3])),
            Some(v) => fault(line, format!("{p} of the scattered pieces must be a colour, but it is {}", v.kind())),
        };
        let shape = match set("shape") {
            None => 0,
            Some(Val::Str(s)) => match whole::SHAPES.iter().position(|x| *x == &*s) {
                Some(i) => i,
                None => return fault(line, format!("there is no shape \"{s}\". The shapes are: {}", whole::SHAPES.join(", "))),
            },
            Some(_) => return fault(line, format!("shape must be one of the texts: {}", whole::SHAPES.join(", "))),
        };
        let color = paint("color")?.unwrap_or([S::C(0.3); 3]);
        let tip_color = paint("tip_color")?.unwrap_or(color);
        let mut piece = vec![S::C(0.0); whole::PIECE];
        piece[whole::SHAPE] = S::C(shape as f64);
        for (k, p) in [(whole::KEEP, "keep"), (whole::X, "x"), (whole::Y, "y"), (whole::ANGLE, "angle"), (whole::LENGTH, "length"), (whole::WIDTH, "width"), (whole::BEND, "bend"),
            (whole::RISE, "rise"), (whole::DROOP, "droop"), (whole::Z, "z"), (whole::CREASE, "crease"), (whole::TIP, "tip"), (whole::ROUGH, "rough")] {
            piece[k] = one(p)?;
        }
        piece[whole::RGB..whole::RGB + 3].copy_from_slice(&color);
        piece[whole::TIP_RGB..whole::TIP_RGB + 3].copy_from_slice(&tip_color);
        for s in &piece {
            if matches!(s, S::N(..)) && self.g.domain(*s) != domain {
                return fault(line, "a piece cannot use a whole field. Read it where the piece stands with at(field)");
            }
        }
        let mut layers = old;
        layers.push(piece);
        self.frames.last_mut().unwrap().names.insert(name.to_string(), Val::Pile(Arc::new(layers)));
        Ok(())
    }

    /// Random numbers for the pieces of the scatter block we are in.
    fn numbers(&mut self, tag: &str, shared: bool, mut make: impl FnMut(&mut Rng, usize) -> f64) -> Val {
        let p = self.pieces.as_ref().unwrap();
        let mut r = Rng::new(self.g.seed, &format!("{}:{tag}", p.tag));
        let list: Vec<f32> = if shared {
            (0..p.groups).flat_map(|g| std::iter::repeat_n(make(&mut r, g) as f32, p.each)).collect()
        } else {
            (0..p.groups * p.each).map(|i| make(&mut r, i) as f32).collect()
        };
        let mark = hash_of((self.g.seed, &p.tag, tag, shared, p.groups, p.each, "numbers"));
        let domain = p.domain;
        Val::S(self.g.add(Op::Data(Arc::new(list), mark), vec![], domain))
    }

    fn lookup(&mut self, name: &str, line: usize) -> Res<Val> {
        let mut at = self.frames.len() - 1;
        loop {
            if let Some(v) = self.frames[at].names.get(name) { return Ok(v.clone()) }
            match self.frames[at].outer { Some(o) => at = o, None => break }
        }
        let open = !self.frames[at].closed;
        if open && let Some(v) = self.frames[0].names.get(name) { return Ok(v.clone()) }
        if open && let Some(v) = self.controls.get(name) {
            return Ok(v.clone());
        }
        Ok(match name {
            "u" | "v" => {
                if self.pieces.is_some() { return fault(line, "inside scatter, use x and y: the place of the piece") }
                Val::S(self.g.add(Op::Coord((name == "v") as u8), vec![], 0))
            }
            "PI" => num(PI),
            "TAU" => num(TAU),
            "pixel" => num(1.0 / self.g.n as f64),
            "true" => num(1.0),
            "false" => num(0.0),
            _ => {
                if signature(name).is_some() || self.functions.contains_key(name) { return fault(line, format!("{name} is a function. Write {name}(...)")) }
                let known: Vec<&str> = self.frames[at].names.keys().chain(self.frames[0].names.keys()).chain(self.controls.keys()).map(String::as_str)
                    .chain(["u", "v", "PI", "TAU", "pixel"]).collect();
                return fault(line, format!("nothing is called {name} here.{}", closest(name, known)));
            }
        })
    }

    fn eval(&mut self, e: &Expr) -> Res<Val> {
        self.spend(e.line)?;
        Ok(match &e.kind {
            Kind::Num(x) => num(*x),
            Kind::Color(c) => Val::V(c.map(S::C)),
            Kind::Str(s) => Val::Str(s.as_str().into()),
            Kind::Var(name) => self.lookup(name, e.line)?,
            Kind::Neg(a) => { let a = self.eval(a)?; self.arith(Bin::Sub, num(0.0), a, e.line)? }
            Kind::Not(a) => match self.eval(a)? {
                Val::S(x) => Val::S(self.g.un(Un::Not, x)),
                v => return fault(e.line, format!("! needs a number, not {}", v.kind())),
            },
            Kind::Bin(op, a, b) => { let (a, b) = (self.eval(a)?, self.eval(b)?); self.arith(*op, a, b, e.line)? }
            Kind::Cond(test, a, b) => match self.eval(test)? {
                Val::S(S::C(x)) => return self.eval(if x != 0.0 { a } else { b }),
                Val::S(t) => {
                    let (a, b) = (self.eval(a)?, self.eval(b)?);
                    self.three(Tri::Select, Val::S(t), a, b, e.line)?
                }
                v => return fault(test.line, format!("the test before ? must be a number, not {}", v.kind())),
            },
            Kind::Member(a, part) => match self.eval(a)? {
                Val::V(c) => match part.as_str() {
                    "r" | "x" => Val::S(c[0]),
                    "g" | "y" => Val::S(c[1]),
                    "b" | "z" => Val::S(c[2]),
                    _ => return fault(e.line, format!("a colour has .r .g and .b, not .{part}")),
                },
                Val::T(t) => match t.iter().find(|p| p.0 == part) {
                    Some(p) => p.1.clone(),
                    None => return fault(e.line, format!("there is no .{part} here, only {}", t.iter().map(|p| format!(".{}", p.0)).collect::<Vec<_>>().join(" "))),
                },
                v => return fault(e.line, format!("{} has no .{part}", v.kind())),
            },
            Kind::Call(name, args) => self.call(name, args, e.line)?,
        })
    }

    // --------------------------------------------------------------- arithmetic

    fn arith(&mut self, op: Bin, a: Val, b: Val, line: usize) -> Res<Val> {
        Ok(match (a, b) {
            (Val::S(a), Val::S(b)) => {
                if op == Bin::Div && b == S::C(0.0) { return fault(line, "this divides by zero") }
                Val::S(self.g.bin(op, a, b))
            }
            (Val::V(a), Val::V(b)) => Val::V([0, 1, 2].map(|k| self.g.bin(op, a[k], b[k]))),
            (Val::V(a), Val::S(b)) => Val::V(a.map(|x| self.g.bin(op, x, b))),
            (Val::S(a), Val::V(b)) => Val::V(b.map(|x| self.g.bin(op, a, x))),
            (Val::Str(a), Val::Str(b)) => match op {
                Bin::Eq => num((a == b) as u8 as f64),
                Bin::Ne => num((a != b) as u8 as f64),
                Bin::Add => Val::Str(format!("{a}{b}").into()),
                _ => return fault(line, "texts can only be compared with == and !=, or joined with +"),
            },
            (Val::Str(a), Val::S(S::C(b))) if op == Bin::Add => Val::Str(format!("{a}{b}").into()),
            (a, b) => {
                let odd = if matches!(a, Val::S(_) | Val::V(_)) { &b } else { &a };
                let hint = if let Val::T(t) = odd { format!(" Pick one of its parts: {}", t.iter().map(|p| format!(".{}", p.0)).collect::<Vec<_>>().join(" ")) } else { String::new() };
                return fault(line, format!("cannot calculate with {}.{hint}", odd.kind()));
            }
        })
    }

    fn three(&mut self, op: Tri, a: Val, b: Val, c: Val, line: usize) -> Res<Val> {
        let wide = [&a, &b, &c].iter().any(|v| matches!(v, Val::V(_)));
        let part = |v: &Val| match v {
            Val::S(x) => Ok([*x; 3]),
            Val::V(c) => Ok(*c),
            v => fault(line, format!("expected a number or a colour, not {}", v.kind())),
        };
        let (a, b, c) = (part(&a)?, part(&b)?, part(&c)?);
        Ok(if wide { Val::V([0, 1, 2].map(|k| self.g.tri(op, a[k], b[k], c[k]))) } else { Val::S(self.g.tri(op, a[0], b[0], c[0])) })
    }

    fn each_part(&mut self, v: &Val, what: &str, line: usize, mut f: impl FnMut(&mut Graph, S) -> S) -> Res<Val> {
        match v {
            Val::S(x) => Ok(Val::S(f(&mut self.g, *x))),
            Val::V(c) => Ok(Val::V(c.map(|x| f(&mut self.g, x)))),
            v => fault(line, format!("{what} needs a number, field or colour, not {}", v.kind())),
        }
    }

    fn field(&self, v: &Val, what: &str, line: usize) -> Res<S> {
        match v {
            Val::S(x) => Ok(*x),
            v => fault(line, format!("{what} must be a number or a field, not {}", v.kind())),
        }
    }

    fn fixed(&self, v: &Val, what: &str, line: usize) -> Res<f64> {
        match v {
            Val::S(S::C(x)) => Ok(*x),
            Val::S(_) => fault(line, format!("{what} must be the same for the whole tile, but this is different at every pixel")),
            v => fault(line, format!("{what} must be a number, not {}", v.kind())),
        }
    }

    fn opt(&self, v: &Option<Val>, default: f64, what: &str, line: usize) -> Res<f64> {
        v.as_ref().map_or(Ok(default), |v| self.fixed(v, what, line))
    }

    /// A whole number, rounded, within limits.
    fn whole(&self, v: &Option<Val>, default: Option<f64>, what: &str, lo: i64, hi: i64, line: usize) -> Res<u32> {
        let x = self.opt(v, default.unwrap_or(0.0), what, line)?.round_ties_even();
        if !(x <= hi as f64) { return fault(line, format!("{what} is {x}, but it can be at most {hi}")) }
        Ok((x as i64).max(lo) as u32)
    }

    fn color(&self, v: &Val, what: &str, line: usize) -> Res<[S; 3]> {
        match v {
            Val::V(c) => Ok(*c),
            Val::S(x) => Ok([*x; 3]),
            v => fault(line, format!("{what} must be a colour, not {}", v.kind())),
        }
    }

    // --------------------------------------------------------------- functions

    /// Put arguments in the order of the parameters.
    fn bind(&mut self, name: &str, params: &str, args: &[(Option<String>, Expr)], line: usize) -> Res<Vec<Option<Val>>> {
        let list: Vec<(&str, bool)> = params.split(", ").filter(|p| !p.is_empty()).map(|p| { let (n, _) = p.split_once('=').unwrap_or((p, "")); (n.trim_end_matches('?'), n.ends_with('?')) }).collect();
        let how = || format!("{name}({})", params);
        let mut out = vec![None; list.len()];
        for (k, (n, e)) in args.iter().enumerate() {
            let at = match n {
                None if k < list.len() => k,
                None => return fault(line, format!("too many values. It is {}", how())),
                Some(n) => match list.iter().position(|p| p.0 == n) {
                    Some(at) => at,
                    None => return fault(line, format!("{name} has no parameter {n}. It is {}", how())),
                },
            };
            if out[at].is_some() { return fault(line, format!("{name} gets {} twice", list[at].0)) }
            out[at] = Some(self.eval(e)?);
        }
        if let Some(k) = (0..list.len()).find(|k| out[*k].is_none() && !list[*k].1) {
            return fault(line, format!("{name} needs {}. It is {}", list[k].0, how()));
        }
        Ok(out)
    }

    /// Where a pattern is read: the given place, else the pixel's own or the piece's own.
    fn coords(&mut self, u: &Option<Val>, v: &Option<Val>, line: usize) -> Res<(S, S)> {
        let mut one = |given: &Option<Val>, k: usize| match (given, &self.pieces) {
            (Some(x), _) => self.field(x, ["u", "v"][k], line),
            (None, Some(p)) => { let x = self.frames[p.frame].names[["x", "y"][k]].clone(); self.field(&x, ["x", "y"][k], line) }
            (None, None) => Ok(self.g.add(Op::Coord(k as u8), vec![], 0)),
        };
        Ok((one(u, 0)?, one(v, 1)?))
    }

    fn noise(&mut self, tag: &str, fx: u32, fy: u32, octaves: u32, gain: f64, uv: (S, S)) -> S {
        let d = self.g.domain(uv.0).max(self.g.domain(uv.1));
        self.g.add(Op::Noise { tag: tag.to_string(), fx, fy, octaves, gain }, vec![uv.0, uv.1], d)
    }

    fn call(&mut self, name: &str, args: &[(Option<String>, Expr)], line: usize) -> Res<Val> {
        let Some(sig) = signature(name).filter(|_| !LATER.contains(&name) || !self.functions.contains_key(name)) else { return self.call_own(name, args, line) };
        match name { // any number of values
            "min" | "max" => {
                let mut all = args.iter().map(|a| self.eval(&a.1)).collect::<Res<Vec<_>>>()?.into_iter();
                let Some(mut best) = all.next() else { return fault(line, format!("{name} needs values")) };
                for v in all { best = self.arith(if name == "min" { Bin::Min } else { Bin::Max }, best, v, line)? }
                return Ok(best);
            }
            "ramp" => return self.ramp(args, line),
            "material" => return self.material(args, line),
            _ => {}
        }
        let a = self.bind(name, sig.1, args, line)?;
        let first = |k: usize| a[k].as_ref().unwrap();
        let tag = |k: usize| match first(k) {
            Val::Str(s) => Ok(format!("{s}{}", self.salt)),
            v => fault(line, format!("the tag of {name} must be a text in \"quotes\", not {}. It tells this pattern apart from the others", v.kind())),
        };
        let simple = match name {
            "abs" => Some(Un::Abs), "sign" => Some(Un::Sign), "floor" => Some(Un::Floor), "ceil" => Some(Un::Ceil), "round" => Some(Un::Round),
            "sqrt" => Some(Un::Sqrt), "exp" => Some(Un::Exp), "ln" => Some(Un::Ln), "tanh" => Some(Un::Tanh), "sin" => Some(Un::Sin), "cos" => Some(Un::Cos),
            "tan" => Some(Un::Tan), "asin" => Some(Un::Asin), "atan" => Some(Un::Atan), _ => None,
        };
        if let Some(op) = simple {
            return self.each_part(first(0), name, line, |g, x| g.un(op, x));
        }
        Ok(match name {
            "noise" => {
                let (t, uv) = (tag(0)?, self.coords(&a[5], &a[6], line)?);
                let fx = self.whole(&a[1], None, "across", 1, 4096, line)?;
                let fy = self.whole(&a[2], Some(fx as f64), "down", 1, 4096, line)?;
                let (octaves, gain) = (self.whole(&a[3], Some(5.0), "octaves", 1, 12, line)?, self.opt(&a[4], 0.5, "gain", line)?);
                Val::S(self.noise(&t, fx, fy, octaves, gain, uv))
            }
            "ridges" => {
                let (t, uv) = (tag(0)?, self.coords(&a[6], &a[7], line)?);
                let fx = self.whole(&a[1], None, "across", 1, 4096, line)?;
                let fy = self.whole(&a[2], Some(fx as f64), "down", 1, 4096, line)?;
                let octaves = self.whole(&a[3], Some(4.0), "octaves", 1, 12, line)?;
                let (gain, sharp) = (self.opt(&a[4], 0.5, "gain", line)?, self.opt(&a[5], 6.0, "sharp", line)?);
                let (mut sum, mut amp, mut total) = (S::C(0.0), 1.0, 0.0);
                for i in 0..octaves {
                    if i > 0 && ((fx.max(fy) as u64) << i) as f64 > 0.4 * self.g.n as f64 { break }
                    let x = self.noise(&format!("{t}~{i}"), fx << i, fy << i, 2, 0.4, uv);
                    let x = self.g.un(Un::Abs, x);
                    let x = self.g.bin(Bin::Mul, x, S::C(-sharp));
                    let x = self.g.un(Un::Exp, x);
                    let x = self.g.bin(Bin::Mul, x, S::C(amp));
                    sum = self.g.bin(Bin::Add, sum, x);
                    total += amp;
                    amp *= gain;
                }
                Val::S(self.g.bin(Bin::Div, sum, S::C(total)))
            }
            "warp" => {
                let (t, uv) = (tag(0)?, self.coords(&a[4], &a[5], line)?);
                let f = self.whole(&a[1], None, "across", 1, 4096, line)?;
                let amount = self.field(first(2), "amount", line)?;
                let octaves = self.whole(&a[3], Some(3.0), "octaves", 1, 12, line)?;
                let mut one = |axis: &str, base: S| {
                    let x = self.noise(&format!("{t}.{axis}"), f, f, octaves, 0.5, uv);
                    let x = self.g.bin(Bin::Mul, x, amount);
                    Val::S(self.g.bin(Bin::Add, base, x))
                };
                Val::T(Arc::new(vec![("x", one("x", uv.0)), ("y", one("y", uv.1))]))
            }
            "cells" => {
                let (tag, uv) = (tag(0)?, self.coords(&a[4], &a[5], line)?);
                let nx = self.whole(&a[1], None, "across", 2, 1024, line)?;
                let ny = self.whole(&a[2], Some(nx as f64), "down", 2, 1024, line)?;
                let jitter = self.opt(&a[3], 0.9, "jitter", line)?.clamp(0.0, 1.0);
                let d = self.g.domain(uv.0).max(self.g.domain(uv.1));
                let S::N(id, _) = self.g.add(Op::Cells { tag, nx, ny, jitter, edges: true }, vec![uv.0, uv.1], d) else { unreachable!() };
                Val::T(Arc::new(["near", "edge", "id", "x", "y"].into_iter().enumerate().map(|(k, n)| (n, Val::S(S::N(id, k as u8)))).collect()))
            }
            "strokes" => {
                let count = self.whole(&a[1], None, "count", 0, 20_000, line)?;
                let x: Vec<f64> = [(2, 0.0, "length"), (3, 0.0, "width"), (4, 0.0, "angle"), (5, PI, "spread"), (6, 0.0, "curve")].iter()
                    .map(|(k, d, w)| self.opt(&a[*k], *d, w, line)).collect::<Res<_>>()?;
                if count == 0 { return Ok(num(0.0)) }
                Val::S(self.g.add(Op::Strokes { tag: tag(0)?, count, length: x[0].clamp(0.0, 1.0), width: x[1].clamp(0.0, 0.2), angle: x[2], spread: x[3], curve: x[4].clamp(-1.0, 1.0) }, vec![], 0))
            }
            "by_hand" => {
                let Val::Str(text) = first(0) else { return fault(line, "by_hand needs its strokes as a text") };
                match crate::hand::read(text) {
                    Ok(list) if list.is_empty() => num(0.0),
                    Ok(list) => Val::S(self.g.add(Op::Hand(Arc::new(list)), vec![], 0)),
                    Err(e) => return fault(line, e),
                }
            }
            "photo" => {
                let Val::Str(path) = first(0) else { return fault(line, "photo needs a picture control") };
                let (zoom, even) = (self.opt(&a[1], 0.0, "zoom", line)?.clamp(0.0, 1.0), self.opt(&a[2], 0.7, "even", line)?.clamp(0.0, 1.0));
                let stamp = crate::photo::stamp(std::path::Path::new(&**path));
                let S::N(id, _) = self.g.add(Op::Photo { path: path.to_string(), stamp, zoom, even }, vec![], 0) else { unreachable!() };
                Val::V([0, 1, 2].map(|k| S::N(id, k)))
            }
            "per" => {
                let id = self.field(first(0), "id", line)?;
                let (lo, hi) = (a[2].clone().unwrap_or(num(0.0)), a[3].clone().unwrap_or(num(1.0)));
                let skip = self.opt(&a[4], 0.0, "skip", line)?.max(0.0) as u64;
                let d = self.g.domain(id);
                let r = self.g.add(Op::PerId { tag: tag(1)?, skip }, vec![id], d);
                self.three(Tri::Lerp, lo, hi, Val::S(r), line)?
            }
            "rand" => {
                let index = self.opt(&a[1], 0.0, "index", line)?.max(0.0) as u64;
                let (lo, hi) = (self.opt(&a[2], 0.0, "lo", line)?, self.opt(&a[3], 1.0, "hi", line)?);
                num(lo + (hi - lo) * Rng::new(self.g.seed, &tag(0)?).skip(index).next())
            }
            "cover" => {
                let (x, amount) = (self.field(first(0), "field", line)?, self.fixed(first(1), "amount", line)?);
                let soft = self.opt(&a[2], 0.08, "soft", line)?.max(1e-4);
                if amount <= 0.0 { return Ok(num(0.0)) }
                if amount >= 1.0 { return Ok(num(1.0)) }
                self.on_tile(x, "cover", line)?;
                let cut = self.g.add(Op::Quantile { q: 1.0 - amount }, vec![x], 0);
                let (lo, hi) = (self.g.bin(Bin::Sub, cut, S::C(soft)), self.g.bin(Bin::Add, cut, S::C(soft)));
                Val::S(self.g.tri(Tri::Smooth, lo, hi, x))
            }
            "blur" => {
                let sx = self.opt(&a[1], 0.0, "radius", line)?.clamp(0.0, 0.5);
                let sy = self.opt(&a[2], sx, "down", line)?.clamp(0.0, 0.5);
                self.tile_wide(first(0), name, line, Op::Blur { sx, sy })?
            }
            "drip" => {
                let length = self.opt(&a[1], 0.0, "length", line)?.clamp(0.0, 4.0);
                self.tile_wide(first(0), name, line, Op::Drip { length })?
            }
            "at" => {
                let (u, v) = if self.pieces.is_some() || a[1].is_some() && a[2].is_some() { self.coords(&a[1], &a[2], line)? } else { return fault(line, "at needs the place to read: at(x, u, v)") };
                let d = self.g.domain(u).max(self.g.domain(v));
                match first(0) { Val::S(x) => self.on_tile(*x, name, line)?, Val::V(c) => self.on_tile(c[0], name, line)?, _ => {} }
                self.read_at(first(0), (u, v), d, name, line)?
            }
            "surface" => {
                let opt = |k: usize, or: f64| a[k].clone().unwrap_or(num(or));
                let colour = |v: &Option<Val>, what: &str| v.as_ref().map(|v| self.color(v, what, line)).transpose();
                Skin {
                    color: self.color(first(0), "color", line)?, rough: self.field(&opt(1, 0.7), "rough", line)?, metal: self.field(&opt(2, 0.0), "metal", line)?, height: self.field(&opt(3, 0.0), "height", line)?,
                    glow: colour(&a[4], "glow")?, alpha: a[5].as_ref().map(|v| self.field(v, "alpha", line)).transpose()?, normal: colour(&a[6], "normal")?,
                }.val()
            }
            "change" => {
                let was = self.skin(first(0), "the first value of change", line)?;
                let mut s = was.clone();
                if let Some(v) = &a[1] { s.color = self.color(v, "color", line)? }
                if let Some(v) = &a[2] { s.rough = self.field(v, "rough", line)? }
                if let Some(v) = &a[3] { s.metal = self.field(v, "metal", line)? }
                if let Some(v) = &a[4] {
                    s.height = self.field(v, "height", line)?;
                    self.on_tile(s.height, name, line)?;
                    let fine = self.fine(&was);
                    s.normal = fine.map(|f| self.with_fine(s.height, f));
                }
                if let Some(v) = &a[5] { s.glow = Some(self.color(v, "glow", line)?) }
                if let Some(v) = &a[6] { s.alpha = Some(self.field(v, "alpha", line)?) }
                s.val()
            }
            "blend" => {
                let (a0, b0) = (self.skin(first(0), "the lower surface", line)?, self.skin(first(1), "the upper surface", line)?);
                let t = self.field(first(2), "mask", line)?;
                let follow = self.opt(&a[3], 0.0, "follow", line)?.clamp(0.0, 1.0);
                self.on_tile(t, name, line)?;
                self.lay(a0, b0, t, follow).val()
            }
            "stick" => {
                let (a0, mut b0) = (self.skin(first(0), "the lower surface", line)?, self.skin(first(1), "the sticker", line)?);
                // Without any the whole square is stuck on, such as a poster.
                b0.alpha.get_or_insert(S::C(1.0));
                let (x, y) = (self.opt(&a[2], 0.5, "x", line)?, self.opt(&a[3], 0.5, "y", line)?);
                let (size, turn) = (self.opt(&a[4], 0.4, "size", line)?.clamp(0.01, 1.0), self.opt(&a[5], 0.0, "turn", line)?.to_radians());
                let (sin, cos) = turn.sin_cos();
                let (u, v) = self.coords(&None, &None, line)?;
                let g = &mut self.g;
                // From the nearest copy of its middle, for the tile goes on beyond its edges.
                let mut from = |u: S, x: f64| { let d = g.bin(Bin::Sub, u, S::C(x)); let r = g.un(Un::Round, d); g.bin(Bin::Sub, d, r) };
                let (dx, dy) = (from(u, x), from(v, y));
                let mut turned = |a: f64, b: f64| { let (p, q) = (g.bin(Bin::Mul, dx, S::C(a / size)), g.bin(Bin::Mul, dy, S::C(b / size))); let s = g.bin(Bin::Add, p, q); g.bin(Bin::Add, s, S::C(0.5)) };
                let (su, sv) = (turned(cos, sin), turned(-sin, cos));
                let mut within = |x: S| { let (a, b) = (g.bin(Bin::Ge, x, S::C(0.0)), g.bin(Bin::Le, x, S::C(1.0))); g.bin(Bin::Mul, a, b) };
                let (p, q) = (within(su), within(sv));
                let inside = g.bin(Bin::Mul, p, q);
                // A smaller sticker stays as steep as it was, and does not flicker.
                b0.height = g.bin(Bin::Mul, b0.height, S::C(size));
                let soft = Op::Blur { sx: 0.3 / size / g.n as f64, sy: 0.3 / size / g.n as f64 };
                let Val::T(parts) = b0.val() else { unreachable!() };
                let mut done = vec![];
                for (n, v) in parts.iter() { let v = if size < 0.95 { self.tile_wide(v, name, line, soft.clone())? } else { v.clone() }; done.push((*n, self.read_at(&v, (su, sv), 0, name, line)?)) }
                let mut b0 = self.skin(&Val::T(Arc::new(done)), "the sticker", line)?;
                let g = &mut self.g;
                if let Some([x, y, _]) = &mut b0.normal { // it turns too
                    let mut two = |a: S, b: S, p: f64, q: f64| { let (a, b) = (g.bin(Bin::Mul, a, S::C(p)), g.bin(Bin::Mul, b, S::C(q))); g.bin(Bin::Add, a, b) };
                    (*x, *y) = (two(*x, *y, cos, sin), two(*y, *x, cos, -sin));
                }
                let t = g.bin(Bin::Mul, b0.alpha.take().unwrap(), inside);
                self.lay(a0, b0, t, 1.0).val()
            }
            "repeat" => {
                let k = self.whole(&a[1], None, "times", 1, 64, line)? as f64;
                if k == 1.0 { return Ok(first(0).clone()) }
                let (u, v) = self.coords(&None, &None, line)?;
                let uv = (self.g.bin(Bin::Mul, u, S::C(k)), self.g.bin(Bin::Mul, v, S::C(k)));
                // Shrunk pictures flicker unless what is finer than a pixel is smoothed away first.
                let soft = Op::Blur { sx: 0.3 * k / self.g.n as f64, sy: 0.3 * k / self.g.n as f64 };
                match first(0) {
                    v @ Val::T(_) => {
                        let mut s = self.skin(v, "the first value of repeat", line)?;
                        s.height = self.g.bin(Bin::Div, s.height, S::C(k)); // the shape stays as steep as it was
                        let Val::T(parts) = s.val() else { unreachable!() };
                        let mut done = vec![];
                        for (n, v) in parts.iter() { let v = self.tile_wide(v, name, line, soft.clone())?; done.push((*n, self.read_at(&v, uv, 0, name, line)?)) }
                        Val::T(Arc::new(done))
                    }
                    v => { let v = self.tile_wide(v, name, line, soft)?; self.read_at(&v, uv, 0, name, line)? }
                }
            }
            "slope" => {
                let x = self.field(first(0), "x", line)?;
                self.on_tile(x, name, line)?;
                Val::T(Arc::new(vec![("x", Val::S(self.g.add(Op::Slope { down: false }, vec![x], 0))), ("y", Val::S(self.g.add(Op::Slope { down: true }, vec![x], 0)))]))
            }
            "lowest" | "highest" | "average" | "deviation" => {
                let x = self.field(first(0), "x", line)?;
                self.on_tile(x, name, line)?;
                let stat = match name { "lowest" => Stat::Min, "highest" => Stat::Max, "average" => Stat::Mean, _ => Stat::Deviation };
                if let S::C(x) = x { num(if stat == Stat::Deviation { 0.0 } else { x }) } else { Val::S(self.g.add(Op::Stat(stat), vec![x], 0)) }
            }
            "smooth" => self.three(Tri::Smooth, first(0).clone(), first(1).clone(), first(2).clone(), line)?,
            "mix" => self.three(Tri::Lerp, first(0).clone(), first(1).clone(), first(2).clone(), line)?,
            "clamp" => self.three(Tri::Clamp, first(0).clone(), a[1].clone().unwrap_or(num(0.0)), a[2].clone().unwrap_or(num(1.0)), line)?,
            "frac" => self.each_part(first(0), name, line, |g, x| { let f = g.un(Un::Floor, x); g.bin(Bin::Sub, x, f) })?,
            "atan2" => self.arith(Bin::Atan2, first(0).clone(), first(1).clone(), line)?,
            "hypot" => self.arith(Bin::Hypot, first(0).clone(), first(1).clone(), line)?,
            "rgb" => Val::V([self.field(first(0), "r", line)?, self.field(first(1), "g", line)?, self.field(first(2), "b", line)?]),
            "grey" => Val::S({ let c = self.color(first(0), "color", line)?; self.brightness(c) }),
            "tint" => {
                let c = self.color(first(0), "color", line)?;
                let value = self.field(a[1].as_ref().unwrap_or(&num(1.0)), "value", line)?;
                let warm = self.field(a[2].as_ref().unwrap_or(&num(0.0)), "warmth", line)?;
                let g = &mut self.g;
                let c = c.map(|x| g.bin(Bin::Mul, x, value));
                let (more, less) = (g.bin(Bin::Add, S::C(1.0), warm), g.bin(Bin::Sub, S::C(1.0), warm));
                Val::V([g.bin(Bin::Mul, c[0], more), c[1], g.bin(Bin::Mul, c[2], less)])
            }
            "saturate" => {
                let c = self.color(first(0), "color", line)?;
                let g = self.brightness(c);
                self.three(Tri::Lerp, Val::S(g), Val::V(c), first(1).clone(), line)?
            }
            "hue" => { // turn around the grey axis
                let c = self.color(first(0), "color", line)?;
                let deg = self.field(first(1), "degrees", line)?;
                let g = &mut self.g;
                let angle = g.bin(Bin::Mul, deg, S::C(PI / 180.0));
                let (cos, sin) = (g.un(Un::Cos, angle), g.un(Un::Sin, angle));
                let k = { let x = g.bin(Bin::Sub, S::C(1.0), cos); g.bin(Bin::Div, x, S::C(3.0)) };
                let q = g.bin(Bin::Mul, sin, S::C((1.0f64 / 3.0).sqrt()));
                let (main, up, down) = (g.bin(Bin::Add, cos, k), g.bin(Bin::Add, k, q), g.bin(Bin::Sub, k, q));
                let mut row = |a: S, b: S, d: S| {
                    let (x, y, z) = (g.bin(Bin::Mul, c[0], a), g.bin(Bin::Mul, c[1], b), g.bin(Bin::Mul, c[2], d));
                    let x = g.bin(Bin::Add, x, y);
                    let x = g.bin(Bin::Add, x, z);
                    g.bin(Bin::Max, x, S::C(0.0))
                };
                Val::V([row(main, down, up), row(up, main, down), row(down, up, main)])
            }
            "draw" => {
                let Val::Pile(layers) = first(0) else { return fault(line, format!("draw needs what scatter made, not {}", first(0).kind())) };
                let S::N(id, _) = self.g.add(Op::Pile { layers: layers.len() as u32 }, layers.iter().flatten().copied().collect(), 0) else { unreachable!() };
                let p = |k: u8| Val::S(S::N(id, k));
                let mut height = p(5);
                if let Some(over) = &a[1] { // where nothing lies, the ground shows
                    let up = self.arith(Bin::Max, p(5), over.clone(), line)?;
                    height = self.three(Tri::Lerp, over.clone(), up, p(0), line)?;
                }
                Val::T(Arc::new(vec![("cover", p(0)), ("color", Val::V([1, 2, 3].map(|k| S::N(id, k)))), ("rough", p(4)), ("height", height), ("normal", Val::V([6, 7, 8].map(|k| S::N(id, k))))]))
            }
            "rnd" | "same" | "gauss" | "same_gauss" => {
                let Some(p) = &mut self.pieces else { return fault(line, format!("{name} only works inside a scatter block. Use per(id, tag) or rand(tag) here")) };
                let last = a.len() - 1;
                let tag = match &a[last] { Some(Val::Str(s)) => format!("={s}"), None => { p.drawn += 1; p.drawn.to_string() }, _ => return fault(line, "the tag must be a text") };
                let shared = name.starts_with("same");
                if name.ends_with("gauss") {
                    let r = self.numbers(&tag, shared, |r, _| r.gauss());
                    self.arith(Bin::Mul, r, a[0].clone().unwrap_or(num(1.0)), line)?
                } else {
                    let r = self.numbers(&tag, shared, |r, _| r.next());
                    self.three(Tri::Lerp, a[0].clone().unwrap_or(num(0.0)), a[1].clone().unwrap_or(num(1.0)), r, line)?
                }
            }
            _ => unreachable!("{name}"),
        })
    }

    fn read_at(&mut self, x: &Val, (u, v): (S, S), d: u32, name: &str, line: usize) -> Res<Val> {
        if let Val::T(t) = x && t.iter().any(|p| p.0 == "color") {
            let parts = t.iter().map(|(n, x)| Ok((*n, self.read_at(x, (u, v), d, name, line)?))).collect::<Res<Vec<_>>>()?;
            return Ok(Val::T(Arc::new(parts)));
        }
        self.each_part(x, name, line, |g, x| if let S::C(_) = x { x } else { g.add(Op::At, vec![x, u, v], d) })
    }

    // ----------------------------------------------------------- whole surfaces

    /// The parts of a surface, from anything that has at least a colour.
    fn skin(&self, v: &Val, what: &str, line: usize) -> Res<Skin> {
        let Val::T(t) = v else { return fault(line, format!("{what} must be a surface, not {}. Make one with material(\"name\") or surface(color, ...)", v.kind())) };
        let get = |n: &str| t.iter().find(|p| p.0 == n).map(|p| &p.1);
        let Some(color) = get("color") else { return fault(line, format!("{what} must be a surface with a colour, but this has only {}", t.iter().map(|p| format!(".{}", p.0)).collect::<Vec<_>>().join(" "))) };
        let one = |n: &str, or: f64| get(n).map_or(Ok(S::C(or)), |v| self.field(v, n, line));
        let three = |n: &str| get(n).map(|v| self.color(v, n, line)).transpose();
        Ok(Skin { color: self.color(color, "color", line)?, rough: one("rough", 0.7)?, metal: one("metal", 0.0)?, height: one("height", 0.0)?, glow: three("glow")?, alpha: get("alpha").map(|v| self.field(v, "alpha", line)).transpose()?, normal: three("normal")? })
    }

    /// Lay one surface over another. `follow` keeps the shape below.
    fn lay(&mut self, a0: Skin, b0: Skin, t: S, follow: f64) -> Skin {
        let (fine_a, fine_b) = (self.fine(&a0), self.fine(&b0));
        let g = &mut self.g;
        let t = g.tri(Tri::Clamp, t, S::C(0.0), S::C(1.0));
        let mut over = b0.height;
        if follow > 0.0 { // fine grain below disappears under what lies on it
            let below = if let S::C(_) = a0.height { a0.height } else { g.add(Op::Blur { sx: 0.003, sy: 0.003 }, vec![a0.height], 0) };
            let below = g.bin(Bin::Mul, below, S::C(follow));
            over = g.bin(Bin::Add, over, below);
        }
        let height = g.tri(Tri::Lerp, a0.height, over, t);
        let mut three = |a: [S; 3], b: [S; 3]| [0, 1, 2].map(|k| g.tri(Tri::Lerp, a[k], b[k], t));
        let color = three(a0.color, b0.color);
        let glow = if a0.glow.is_some() || b0.glow.is_some() { Some(three(a0.glow.unwrap_or_default(), b0.glow.unwrap_or_default())) } else { None };
        let fine = if fine_a.is_some() || fine_b.is_some() { Some(three(fine_a.unwrap_or_default(), fine_b.unwrap_or_default())) } else { None };
        let alpha = if a0.alpha.is_some() || b0.alpha.is_some() { Some(self.g.tri(Tri::Lerp, a0.alpha.unwrap_or(S::C(1.0)), b0.alpha.unwrap_or(S::C(1.0)), t)) } else { None };
        Skin { color, rough: self.g.tri(Tri::Lerp, a0.rough, b0.rough, t), metal: self.g.tri(Tri::Lerp, a0.metal, b0.metal, t), height, glow, alpha, normal: fine.map(|f| self.with_fine(height, f)) }
    }

    /// Which way a height faces, as `normals` in the prelude says it.
    fn facing(&mut self, h: S) -> [S; 3] {
        if let S::C(_) = h { return [S::C(0.0), S::C(0.0), S::C(1.0)] }
        let g = &mut self.g;
        let (x, y) = (g.add(Op::Slope { down: false }, vec![h], 0), g.add(Op::Slope { down: true }, vec![h], 0));
        let (xx, yy) = (g.un(Un::Square, x), g.un(Un::Square, y));
        let sum = g.bin(Bin::Add, xx, yy);
        let sum = g.bin(Bin::Add, sum, S::C(1.0));
        let len = g.un(Un::Sqrt, sum);
        let x = g.un(Un::Neg, x);
        [g.bin(Bin::Div, x, len), g.bin(Bin::Div, y, len), g.bin(Bin::Div, S::C(1.0), len)]
    }

    /// What the normals of a surface say beyond its height, such as single blades of grass.
    fn fine(&mut self, s: &Skin) -> Option<[S; 3]> {
        let n = s.normal?;
        let f = self.facing(s.height);
        Some([0, 1, 2].map(|k| self.g.bin(Bin::Sub, n[k], f[k])))
    }

    fn with_fine(&mut self, height: S, fine: [S; 3]) -> [S; 3] {
        let f = self.facing(height);
        [0, 1, 2].map(|k| self.g.bin(Bin::Add, f[k], fine[k]))
    }

    /// Another material of the library, run in a room of its own: it sees only its controls.
    fn material(&mut self, args: &[(Option<String>, Expr)], line: usize) -> Res<Val> {
        if self.pieces.is_some() { return fault(line, "material works on the whole tile, not inside a scatter block") }
        let how = "write the name of the material first, then its controls by name: material(\"cobblestone\", moss = 0.2)";
        let Some((None, first)) = args.first() else { return fault(line, how) };
        let Val::Str(name) = self.eval(first)? else { return fault(line, how) };
        if self.inside.iter().any(|m| **m == *name) { return fault(line, format!("the material {name} uses itself")) }
        if self.inside.len() >= 6 { return fault(line, "materials inside materials are nested too deeply") }
        let m = crate::materials::find(&name).map_err(|e| Fault { line, text: e.split(" Available: ").next().unwrap_or_default().trim_end().to_string() })?;
        let (mut given, mut seed) = (HashMap::new(), 0u32);
        for (key, e) in &args[1..] {
            let Some(key) = key else { return fault(line, how) };
            let v = self.eval(e)?;
            let Some(control) = m.control(key) else {
                if key == "seed" { seed = self.whole(&Some(v), None, "seed", 0, 1_000_000, line)?; continue }
                let known: Vec<&str> = m.program.controls.iter().map(|c| c.0.as_str()).collect();
                return fault(line, format!("the material {name} has no control called {key}.{} It has: {}", closest(key, known.iter().copied()), known.join(", ")));
            };
            given.insert(key.clone(), self.setting(key, control, v, line)?);
        }
        let mut controls = HashMap::new();
        for (key, control, ..) in &m.program.controls {
            controls.insert(key.clone(), match given.remove(key) {
                Some(v) => v,
                None => m.value(key, &control.read(key, &control.default()).map_err(|e| Fault { line, text: format!("in the material {name}: {e}") })?),
            });
        }

        let salt = if seed > 0 { format!("{}~{seed}", self.salt) } else { self.salt.clone() };
        let was = (std::mem::replace(&mut self.frames, vec![Frame::default()]), std::mem::replace(&mut self.controls, controls),
            std::mem::replace(&mut self.functions, LIBRARY.clone()), std::mem::take(&mut self.outs), std::mem::replace(&mut self.salt, salt));
        self.inside.push(name.to_string());
        let done = self.program(&m.program.body);
        self.inside.pop();
        let outs = std::mem::take(&mut self.outs);
        (self.frames, self.controls, self.functions, self.outs, self.salt) = was;
        let inner = |e: Fault| Fault { line, text: format!("in the material {name}: {}", e.text) };
        done.map_err(inner)?;
        if !outs.contains_key("color") { return fault(line, format!("the material {name} has no colour")) }
        let parts = PARTS.into_iter().filter_map(|n| Some((n, outs.get(n)?.0.clone()))).collect();
        Ok(self.skin(&Val::T(Arc::new(parts)), "this", line).map_err(inner)?.val())
    }

    /// A value for a control of another material.
    fn setting(&mut self, key: &str, control: &crate::lang::Control, v: Val, line: usize) -> Res<Val> {
        use crate::lang::Control;
        let wrong = |e: String| Fault { line, text: e };
        Ok(match control {
            Control::Dial { .. } => { let x = self.field(&v, key, line)?; Val::S(self.g.tri(Tri::Clamp, x, S::C(0.0), S::C(1.0))) }
            Control::Count { lo, hi, .. } => {
                let x = self.fixed(&v, key, line)?.round().clamp(*lo as f64, *hi as f64);
                num(control.read(key, &serde_json::json!(x)).map_err(wrong)?.as_f64().unwrap_or(x))
            }
            Control::Color { .. } => Val::V(self.color(&v, key, line)?),
            Control::Choice { .. } | Control::Picture => match v {
                Val::Str(s) => Val::Str(control.read(key, &serde_json::json!(&*s)).map_err(wrong)?.as_str().unwrap_or_default().into()),
                v => return fault(line, format!("{key} must be a text in \"quotes\", not {}", v.kind())),
            },
        })
    }

    fn brightness(&mut self, c: [S; 3]) -> S {
        let g = &mut self.g;
        let (r, gr, b) = (g.bin(Bin::Mul, c[0], S::C(0.2126)), g.bin(Bin::Mul, c[1], S::C(0.7152)), g.bin(Bin::Mul, c[2], S::C(0.0722)));
        let x = g.bin(Bin::Add, r, gr);
        g.bin(Bin::Add, x, b)
    }

    fn on_tile(&self, x: S, name: &str, line: usize) -> Res<()> {
        if self.g.domain(x) != 0 { fault(line, format!("{name} works on the whole tile, not on the pieces inside a scatter block")) } else { Ok(()) }
    }

    fn tile_wide(&mut self, v: &Val, name: &str, line: usize, op: Op) -> Res<Val> {
        if let Val::S(x) | Val::V([x, ..]) = v { self.on_tile(*x, name, line)? }
        self.each_part(v, name, line, |g, x| if let S::C(_) = x { x } else { g.add(op.clone(), vec![x], 0) })
    }

    fn ramp(&mut self, args: &[(Option<String>, Expr)], line: usize) -> Res<Val> {
        let how = "ramp needs a field, then places with colours: ramp(t, 0, #201a14, 1, #6b5c4a)";
        if args.len() < 5 || args.len() % 2 == 0 { return fault(line, how) }
        let t = self.eval(&args[0].1)?;
        let t = self.field(&t, "the first value of ramp", line)?;
        let mut stops: Vec<(f64, [f64; 3])> = vec![];
        for pair in args[1..].chunks(2) {
            let (at, c) = (self.eval(&pair[0].1)?, self.eval(&pair[1].1)?);
            let at = self.fixed(&at, "a place in ramp", line)?;
            let Val::V(c) = c else { return fault(line, how) };
            let mut fixed = [0.0; 3];
            for k in 0..3 {
                let S::C(x) = c[k] else { return fault(line, "the colours of ramp must be the same for the whole tile. Use mix(a, b, t) for colours that vary") };
                fixed[k] = crate::graph::un64(Un::ToSrgb, x);
            }
            if stops.last().is_some_and(|s| s.0 >= at) { return fault(line, "the places in ramp must go up") }
            stops.push((at, fixed));
        }
        let (lo, hi) = (stops[0].0, stops.last().unwrap().0);
        let points: [Vec<f32>; 3] = std::array::from_fn(|k| (0..=1024).map(|i| {
            let x = lo + (hi - lo) * i as f64 / 1024.0;
            let j = stops.iter().rposition(|s| s.0 <= x).unwrap_or(0).min(stops.len() - 2);
            let f = ((x - stops[j].0) / (stops[j + 1].0 - stops[j].0)).clamp(0.0, 1.0);
            crate::graph::un64(Un::ToLinear, stops[j].1[k] + (stops[j + 1].1[k] - stops[j].1[k]) * f) as f32
        }).collect());
        let d = self.g.domain(t);
        Ok(Val::V(points.map(|p| self.g.add(Op::Curve { points: Arc::new(p), lo: lo as f32, hi: hi as f32 }, vec![t], d))))
    }

    /// A function written in the material language.
    fn call_own(&mut self, name: &str, args: &[(Option<String>, Expr)], line: usize) -> Res<Val> {
        let Some(f) = self.functions.get(name).cloned() else {
            let known: Vec<&str> = FUNCTIONS.iter().flat_map(|g| g.1).map(|s| s.0).chain(self.functions.keys().map(String::as_str)).collect();
            let other = match name { "lerp" => " Did you mean mix?", "smoothstep" => " Did you mean smooth(lo, hi, x)?", "voronoi" | "worley" => " Did you mean cells?", "perlin" | "fbm" | "simplex" => " Did you mean noise?",
                "pow" => " Write a ^ b.", "mod" => " Write a % b.", "fract" => " Did you mean frac?", "length" => " Did you mean hypot(x, y)?", "log" => " Did you mean ln?", _ => "" };
            return fault(line, format!("there is no function {name}.{}", if other.is_empty() { closest(name, known) } else { other.into() }));
        };
        if self.frames.len() > 40 { return fault(line, format!("{name} calls itself too often")) }
        let mut frame = HashMap::new();
        let how = || format!("{name}({})", f.params.iter().map(|p| format!("{}{}", p.0, if p.1.is_some() { "?" } else { "" })).collect::<Vec<_>>().join(", "));
        for (k, (n, e)) in args.iter().enumerate() {
            let key = match n {
                None => f.params.get(k).map(|p| &p.0),
                Some(n) => f.params.iter().map(|p| &p.0).find(|p| *p == n),
            };
            let Some(key) = key else { return fault(line, format!("{} for {}", if let Some(n) = n { format!("there is no parameter {n}") } else { "too many values".into() }, how())) };
            let v = self.eval(e)?;
            frame.insert(key.clone(), v);
        }
        self.frames.push(Frame { names: frame, closed: f.built_in, outer: None });
        let mut done = Ok(None);
        for (p, default) in &f.params {
            if self.frames.last().unwrap().names.contains_key(p) { continue }
            match default.as_ref().map(|d| self.eval(d)) {
                Some(Ok(v)) => { self.frames.last_mut().unwrap().names.insert(p.clone(), v); }
                Some(Err(e)) => { done = Err(e); break }
                None => { done = fault(line, format!("{name} needs {p}. It is {}", how())); break }
            }
        }
        if done.is_ok() { done = self.block(&f.body) }
        self.frames.pop();
        match done {
            Ok(Some(v)) => Ok(v),
            Ok(None) => fault(line, format!("{name} never reaches a return")),
            Err(e) if f.built_in && e.line != line => fault(line, format!("in {name}: {}", e.text)),
            Err(e) => Err(e),
        }
    }
}
