//! The library: the materials that come with the app, and the ones you or an AI have added.

use crate::lang::{Control, Fault, Program, fault, hex, parse};
use crate::run::{Drawn, Oops, Val, draw, look_inside, num};
use crate::graph::Live;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

pub struct Material {
    pub name: String,
    pub program: Program,
    pub source: String,
    /// Where it was read from. The app's own have none.
    pub path: Option<PathBuf>,
    pub built_in: bool,
}

pub type Values = Map<String, Value>;

macro_rules! own { ($($name:literal)*) => { &[$(($name, include_str!(concat!("../materials/", $name, ".material")))),*] }; }
const OWN: &[(&str, &str)] = include!("../materials/list.in");

static BUILT_IN: LazyLock<Vec<Arc<Material>>> = LazyLock::new(|| {
    OWN.iter().map(|(name, source)| {
        let mut m = Material::new(name, source).unwrap_or_else(|e| panic!("{name}: {e}"));
        m.built_in = true;
        Arc::new(m)
    }).collect()
});

/// Your folder: Documents/Texture Maker. Materials you add live in it, and textures are saved there.
pub fn home() -> PathBuf {
    if let Some(p) = std::env::var_os("TEXMAKER_HOME") {
        return p.into();
    }
    dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default().join("Texture Maker")
}

pub fn folder() -> PathBuf {
    home().join("materials")
}

/// The app's materials.
pub fn built_in() -> &'static [Arc<Material>] {
    &BUILT_IN
}

/// Materials from your folder, and the files in it that have a mistake.
pub fn yours() -> (Vec<Arc<Material>>, Vec<(String, Fault)>) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "material")).collect();
    files.sort();
    let (mut good, mut bad) = (vec![], vec![]);
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if built_in().iter().any(|m| m.name == name) {
            bad.push((name, Fault { line: 0, text: "a built-in material already has this name. Rename the file".into() }));
            continue;
        }
        match std::fs::read_to_string(&path).map_err(|e| Fault { line: 0, text: e.to_string() }).and_then(|s| Material::new(&name, &s)) {
            Ok(mut m) => { m.path = Some(path); good.push(Arc::new(m)) }
            Err(e) => bad.push((name, e)),
        }
    }
    (good, bad)
}

pub fn all() -> Vec<Arc<Material>> {
    built_in().iter().cloned().chain(yours().0).collect()
}

/// What a search finds: a material and which picture of it. 0 is the material as it comes, 1 its first look, and so on.
pub type Entry = (Arc<Material>, usize);

/// Every material with every look, in the order of the library.
pub fn entries(list: &[Arc<Material>]) -> impl Iterator<Item = Entry> {
    list.iter().flat_map(|m| (0..=m.program.looks.len()).map(move |k| (m.clone(), k)))
}

/// Words that people type, and what the library calls it.
pub const ALSO: &[(&str, &str)] = &[
    ("decal overlay", "sticker"), ("tire", "tyre"), ("mold", "mould"), ("gray", "grey"), ("sidewalk footpath curb", "pavement"), ("highway freeway tarmac", "asphalt road"),
    ("floorboard decking", "plank parquet"), ("hardwood laminate", "parquet plank"), ("timber lumber", "wood plank"), ("aluminum titanium chrome", "brushed bare"), ("bronze", "brass copper"), ("mirror", "polished glass"),
    ("lawn turf yard", "grass"), ("foliage bush hedge shrub", "leaves"), ("trunk", "bark"), ("magma", "lava"), ("smoke", "soot scorch"), ("explosion bomb grenade", "scorch blast"), ("drywall render", "plaster"),
    ("roofing thatch", "roof shingle"), ("linoleum vinyl", "tile plastic"), ("sapphire jewel gemstone amethyst", "crystal"), ("denim jean velvet canvas cotton linen", "fabric cloth"), ("reptile lizard crocodile", "scale"), ("pelt hair", "fur"),
    ("skull skeleton", "bone"), ("gore guts", "flesh blood meat"), ("graffiti", "paint chalk"), ("corroded corrosion oxidized", "rust"), ("damage broken destroyed", "crack bullet ruin"), ("gun shot weapon", "bullet"),
    ("sewer", "manhole drain"), ("robot spaceship starship", "panel"), ("computer electronic cyberpunk", "circuit neon"), ("stylized stylised anime toon lowpoly", "cartoon"), ("money treasure", "coin gold"),
    ("medieval dungeon fortress", "castle timbered"), ("fantasy", "rune magic crystal"), ("horror scary halloween", "blood web bone"), ("apocalypse postapocalyptic abandoned", "ruin rust overgrown"), ("camping", "tent tarpaulin log"),
];

