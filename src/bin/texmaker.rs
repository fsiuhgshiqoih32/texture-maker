//! Texture Maker without a window: the command line, and the connector for AI apps.

use serde_json::{Map, Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use texmaker::core::{self, ENGINES, Recipe};
use texmaker::lang::Control;
use texmaker::materials::{self, Material};
use texmaker::{VERSION, guide, server, update};

const HELP: &str = "Texture Maker without a window.

  texmaker list [WORD]            the materials and looks, or those that match a word
  texmaker show MATERIAL          its controls, looks and code
  texmaker guide                  how to write your own material
  texmaker preview MATERIAL ...   draw a preview picture (several materials: side by side)
  texmaker match MATERIAL PHOTO   find the settings that come closest to a photo
  texmaker make MATERIAL ...      write all maps and a .glb
  texmaker set FILE               write several textures that belong together (--draft PICTURE: only show them)
  texmaker add FILE               put a .material file into your library (--replace to overwrite)
  texmaker gallery [MATERIAL ...] all materials in one picture (--looks: every look too, --out FILE)
  texmaker update                 get the newest version from GitHub (--check: only look)
  texmaker serve                  run as a connector for AI apps (MCP over stdin and stdout)

MATERIAL is a name from the list, or a .material file.

For preview and make:
  -s, --set CONTROL=VALUE         change a control; can be used many times
  --look NAME                     start from a ready-made look
  --seed N                        another variation
  --relief X                      depth of the bumps, 0 to 4
  --tiles N                       up to 9 different tiles that fit together in any order, for large floors
  --recipe FILE                   start from a saved _recipe.json

For preview:
  --out FILE                      default preview.jpg
  --seed 1,2,3   --look A,B       compare up to 6 seeds or looks side by side
  --close X,Y,WIDTH               where the close-up looks, in tile widths (default 0.5,0.5,0.4)
  --compare PICTURE               show a reference picture next to it
  --as floor|wall                 how the view like in a game shows it (default: what suits it)
  --tile-meters N                 how wide one tile is in that view, default 2
  --beside MATERIAL               show a finished one of the library next to it; none leaves it out
  --show NAME,NAME                draw up to 6 single steps of the code instead, in grey

For match:
  --seconds N                     how long to search, default 12
  --out FILE                      default preview.jpg

For set: a FILE like {\"name\": \"village\", \"shared\": {\"moss\": 0.4}, \"textures\": [{\"name\": \"wall\", \"material\": \"half_timbered\"}, ...]}

For make and set:
  --size N                        256, 512, 1024 (default), 2048 or 4096
  --engine NAME                   blender (default), roblox, unity, unreal or godot
  --name NAME                     name of the folder and files
  --out FOLDER                    default textures
  --replace                       overwrite an earlier texture of this name";

fn main() -> ExitCode {
    texmaker::be_polite();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(text) => {
            // Whoever reads this may stop early; that is no error.
            if !text.is_empty() { let _ = writeln!(std::io::stdout(), "{text}"); }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

struct Args {
    names: Vec<String>,
    options: Vec<(String, String)>,
}

const FLAGS: [&str; 3] = ["--replace", "--looks", "--check"];

fn read(args: &[String], known: &[&str]) -> Result<Args, String> {
    let mut a = Args { names: vec![], options: vec![] };
    let mut it = args.iter();
    while let Some(x) = it.next() {
        if !x.starts_with('-') || x.len() == 1 {
            a.names.push(x.clone());
            continue;
        }
        let (key, value) = match x.split_once('=') { Some((k, v)) if x.starts_with("--") => (k, Some(v.to_string())), _ => (x.as_str(), None) };
        let key = if key == "-s" { "--set" } else { key };
        if !known.contains(&key) { return Err(format!("there is no option {key} here. Run texmaker help")) }
        let value = if FLAGS.contains(&key) { String::new() } else { value.or_else(|| it.next().cloned()).ok_or_else(|| format!("{key} needs a value"))? };
        a.options.push((key.into(), value));
    }
    Ok(a)
}

impl Args {
    fn get(&self, key: &str) -> Option<&str> {
        self.options.iter().rfind(|o| o.0 == key).map(|o| o.1.as_str())
    }

    /// The settings for one material of the command.
    fn job(&self, material: Option<&str>) -> Result<Map<String, Value>, String> {
        let mut job = match self.get("--recipe") {
            Some(f) => serde_json::from_str::<Map<String, Value>>(&std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?).map_err(|e| format!("{f} is not a recipe: {e}"))?,
            None => Map::new(),
        };
        if let Some(m) = material {
            if job.get("material").is_some_and(|x| x != m) { return Err("the recipe is for another material".into()) }
            if m.ends_with(".material") {
                let file = Path::new(m);
                job.insert("code".into(), json!(std::fs::read_to_string(file).map_err(|e| format!("{m}: {e}"))?));
                job.insert("material".into(), json!(file.file_stem().unwrap().to_string_lossy()));
            } else {
                job.insert("material".into(), json!(m));
            }
        }
        for key in ["look", "seed", "relief", "tiles"] {
            if let Some(v) = self.get(&format!("--{key}")) { job.insert(key.into(), json!(v)); }
        }
        let mut controls = job.remove("controls").and_then(|c| if let Value::Object(c) = c { Some(c) } else { None }).unwrap_or_default();
        for (_, v) in self.options.iter().filter(|o| o.0 == "--set") {
            let (k, v) = v.split_once('=').ok_or_else(|| format!("'{v}' should look like rust=0.6"))?;
            controls.insert(k.trim().into(), json!(v.trim()));
        }
        job.insert("controls".into(), Value::Object(controls));
        Ok(job)
    }
}

const SHARED: [&str; 7] = ["--set", "--look", "--seed", "--relief", "--tiles", "--recipe", "--out"];

fn run(args: &[String]) -> Result<String, String> {
    let Some((command, rest)) = args.split_first() else { return Ok(HELP.into()) };
    let one = |a: &Args| a.names.first().cloned().ok_or_else(|| "which one? Give a name from texmaker list".to_string());
    let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap();
    match command.as_str() {
        "help" | "-h" | "--help" | "/?" => Ok(HELP.into()),
        "version" | "-V" | "--version" => Ok(format!("Texture Maker {VERSION}, made by PCL Studios")),
        "list" => Ok(server::library(&rest.join(" "))),
        "guide" => Ok(guide::text()),
        "show" => {
            let m = materials::find(&one(&read(rest, &[])?)?)?;
            Ok(format!("{}\n\n{}", pretty(&m.spec()), m.source))
        }
        "add" => {
            let a = read(rest, &["--replace"])?;
            let file = PathBuf::from(one(&a)?);
            let source = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            materials::save(&name, &source, a.get("--replace").is_some()).map(|p| format!("Saved to {}", p.display()))
        }
        "check" => { // every built-in material and look must draw without complaints
            let read = |n: &String| if n.ends_with(".material") { Ok(Recipe::read(&Args { names: vec![], options: vec![] }.job(Some(n))?)?.material) } else { materials::find(n) };
            let list: Vec<_> = if rest.is_empty() { materials::all() } else { rest.iter().map(read).collect::<Result<_, _>>()? };
            list.iter().map(|m| check(m)).collect::<Result<Vec<_>, _>>().map(|l| l.concat())
        }
        "thumbs" => { // for assets/thumbs.jpg, the ready-made pictures of all materials and looks
            let out = one(&read(rest, &[])?)?;
            let list: Vec<_> = materials::entries(materials::built_in()).filter(|e| e.0.name != "from_photo").collect();
            let (across, side) = (materials::SHEET_ACROSS, materials::SHEET_SIDE);
            let mut all = image::RgbImage::new(side * across as u32, side * list.len().div_ceil(across) as u32);
            for (i, ball) in core::balls(&list, side as usize)?.iter().enumerate() {
                image::imageops::replace(&mut all, ball, (i % across) as i64 * side as i64, (i / across) as i64 * side as i64);
            }
            std::fs::write(&out, core::jpeg(&all, 86)).map_err(|e| format!("{out}: {e}"))?;
            Ok(format!("{} pictures: {out}", list.len()))
        }
        "gallery" => {
            let a = read(rest, &["--out", "--looks", "--across"])?;
            let list: Vec<_> = if a.names.is_empty() { materials::all().into_iter().filter(|m| m.name != "from_photo").collect() } else { a.names.iter().map(|n| Ok(Recipe::read(&a.job(Some(n))?)?.material)).collect::<Result<_, String>>()? };
            let list: Vec<_> = materials::entries(&list).filter(|e| e.1 == 0 || a.get("--looks").is_some()).collect();
            let across = a.get("--across").map_or(Ok(8), str::parse).map_err(|_| "--across needs a number")?;
            let out = a.get("--out").unwrap_or("gallery.jpg");
            std::fs::write(out, core::jpeg(&core::gallery(&list, across)?, 88)).map_err(|e| format!("{out}: {e}"))?;
            Ok(format!("Picture: {out}"))
        }
        "preview" => {
            let a = read(rest, &[&SHARED[..], &["--compare", "--show", "--close", "--as", "--tile-meters", "--beside"]].concat())?;
            let (picture, report) = if let Some(s) = a.get("--show") {
                let names: Vec<String> = s.split(',').map(|s| s.trim().to_string()).collect();
                core::inside(&Recipe::read(&a.job(a.names.first().map(String::as_str))?)?, &names)?
            } else if a.names.len() > 1 || ["--seed", "--look"].iter().any(|k| a.get(k).is_some_and(|v| v.contains(','))) {
                let split = |key: &str| a.get(key).map_or(vec![None], |v| v.split(',').map(|x| Some(json!(x.trim()))).collect());
                let mut list = vec![];
                for name in if a.names.is_empty() { vec![None] } else { a.names.iter().map(|n| Some(n.as_str())).collect() } {
                    for look in split("--look") { for seed in split("--seed") {
                        let mut job = a.job(name)?;
                        for (k, v) in [("look", &look), ("seed", &seed)] { if let Some(v) = v { job.insert(k.into(), v.clone()); } }
                        list.push(Recipe::read(&job)?);
                    } }
                }
                if list.len() > 6 { return Err(format!("that is {} versions; up to 6 fit in one picture", list.len())) }
                core::versions(&list, &look(&a)?)?
            } else {
                core::preview(&Recipe::read(&a.job(a.names.first().map(String::as_str))?)?, &look(&a)?)?
            };
            let out = a.get("--out").unwrap_or("preview.jpg");
            std::fs::write(out, picture).map_err(|e| format!("{out}: {e}"))?;
            Ok(format!("{}\nPicture: {out}", pretty(&report)))
        }
        "match" => {
            let a = read(rest, &[&SHARED[..], &["--seconds"]].concat())?;
            let [material, photo] = &a.names[..] else { return Err("give a material and a picture: texmaker match brick wall.jpg".into()) };
            let seconds = a.get("--seconds").map_or(Ok(12.0), str::parse::<f64>).map_err(|_| "--seconds needs a number")?;
            let (_, picture, report) = texmaker::fit::matched(&Recipe::read(&a.job(Some(material))?)?, photo, seconds.clamp(1.0, 600.0), &[])?;
            let out = a.get("--out").unwrap_or("preview.jpg");
            std::fs::write(out, picture).map_err(|e| format!("{out}: {e}"))?;
            Ok(format!("{}\nPicture: {out}", pretty(&report)))
        }
        "make" => {
            let a = read(rest, &[&SHARED[..], &["--size", "--engine", "--name", "--replace"]].concat())?;
            let job = a.job(a.names.first().map(String::as_str))?;
            let r = Recipe::read(&job)?;
            let size = a.get("--size").map(|s| json!(s)).or(job.get("size").cloned()).map_or(Ok(1024), |v| core::read_size(&v))?;
            let engine = a.get("--engine").or(job.get("engine").and_then(Value::as_str)).unwrap_or(ENGINES[0].0).to_string();
            let name = a.get("--name").unwrap_or(&r.material.name).to_string();
            let out = PathBuf::from(a.get("--out").unwrap_or("textures"));
            if core::place(&name, &out)?.1 && a.get("--replace").is_none() {
                return Err(format!("there already is a texture called {name} in {}. Add --replace to overwrite it, or --name to pick another name", out.display()));
            }
            Ok(pretty(&core::export(&r, size, &engine, Some(&name), &out)?.1))
        }
        "set" => {
            let a = read(rest, &["--out", "--name", "--size", "--engine", "--replace", "--draft"])?;
            let file = one(&a)?;
            let job: Map<String, Value> = serde_json::from_str(&std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?).map_err(|e| format!("{file} is not a set: {e}"))?;
            if let Some(picture) = a.get("--draft") {
                let (jpeg, report) = texmaker::set::show(&job)?;
                std::fs::write(picture, jpeg).map_err(|e| format!("{picture}: {e}"))?;
                return Ok(format!("{}\nPicture: {picture}", pretty(&report)));
            }
            let given = |k: &str| a.get(&format!("--{k}")).or(job.get(k).and_then(Value::as_str));
            let name = given("name").ok_or("the set needs a name: --name old_village, or \"name\" in the file")?;
            let size = a.get("--size").map(|s| json!(s)).or(job.get("size").cloned()).map_or(Ok(1024), |v| core::read_size(&v))?;
            Ok(pretty(&texmaker::set::make(&job, name, size, given("engine").unwrap_or(ENGINES[0].0), Path::new(a.get("--out").unwrap_or("textures")), a.get("--replace").is_some())?.1))
        }
        "update" => {
            let a = read(rest, &["--check"])?;
            let Some(new) = update::look()? else { return Ok(format!("{VERSION} is the newest version")) };
            if a.get("--check").is_some() { return Ok(format!("Version {} is out, this is {VERSION}. texmaker update gets it, or {}", new.version, update::PAGE)) }
            let folder = update::home().ok_or_else(|| format!("version {} is out, but this program is not in the folder of a release. Get it from {}", new.version, update::PAGE))?;
            update::put(&update::fetch(&new, |_| true)?, &folder)?;
            Ok(format!("Version {} is in place. Programs that are still running keep {VERSION} until they start again.", new.version))
        }
        "serve" => texmaker::server::serve().map(|_| String::new()).map_err(|e| e.to_string()),
        _ => Err(format!("there is no command {command}. Run texmaker help")),
    }
}

fn look(a: &Args) -> Result<core::Look, String> {
    core::Look::read(&[("compare_with", "--compare"), ("close_up", "--close"), ("as", "--as"), ("tile_meters", "--tile-meters"), ("beside", "--beside")].iter().filter_map(|(k, o)| Some((k.to_string(), json!(a.get(o)?)))).collect())
}

fn check(m: &Arc<Material>) -> Result<String, String> {
    if m.program.controls.iter().any(|c| c.1 == Control::Picture) { return Ok(String::new()) }
    let mut out = String::new();
    for look in std::iter::once(None).chain(m.program.looks.iter().map(|l| Some(l.0.clone()))) {
        let mut job = Map::from_iter([("code".to_string(), json!(m.source)), ("material".to_string(), json!(m.name))]);
        if let Some(l) = &look { job.insert("look".into(), json!(l)); }
        let r = Recipe::read(&job)?;
        let start = std::time::Instant::now();
        let s = r.make(1024)?;
        let took = start.elapsed().as_secs_f32();
        let c = core::measure(&s);
        out += &format!("{:<16} {:<20} {took:.2}s {} contrast {} rough {} height {} {}\n", m.name, look.as_deref().unwrap_or("-"), c["average_color"].as_str().unwrap(), c["contrast"],
            c["roughness_range"], c["height_scale"], c["advice"].as_array().unwrap().iter().map(|a| format!("\n      ! {}", a.as_str().unwrap())).collect::<String>());
    }
    for (name, c, ..) in &m.program.controls { // every control at both ends
        let ends = match c {
            Control::Dial { .. } => vec![json!(0), json!(1)],
            Control::Count { lo, hi, .. } => vec![json!(lo), json!(hi)],
            Control::Color { .. } => vec![json!("#000"), json!("#ffffff")],
            Control::Choice { options } => options.iter().map(|o| json!(o)).collect(),
            Control::Picture => continue,
        };
        for v in ends { out += &trouble(m, &format!("{name}={v}"), Map::from_iter([(name.clone(), v)]), 1)?.1; }
    }
    for high in [false, true] {
        let all = m.program.controls.iter().filter_map(|(k, c, ..)| Some((k.clone(), match c { Control::Dial { .. } => json!(high as u8), Control::Count { lo, hi, .. } => json!(if high { hi } else { lo }), _ => return None }))).collect();
        out += &trouble(m, if high { "all highest" } else { "all lowest" }, all, 1)?.1;
    }
    let mean = |f: &[f32]| f.iter().map(|x| *x as f64).sum::<f64>() / f.len() as f64;
    let plain = Recipe { material: m.clone(), controls: m.resolve(&Map::new())?, seed: 1, relief: 1.0, tiles: 1 };
    let (a, b) = (plain.make(512)?, plain.make(1024)?);
    for (what, a, b, room) in [("green", &a.color[1], &b.color[1], 0.03), ("rough", &a.rough, &b.rough, 0.04), ("metal", &a.metal, &b.metal, 0.05), ("height", &a.height, &b.height, 0.006)] {
        if (mean(a) - mean(b)).abs() >= room { out += &format!("      ! {what} differs between 512 and 1024: {:.3} {:.3}\n", mean(a), mean(b)) }
    }
    if trouble(m, "", Map::new(), 1)?.0 == trouble(m, "", Map::new(), 2)?.0 { out += "      ! ignores the seed\n" }
    Ok(out)
}

/// The colour map with these settings, and what is wrong with the drawing.
fn trouble(m: &Arc<Material>, what: &str, given: Map<String, Value>, seed: u32) -> Result<(Vec<f32>, String), String> {
    let s = Recipe { material: m.clone(), controls: m.resolve(&given)?, seed, relief: 1.0, tiles: 1 }.make(256).map_err(|e| format!("{} {what}: {e}", m.name))?;
    let mut bad = vec![];
    let out = |f: &[f32]| f.iter().any(|x| !(0.0..=1.0).contains(x));
    for (map, wrong) in [("color", s.color.iter().any(|f| out(f))), ("rough", out(&s.rough)), ("metal", out(&s.metal)), ("alpha", s.alpha.as_ref().is_some_and(|a| out(a))), ("height", s.height.iter().any(|x| !x.is_finite()))] {
        if wrong { bad.push(format!("{map} leaves its range")) }
    }
    if let Some(n) = &s.normal && (0..n[0].len()).any(|i| ((n[0][i].powi(2) + n[1][i].powi(2) + n[2][i].powi(2)) - 1.0).abs() >= 0.01 || n[2][i] < 0.0) { bad.push("the normals are not of length 1".into()) }
    if let Some(x) = core::seam(&s).iter().find(|x| x.1 >= 1.6) { bad.push(format!("seam {} {:.2}", x.0, x.1)) }
    let [c, ..] = s.color;
    Ok((c, bad.into_iter().map(|b| format!("      ! {} {what}: {b}\n", m.name)).collect()))
}