/// The entries that fit all words, best first; if none does, those that fit any of them.
/// A word in the description alone finds only the material itself, not each of its looks.
pub fn search(list: &[Arc<Material>], text: &str) -> Vec<Entry> {
    let split = |text: &str| -> Vec<String> { text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
        .map(|w| if w.len() > 3 && !w.ends_with("ss") { w.trim_end_matches('s').to_string() } else { w.to_string() }).collect() };
    let words = split(text);
    if words.is_empty() { return entries(list).collect() }
    // Every word with the ones that mean about the same, which count a little less.
    let near: Vec<Vec<(&str, u32)>> = words.iter().map(|w| std::iter::once((w.as_str(), 0)).chain(ALSO.iter().filter(|a| a.0.split(' ').any(|x| x == w || x.strip_suffix('s') == Some(w))).flat_map(|a| a.1.split(' ')).map(|x| (x, 1))).collect()).collect();
    let starts = |t: &str, w: &str| t.split(|c: char| !c.is_alphanumeric()).any(|x| x.starts_with(w));
    let inside = |t: &str, w: &str| w.len() > 3 && t.contains(w); // "stone" finds cobblestone, but "ore" not forest
    let mut found: Vec<(u32, Vec<bool>, Entry)> = vec![];
    for m in list {
        let photo = m.name == "from_photo";
        let (name, group, about) = (if photo { "your picture photo image".into() } else { m.name.replace('_', " ").to_lowercase() }, m.program.group.to_lowercase(), m.program.about.to_lowercase());
        let of_material: Vec<u32> = near.iter().map(|all| all.iter().map(|(w, less)| (if starts(&name, w) { 6 } else if inside(&name, w) { 4 } else if starts(&group, w) { 3 } else { 0u32 }).saturating_sub(*less)).max().unwrap()).collect();
        for k in 0..=m.program.looks.len() {
            let look = if k > 0 { m.program.looks[k - 1].0.to_lowercase() } else { String::new() };
            let points: Vec<u32> = near.iter().zip(&of_material).map(|(all, own)| all.iter().map(|(w, less)| {
                let l = if starts(&look, w) { 8 } else if inside(&look, w) { 5 } else { 0u32 };
                l.saturating_sub(*less).max(*own).max(starts(&about, w) as u32)
            }).max().unwrap()).collect();
            if points.iter().max().is_some_and(|p| *p > (k > 0) as u32) { found.push((points.iter().sum::<u32>() + if k == 0 && split(&name) == words { 9 } else { 0 }, points.iter().map(|p| *p > 0).collect(), (m.clone(), k))) }
        }
    }
    if found.iter().any(|f| f.1.iter().all(|x| *x)) { found.retain(|f| f.1.iter().all(|x| *x)) }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|f| f.2).collect()
}

/// The ready-made picture of every built-in entry in one sheet, made by `texmaker thumbs`.
pub const SHEET: &[u8] = include_bytes!("../assets/thumbs.jpg");
pub const SHEET_ACROSS: usize = 10;
pub const SHEET_SIDE: u32 = 128;

/// Where a built-in entry stands in the sheet.
pub fn in_sheet(m: &Material, k: usize) -> Option<usize> {
    static FIRST: LazyLock<HashMap<&str, usize>> = LazyLock::new(|| {
        let mut n = 0;
        built_in().iter().filter(|m| m.name != "from_photo").map(|m| { let at = n; n += 1 + m.program.looks.len(); (m.name.as_str(), at) }).collect()
    });
    if m.built_in { Some(FIRST.get(m.name.as_str())? + k) } else { None }
}

pub fn find(name: &str) -> Result<Arc<Material>, String> {
    if let Some(m) = built_in().iter().find(|m| m.name == name) {
        return Ok(m.clone());
    }
    // One of yours. The window asks often, so a file that did not change is not read again.
    static READ: Mutex<Vec<(PathBuf, SystemTime, Arc<Material>)>> = Mutex::new(vec![]);
    let path = folder().join(format!("{name}.material"));
    let time = if good_name(name).is_ok() { std::fs::metadata(&path).and_then(|m| m.modified()).ok() } else { None };
    if let Some((.., m)) = READ.lock().unwrap().iter().find(|r| r.0 == path && Some(r.1) == time) { return Ok(m.clone()) }
    let (good, bad) = yours();
    if let Some(m) = good.iter().find(|m| m.name == name) {
        if let Some(t) = time { let mut r = READ.lock().unwrap(); r.retain(|r| r.0 != path); r.push((path, t, m.clone())) }
        return Ok(m.clone());
    }
    if let Some((_, e)) = bad.iter().find(|b| b.0 == name) {
        return Err(format!("your material {name} has a mistake. {e}"));
    }
    // Often it is there under another name, or as a look: "thatch" is straw.
    let all: Vec<_> = built_in().iter().chain(&good).cloned().collect();
    let mut like: Vec<String> = vec![];
    for (m, k) in search(&all, &name.replace(['_', '-'], " ")) {
        let one = if k == 0 { m.name.clone() } else { format!("{} with the look \"{}\"", m.name, m.program.looks[k - 1].0) };
        if like.len() < 6 && !like.contains(&one) { like.push(one) }
    }
    let like = if like.is_empty() { crate::lang::closest(name, all.iter().map(|m| m.name.as_str())) } else { format!(" These may be what you mean: {}.", like.join(", ")) };
    Err(format!("There is no material called \"{name}\".{like} list_materials (texmaker list) shows all of them"))
}

pub fn good_name(name: &str) -> Result<(), String> {
    let fine = name.len() <= 64 && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
    // Windows keeps these names for itself.
    let taken = ["con", "prn", "aux", "nul"].contains(&name.to_lowercase().as_str())
        || name.len() == 4 && ["com", "lpt"].contains(&name[..3].to_lowercase().as_str()) && name.as_bytes()[3].is_ascii_digit();
    if fine && !taken { Ok(()) } else { Err("the name may only use letters, digits, - and _ (up to 64)".into()) }
}

/// Add a material to your folder, so the window and the AI tools list it.
pub fn save(name: &str, source: &str, replace: bool) -> Result<PathBuf, String> {
    good_name(name)?;
    if built_in().iter().any(|m| m.name == name) || name == "prelude" {
        return Err(format!("{name} is the name of a built-in material. Pick another name"));
    }
    let m = Material::new(name, source).map_err(|e| e.to_string())?;
    m.make(&m.resolve(&Map::new()).unwrap_or_default(), 256, 1, 1.0, Live::default()).map_err(|e| match e { Oops::Fault(f) => f.to_string(), Oops::Stopped => String::new() })?;
    let path = folder().join(format!("{name}.material"));
    if path.exists() && !replace {
        return Err(format!("you already have a material called {name}. Pick another name, or say that it should be replaced"));
    }
    std::fs::create_dir_all(folder()).and_then(|_| std::fs::write(&path, source)).map_err(|e| format!("{} could not be written: {e}", path.display()))?;
    Ok(path)
}

fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }.filter(|x: &f64| x.is_finite())
}

fn plain(v: &Value) -> String {
    if let Value::String(s) = v { s.clone() } else { v.to_string() }
}

impl Control {
    pub fn default(&self) -> Value {
        match self {
            Control::Dial { default } => json!(default),
            Control::Count { default, .. } => json!(default),
            Control::Color { default } => json!(default),
            Control::Choice { options } => json!(options[0]),
            Control::Picture => Value::Null,
        }
    }

    /// Check a value and bring it into its usual form.
    pub fn read(&self, name: &str, v: &Value) -> Result<Value, String> {
        match self {
            Control::Dial { .. } => {
                let x = as_number(v).ok_or_else(|| format!("{name} must be a number from 0 to 1, got {}", plain(v)))?;
                if (0.0..=1.0).contains(&x) { Ok(json!(x)) } else { Err(format!("{name} must be from 0 to 1, got {x}")) }
            }
            Control::Count { lo, hi, step, .. } => {
                let x = as_number(v).ok_or_else(|| format!("{name} must be a whole number, got {}", plain(v)))?;
                if x.fract() != 0.0 || x < *lo as f64 || x > *hi as f64 { return Err(format!("{name} must be a whole number from {lo} to {hi}, got {x}")) }
                Ok(json!((x as i64 + step - 1).div_euclid(*step) * step)) // up to the next step, so that it tiles
            }
            Control::Color { .. } => {
                let s = plain(v);
                if hex(&s).is_none() { return Err(format!("{name} must be a hex colour like #8a5a33, got {s}")) }
                let s = s.trim().trim_start_matches('#').to_lowercase();
                Ok(json!(format!("#{}", if s.len() == 3 { s.chars().flat_map(|c| [c, c]).collect() } else { s })))
            }
            Control::Choice { options } => {
                let s = plain(v);
                if options.contains(&s) { Ok(json!(s)) } else { Err(format!("{name} must be one of {}, got {s}", options.join(", "))) }
            }
            Control::Picture => {
                let s = if v.is_null() { String::new() } else { plain(v) };
                if s.is_empty() { return Err(format!("{name} is missing: give the full path of a picture file")) }
                let path = Path::new(&s);
                if !path.is_file() { return Err(format!("{name}: there is no file at {s}")) }
                let full = std::path::absolute(path).unwrap_or(path.into());
                let size = image::image_dimensions(&full).map_err(|_| format!("{name}: {} is not a picture that can be read", full.file_name().unwrap_or_default().to_string_lossy()))?;
                if size.0.min(size.1) < 64 { return Err(format!("{name}: the picture must be at least 64 pixels wide and high")) }
                Ok(json!(full.to_string_lossy()))
            }
        }
    }

    pub fn spec(&self, about: &str) -> Value {
        match self {
            Control::Dial { default } => json!({"type": "number", "min": 0, "max": 1, "default": default, "about": about}),
            Control::Count { default, lo, hi, step } => {
                let more = if *step > 1 { format!(" Rounded up to a multiple of {step} so it tiles.") } else { String::new() };
                json!({"type": "integer", "min": lo, "max": hi, "default": default, "about": format!("{about}{more}")})
            }
            Control::Color { default } => json!({"type": "color", "default": default, "about": about}),
            Control::Choice { options } => json!({"type": "choice", "options": options, "default": options[0], "about": about}),
            Control::Picture => json!({"type": "picture", "default": null, "about": about}),
        }
    }
}

impl Material {
    pub fn new(name: &str, source: &str) -> Result<Material, Fault> {
        let program = parse(source, false)?;
        let m = Material { name: name.into(), program, source: source.into(), path: None, built_in: false };
        for (look, set, line) in &m.program.looks {
            for (key, value) in set {
                let Some(c) = m.control(key) else { return fault(*line, format!("the look \"{look}\" sets {key}, but there is no such control")) };
                if let Err(e) = c.read(key, &json!(value)) { return fault(*line, format!("the look \"{look}\": {e}")) }
            }
        }
        Ok(m)
    }

    pub fn control(&self, name: &str) -> Option<&Control> {
        self.program.controls.iter().find(|c| c.0 == name).map(|c| &c.1)
    }

    /// The controls of a ready-made look.
    pub fn look(&self, name: &str) -> Option<Values> {
        let (_, set, _) = self.program.looks.iter().find(|l| l.0.eq_ignore_ascii_case(name))?;
        Some(set.iter().map(|(k, v)| (k.clone(), self.control(k).unwrap().read(k, &json!(v)).unwrap())).collect())
    }

    /// "Emerald" for the look number k, nothing for the material as it comes.
    pub fn look_name(&self, k: usize) -> Option<&str> {
        k.checked_sub(1).and_then(|k| self.program.looks.get(k)).map(|l| l.0.as_str())
    }

    /// All controls of the look number k; 0 is the material as it comes.
    pub fn entry(&self, k: usize) -> Result<Values, String> {
        self.resolve(&self.look_name(k).and_then(|n| self.look(n)).unwrap_or_default())
    }

    /// Fill in what was left out, and check the rest.
    pub fn resolve(&self, given: &Values) -> Result<Values, String> {
        let known = || self.program.controls.iter().map(|c| c.0.as_str());
        if let Some(k) = given.keys().find(|k| self.control(k).is_none()) {
            return Err(format!("{} has no control called {k}.{} It has: {}", self.name, crate::lang::closest(k, known()), known().collect::<Vec<_>>().join(", ")));
        }
        self.program.controls.iter().map(|(k, c, ..)| Ok((k.clone(), match given.get(k) { Some(v) => c.read(k, v)?, None => c.read(k, &c.default())? }))).collect()
    }

    pub fn spec(&self) -> Value {
        json!({
            "about": self.program.about, "group": self.program.group,
            "controls": self.program.controls.iter().map(|(k, c, about, _)| (k.clone(), c.spec(about))).collect::<Map<_, _>>(),
            "looks": self.program.looks.iter().map(|l| (l.0.clone(), Value::Object(self.look(&l.0).unwrap()))).collect::<Map<_, _>>(),
        })
    }

    /// The controls as the code sees them.
    fn start(&self, values: &Values) -> HashMap<String, Val> {
        values.iter().map(|(k, v)| (k.clone(), self.value(k, v))).collect()
    }

    /// One control as the code sees it.
    pub(crate) fn value(&self, k: &str, v: &Value) -> Val {
        match v {
            Value::Number(x) => num(x.as_f64().unwrap()),
            Value::String(s) => match self.control(k) {
                Some(Control::Color { .. }) => Val::V(hex(s).unwrap().map(crate::graph::S::C)),
                _ => Val::Str(s.as_str().into()),
            },
            _ => num(0.0),
        }
    }

    /// Single steps of the code as pictures.
    pub fn look_inside(&self, values: &Values, n: usize, seed: u32, names: &[String], live: Live) -> Result<Vec<Vec<Vec<f32>>>, Oops> {
        look_inside(&self.program.body, self.start(values), n, seed, names, live)
    }

    /// Run the code without drawing anything, to find mistakes at once.
    pub fn check(&self, values: &Values) -> Result<(), Fault> { crate::run::check(&self.program.body, self.start(values)) }

    /// Draw it. `values` must come from `resolve`.
    pub fn make(&self, values: &Values, n: usize, seed: u32, relief: f32, live: Live) -> Result<Drawn, Oops> {
        let mut d = draw(&self.program.body, self.start(values), n, seed, live)?;
        d.notes.extend(self.program.idle.iter().map(|c| format!("The control {c} does nothing: the code never uses it.")));
        if relief != 1.0 {
            d.height.iter_mut().for_each(|h| *h *= relief);
            if let Some([x, y, z]) = &mut d.normal {
                for i in 0..x.len() {
                    let (a, b) = (x[i] * relief, y[i] * relief);
                    let len = 1.0 / (a * a + b * b + z[i] * z[i]).sqrt().max(1e-9);
                    (x[i], y[i], z[i]) = (a * len, b * len, z[i] * len);
                }
            }
        }
        Ok(d)
    }
}
