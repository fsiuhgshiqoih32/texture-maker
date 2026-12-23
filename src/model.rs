//! Reads a 3D model of your own, to see a texture on it: GLB, glTF, OBJ, STL and FBX. Only its shape
//! and its texture coordinates matter here; colours, bones and movement are left out.

use base64::Engine;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

pub type V3 = [f32; 3];

/// One corner of a triangle. `uv` counts downward, as in a picture.
#[derive(Clone, Copy, Debug)]
pub struct Corner { pub at: V3, pub normal: V3, pub uv: [f32; 2] }

/// Three corners each. The model is about 2 high or wide and stands in the middle.
#[derive(Clone, Debug)]
pub struct Model { pub corners: Vec<Corner>, /// Did the file have texture coordinates?
    pub mapped: bool, pub ground: f32 }

pub const KINDS: [&str; 5] = ["glb", "gltf", "obj", "fbx", "stl"];
/// More triangles than this would make the preview stutter.
const MOST: usize = 900_000;

/// Triangles as they come out of a file. A normal of 0 is still to be worked out.
#[derive(Default)]
struct Raw { corners: Vec<Corner>, mapped: bool }

type Res<T> = Result<T, String>;
/// Rows of a 4 by 4 matrix, without the last.
type Place = [[f64; 4]; 3];
const HERE: Place = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

fn after(a: &Place, b: &Place) -> Place { std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum::<f64>() + if c == 3 { a[r][3] } else { 0.0 })) }
fn put(m: &Place, p: V3) -> V3 { std::array::from_fn(|r| (m[r][0] * p[0] as f64 + m[r][1] * p[1] as f64 + m[r][2] * p[2] as f64 + m[r][3]) as f32) }
/// Normals turn with the cofactors, so that they stay upright on something that was squashed.
fn turn(m: &Place, n: V3) -> V3 {
    let c = |a: usize, b: usize, x: usize, y: usize| m[a][x] * m[b][y] - m[a][y] * m[b][x];
    let k = [[c(1, 2, 1, 2), c(1, 2, 2, 0), c(1, 2, 0, 1)], [c(2, 0, 1, 2), c(2, 0, 2, 0), c(2, 0, 0, 1)], [c(0, 1, 1, 2), c(0, 1, 2, 0), c(0, 1, 0, 1)]];
    norm(std::array::from_fn(|r| (k[r][0] * n[0] as f64 + k[r][1] * n[1] as f64 + k[r][2] * n[2] as f64) as f32))
}
fn flips(m: &Place) -> bool { (0..3).map(|k| m[0][k] * (m[1][(k + 1) % 3] * m[2][(k + 2) % 3] - m[1][(k + 2) % 3] * m[2][(k + 1) % 3])).sum::<f64>() < 0.0 }

fn sub(a: V3, b: V3) -> V3 { std::array::from_fn(|k| a[k] - b[k]) }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
fn norm(a: V3) -> V3 { let l = dot(a, a).sqrt(); if l > 1e-20 { a.map(|x| x / l) } else { [0.0; 3] } }

pub fn read(path: &Path) -> Res<Model> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bytes = || std::fs::read(path).map_err(|e| format!("{name} could not be read: {e}"));
    let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let raw = match kind.as_str() {
        "glb" => glb(&bytes()?),
        "gltf" => { let v: Value = serde_json::from_slice(&bytes()?).map_err(|_| format!("{name} is not a glTF file"))?; gltf(&v, None, path.parent()) }
        "obj" => obj(&String::from_utf8_lossy(&bytes()?)),
        "stl" => stl(&bytes()?),
        "fbx" => fbx(&bytes()?),
        "blend" => Err("Blender files cannot be opened here. In Blender choose File, Export, glTF, and open that file.".into()),
        _ => Err("3D models can be GLB, glTF, OBJ, FBX or STL files.".into()),
    }.map_err(|e| if e.ends_with('.') { e } else { format!("{name}: {e}.") })?;
    finish(raw).map_err(|e| format!("{name}: {e}."))
}

/// Same size for all, normals where the file has none.
fn finish(mut raw: Raw) -> Res<Model> {
    raw.corners.truncate(raw.corners.len() / 3 * 3);
    let list = &mut raw.corners;
    if list.iter().any(|c| c.at.iter().chain(&c.normal).chain(&c.uv).any(|x| !x.is_finite())) { return Err("some of its numbers are broken".into()) }
    if list.is_empty() { return Err("there is no surface in it".into()) }
    if list.len() / 3 > MOST { return Err(format!("it has {} triangles, and {MOST} are the most that can be shown", list.len() / 3)) }
    let (lo, hi) = list.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(a, b), c| (std::array::from_fn(|k| a[k].min(c.at[k])), std::array::from_fn(|k| b[k].max(c.at[k]))));
    let mid: V3 = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let around = list.iter().map(|c| { let d = sub(c.at, mid); d[0].hypot(d[2]) }).fold(0.0, f32::max);
    let scale = 1.0 / around.max((hi[1] - lo[1]) / 2.0);
    if !scale.is_finite() { return Err("it has no size".into()) }
    for c in list.iter_mut() { c.at = sub(c.at, mid).map(|x| x * scale) }
    if list.iter().any(|c| c.normal == [0.0; 3]) {
        // Smooth over gentle bends, sharp at real edges.
        let face: Vec<V3> = list.chunks_exact(3).map(|t| cross(sub(t[1].at, t[0].at), sub(t[2].at, t[0].at))).collect();
        let key = |p: V3| p.map(|x| (x * 1e5).round() as i32);
        let mut round: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (i, c) in list.iter().enumerate() { round.entry(key(c.at)).or_default().push(i as u32 / 3) }
        for i in 0..list.len() {
            if list[i].normal != [0.0; 3] { continue }
            let own = norm(face[i / 3]);
            let sum = round[&key(list[i].at)].iter().take(64).map(|f| face[*f as usize]).filter(|f| dot(norm(*f), own) > 0.6).fold([0.0; 3], |a: V3, b| std::array::from_fn(|k| a[k] + b[k]));
            list[i].normal = norm(sum);
        }
    }
    Ok(Model { ground: (lo[1] - mid[1]) * scale, mapped: raw.mapped, corners: raw.corners })
}

impl Model {
    /// Texture coordinates from all sides, for models that have none or bad ones.
    pub fn wrapped(&self) -> Vec<Corner> {
        self.corners.chunks_exact(3).flat_map(|t| {
            let n = cross(sub(t[1].at, t[0].at), sub(t[2].at, t[0].at));
            let a = n.map(f32::abs);
            [0, 1, 2].map(|k| {
                let p = t[k].at;
                let uv = if a[1] >= a[0] && a[1] >= a[2] { [p[0], p[2] * if n[1] < 0.0 { -1.0 } else { 1.0 }] } else if a[0] >= a[2] { [-p[2] * n[0].signum(), -p[1]] } else { [p[0] * n[2].signum(), -p[1]] };
                Corner { uv: uv.map(|x| x * 0.5 + 0.5), ..t[k] }
            })
        }).collect()
    }
}

// ------------------------------------------------------------------------ glTF

fn glb(b: &[u8]) -> Res<Raw> {
    let word = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize);
    let bad = || "this is not a GLB file".to_string();
    if b.get(..4) != Some(b"glTF") || word(4) != Some(2) { return Err(bad()) }
    let (mut at, mut json, mut bin) = (12, None, None);
    while let (Some(len), Some(kind)) = (word(at), word(at + 4)) {
        let data = b.get(at + 8..(at + 8).saturating_add(len)).ok_or_else(bad)?;
        match kind { 0x4E4F534A => json = Some(data), 0x004E4942 => { bin.get_or_insert(data); } _ => {} }
        at += 8 + len;
    }
    gltf(&serde_json::from_slice(json.ok_or_else(bad)?).map_err(|_| bad())?, bin, None)
}

fn gltf(g: &Value, bin: Option<&[u8]>, folder: Option<&Path>) -> Res<Raw> {
    for e in g["extensionsRequired"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if e.contains("draco") || e.contains("meshopt") { return Err("it is packed in a way that cannot be opened here. Export it without compression".into()) }
    }
    let buffers = g["buffers"].as_array().into_iter().flatten().map(|b| match b["uri"].as_str() {
        None => bin.map(<[u8]>::to_vec).ok_or("a part of it is missing".to_string()),
        Some(u) if u.starts_with("data:") => base64::engine::general_purpose::STANDARD.decode(u.split_once(',').map_or("", |x| x.1)).map_err(|_| "a part of it is broken".to_string()),
        Some(u) => {
            let u = u.replace("%20", " ");
            // Only files that lie beside it.
            if u.contains("..") || u.contains(':') || u.starts_with(['/', '\\']) { return Err(format!("it wants a file from elsewhere, {u}")) }
            std::fs::read(folder.ok_or("a part of it is missing")?.join(&u)).map_err(|_| format!("the file {u} that belongs to it is missing"))
        }
    }).collect::<Res<Vec<_>>>()?;
    let numbers = |k: &Value, want: usize| -> Res<Vec<f32>> {
        let bad = || "a part of it is broken".to_string();
        let a = &g["accessors"][k.as_u64().ok_or_else(bad)? as usize];
        let (count, kind) = (a["count"].as_u64().ok_or_else(bad)? as usize, a["componentType"].as_u64().ok_or_else(bad)?);
        let Some(v) = a["bufferView"].as_u64() else { return if count < 1 << 24 { Ok(vec![0.0; count * want]) } else { Err(bad()) } };
        let v = &g["bufferViews"][v as usize];
        let size = match kind { 5120 | 5121 => 1, 5122 | 5123 => 2, 5125 | 5126 => 4, _ => return Err(bad()) };
        let n = |v: &Value| v.as_u64().unwrap_or(0) as usize;
        let step = match n(&v["byteStride"]) { 0 => size * want, s => s };
        let start = n(&v["byteOffset"]).checked_add(n(&a["byteOffset"])).ok_or_else(bad)?;
        let data = buffers.get(n(&v["buffer"])).ok_or_else(bad)?;
        if count > 0 && start.saturating_add((count - 1).saturating_mul(step)).saturating_add(size * want) > data.len() { return Err(bad()) }
        let whole = a["normalized"].as_bool() == Some(true);
        Ok((0..count).flat_map(|i| (0..want).map(move |c| start + i * step + c * size)).map(|at| {
            let b = &data[at..at + size];
            match kind {
                5120 => b[0] as i8 as f32 / if whole { 127.0 } else { 1.0 },
                5121 => b[0] as f32 / if whole { 255.0 } else { 1.0 },
                5122 => i16::from_le_bytes([b[0], b[1]]) as f32 / if whole { 32767.0 } else { 1.0 },
                5123 => u16::from_le_bytes([b[0], b[1]]) as f32 / if whole { 65535.0 } else { 1.0 },
                5125 => f32::from_bits(u32::from_le_bytes(b.try_into().unwrap())), // kept bit by bit, for indices
                _ => f32::from_le_bytes(b.try_into().unwrap()),
            }
        }).collect())
    };
    let mut raw = Raw::default();
    let nodes = g["nodes"].as_array().map_or(&[][..], |x| x);
    let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_u64).map(|x| x as usize).collect::<Vec<_>>();
    let mut todo: Vec<(usize, Place, usize)> = match g["scenes"][g["scene"].as_u64().unwrap_or(0) as usize]["nodes"].as_array() {
        Some(_) => list(&g["scenes"][g["scene"].as_u64().unwrap_or(0) as usize]["nodes"]),
        None => { let below: Vec<usize> = nodes.iter().flat_map(|n| list(&n["children"])).collect(); (0..nodes.len()).filter(|k| !below.contains(k)).collect() }
    }.into_iter().map(|k| (k, HERE, 0)).collect();
    let mut seen = 0;
    while let Some((k, above, deep)) = todo.pop() {
        seen += 1;
        let Some(n) = nodes.get(k).filter(|_| deep < 200 && seen < 200_000) else { continue };
        let some = |name: &str, or: &[f64]| -> Vec<f64> { n[name].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).filter(|a| a.len() == or.len()).unwrap_or(or.to_vec()) };
        let own: Place = if n["matrix"].is_array() { let m = some("matrix", &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]); std::array::from_fn(|r| std::array::from_fn(|c| m[c * 4 + r])) } else {
            let (t, q, s) = (some("translation", &[0.0; 3]), some("rotation", &[0.0, 0.0, 0.0, 1.0]), some("scale", &[1.0; 3]));
            let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
            let r = [[1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)], [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)], [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)]];
            std::array::from_fn(|i| [r[i][0] * s[0], r[i][1] * s[1], r[i][2] * s[2], t[i]])
        };
        let place = after(&above, &own);
        for c in list(&n["children"]) { todo.push((c, place, deep + 1)) }
        let Some(mesh) = n["mesh"].as_u64() else { continue };
        for p in g["meshes"][mesh as usize]["primitives"].as_array().into_iter().flatten() {
            if p["mode"].as_u64().unwrap_or(4) != 4 { continue } // points and lines have no surface
            let part = &p["attributes"];
            let at = numbers(&part["POSITION"], 3)?;
            let normal = if part["NORMAL"].is_u64() { numbers(&part["NORMAL"], 3)? } else { vec![] };
            let uv = if part["TEXCOORD_0"].is_u64() { numbers(&part["TEXCOORD_0"], 2)? } else { vec![] };
            raw.mapped |= !uv.is_empty();
            let index: Vec<usize> = if p["indices"].is_u64() {
                let wide = g["accessors"][p["indices"].as_u64().unwrap() as usize]["componentType"].as_u64() == Some(5125);
                numbers(&p["indices"], 1)?.into_iter().map(|x| if wide { x.to_bits() as usize } else { x as usize }).collect()
            } else { (0..at.len() / 3).collect() };
            let mirror = flips(&place);
            for t in index.chunks_exact(3) {
                for i in if mirror { [t[0], t[2], t[1]] } else { [t[0], t[1], t[2]] } {
                    let v3 = |l: &[f32]| l.get(i * 3..i * 3 + 3).map(|x| [x[0], x[1], x[2]]);
                    let p = v3(&at).ok_or("a part of it is broken")?;
                    raw.corners.push(Corner { at: put(&place, p), normal: v3(&normal).map_or([0.0; 3], |n| turn(&place, n).map(|x| if mirror { -x } else { x })), uv: uv.get(i * 2..i * 2 + 2).map_or([0.0; 2], |x| [x[0], x[1]]) });
                }
                if raw.corners.len() > MOST * 3 + 3 { return Err(format!("it has more than {MOST} triangles, which is too much to show")) }
            }
        }
    }
    Ok(raw)
}

// ------------------------------------------------------------------- OBJ and STL

fn obj(text: &str) -> Res<Raw> {
    let (mut at, mut uvs, mut normals): (Vec<V3>, Vec<[f32; 2]>, Vec<V3>) = (vec![], vec![], vec![]);
    let mut raw = Raw::default();
    for (n, line) in text.lines().enumerate() {
        let mut words = line.split_whitespace();
        let what = words.next().unwrap_or_default();
        let mut number = || words.next().and_then(|w| w.parse::<f32>().ok()).unwrap_or(0.0);
        match what {
            "v" => at.push([number(), number(), number()]),
            "vt" => uvs.push([number(), 1.0 - number()]),
            "vn" => normals.push([number(), number(), number()]),
            "f" => {
                let face = line.split_whitespace().skip(1).map(|w| {
                    let mut parts = w.split('/').map(|x| x.parse::<i64>().ok());
                    // Counted from 1, or from the end if below 0.
                    let find = |k: Option<i64>, n: usize| k.map(|k| if k < 0 { n as i64 + k } else { k - 1 }).filter(|k| (0..n as i64).contains(k)).map(|k| k as usize);
                    let (a, b, c) = (find(parts.next().flatten(), at.len()), find(parts.next().flatten(), uvs.len()), find(parts.next().flatten(), normals.len()));
                    raw.mapped |= b.is_some();
                    Some(Corner { at: at[a?], uv: b.map_or([0.0; 2], |b| uvs[b]), normal: c.map_or([0.0; 3], |c| norm(normals[c])) })
                }).collect::<Option<Vec<_>>>().ok_or_else(|| format!("line {} is broken", n + 1))?;
                for k in 1..face.len().max(2) - 1 { raw.corners.extend([face[0], face[k], face[k + 1]]) }
                if raw.corners.len() > MOST * 3 + 3 { return Err(format!("it has more than {MOST} triangles, which is too much to show")) }
            }
            _ => {}
        }
    }
    Ok(raw)
}

fn stl(b: &[u8]) -> Res<Raw> {
    // Made for printing, where up is z.
    let up = |p: V3| [p[0], p[2], -p[1]];
    let corner = |p: V3| Corner { at: up(p), normal: [0.0; 3], uv: [0.0; 2] };
    let count = b.get(80..84).map_or(0, |x| u32::from_le_bytes(x.try_into().unwrap()) as usize);
    let mut raw = Raw::default();
    if b.len() >= 84 && b.len() == 84 + count * 50 {
        if count > MOST { return Err(format!("it has {count} triangles, and {MOST} are the most that can be shown")) }
        for t in b[84..].chunks_exact(50) { for k in 1..4 { raw.corners.push(corner(std::array::from_fn(|i| f32::from_le_bytes(t[k * 12 + i * 4..][..4].try_into().unwrap())))) } }
    } else {
        for line in String::from_utf8_lossy(b).lines() {
            let mut words = line.split_whitespace();
            if words.next() == Some("vertex") { let n: Vec<f32> = words.filter_map(|w| w.parse().ok()).collect(); if n.len() == 3 { raw.corners.push(corner([n[0], n[1], n[2]])) } }
        }
    }
    Ok(raw)
}

// ------------------------------------------------------------------------- FBX

enum Prop { Whole(i64), Real(f64), Text(String), Reals(Vec<f64>), Wholes(Vec<i64>), Other }
struct Node { name: String, props: Vec<Prop>, kids: Vec<Node> }

impl Node {
    fn kid(&self, name: &str) -> Option<&Node> { self.kids.iter().find(|k| k.name == name) }
    fn whole(&self, k: usize) -> Option<i64> { match self.props.get(k)? { Prop::Whole(x) => Some(*x), Prop::Real(x) => Some(*x as i64), _ => None } }
    fn real(&self, k: usize) -> Option<f64> { match self.props.get(k)? { Prop::Whole(x) => Some(*x as f64), Prop::Real(x) => Some(*x), _ => None } }
    fn text(&self, k: usize) -> &str { if let Some(Prop::Text(s)) = self.props.get(k) { s } else { "" } }
    fn reals(&self, name: &str) -> &[f64] { match self.kid(name).and_then(|k| k.props.first()) { Some(Prop::Reals(x)) => x, _ => &[] } }
    fn wholes(&self, name: &str) -> &[i64] { match self.kid(name).and_then(|k| k.props.first()) { Some(Prop::Wholes(x)) => x, _ => &[] } }
    /// Three numbers of `Properties70`.
    fn setting(&self, name: &str) -> Option<[f64; 3]> { let p = self.kid("Properties70")?.kids.iter().find(|p| p.text(0) == name)?; Some([p.real(4)?, p.real(5).unwrap_or(0.0), p.real(6).unwrap_or(0.0)]) }
}

struct Reader<'a> { b: &'a [u8], at: usize, wide: bool }

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Res<&'a [u8]> { let x = self.b.get(self.at..self.at.saturating_add(n)).ok_or("the file ends too early")?; self.at += n; Ok(x) }
    fn word(&mut self) -> Res<usize> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize) }
    fn long(&mut self) -> Res<usize> { if self.wide { Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()) as usize) } else { self.word() } }

    fn node(&mut self, deep: usize) -> Res<Option<Node>> {
        let (end, count, _) = (self.long()?, self.long()?, self.long()?);
        let n = self.take(1)?[0] as usize;
        let name = String::from_utf8_lossy(self.take(n)?).into_owned();
        if end == 0 { return Ok(None) }
        if end > self.b.len() || end < self.at || deep > 60 { return Err("the file is broken".into()) }
        let mut node = Node { name, props: vec![], kids: vec![] };
        for _ in 0..count {
            let kind = self.take(1)?[0];
            let p = match kind {
                b'Y' => Prop::Whole(i16::from_le_bytes(self.take(2)?.try_into().unwrap()) as i64),
                b'C' | b'B' => Prop::Whole(self.take(1)?[0] as i64),
                b'I' => Prop::Whole(i32::from_le_bytes(self.take(4)?.try_into().unwrap()) as i64),
                b'L' => Prop::Whole(i64::from_le_bytes(self.take(8)?.try_into().unwrap())),
                b'F' => Prop::Real(f32::from_le_bytes(self.take(4)?.try_into().unwrap()) as f64),
                b'D' => Prop::Real(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
                b'S' => { let n = self.word()?; Prop::Text(String::from_utf8_lossy(self.take(n)?).into_owned()) }
                b'R' => { let n = self.word()?; self.take(n)?; Prop::Other }
                b'f' | b'd' | b'i' | b'l' | b'b' | b'c' => {
                    let (n, packed, len) = (self.word()?, self.word()?, self.word()?);
                    let size = match kind { b'd' | b'l' => 8, b'f' | b'i' => 4, _ => 1 };
                    if n > 60_000_000 { return Err("the file is broken".into()) }
                    let data = self.take(if packed == 1 { len } else { n * size })?;
                    // Only what the shape needs is worth unpacking.
                    if !["Vertices", "PolygonVertexIndex", "Normals", "NormalsIndex", "UV", "UVIndex"].contains(&node.name.as_str()) { Prop::Other } else {
                        let data = if packed == 1 { let mut out = vec![]; flate2::read::ZlibDecoder::new(data).take((n * size) as u64).read_to_end(&mut out).map_err(|_| "the file is broken")?; out } else { data.to_vec() };
                        if data.len() != n * size { return Err("the file is broken".into()) }
                        match kind {
                            b'd' => Prop::Reals(data.chunks_exact(8).map(|x| f64::from_le_bytes(x.try_into().unwrap())).collect()),
                            b'f' => Prop::Reals(data.chunks_exact(4).map(|x| f32::from_le_bytes(x.try_into().unwrap()) as f64).collect()),
                            b'i' => Prop::Wholes(data.chunks_exact(4).map(|x| i32::from_le_bytes(x.try_into().unwrap()) as i64).collect()),
                            b'l' => Prop::Wholes(data.chunks_exact(8).map(|x| i64::from_le_bytes(x.try_into().unwrap())).collect()),
                            _ => Prop::Other,
                        }
                    }
                }
                _ => return Err("the file is broken".into()),
            };
            node.props.push(p);
        }
        while self.at < end { match self.node(deep + 1)? { Some(k) => node.kids.push(k), None => break } }
        self.at = end;
        Ok(Some(node))
    }
}

fn spin(d: [f64; 3]) -> Place {
    let [(sx, cx), (sy, cy), (sz, cz)] = d.map(|a| a.to_radians().sin_cos());
    [[cy * cz, sx * sy * cz - cx * sz, cx * sy * cz + sx * sz, 0.0], [cy * sz, sx * sy * sz + cx * cz, cx * sy * sz - sx * cz, 0.0], [-sy, sx * cy, cx * cy, 0.0]]
}
fn shift(d: [f64; 3]) -> Place { std::array::from_fn(|r| std::array::from_fn(|c| if c == 3 { d[r] } else { (r == c) as u8 as f64 })) }
fn grow(d: [f64; 3]) -> Place { std::array::from_fn(|r| std::array::from_fn(|c| if r == c { d[r] } else { 0.0 })) }

fn fbx(b: &[u8]) -> Res<Raw> {
    if !b.starts_with(b"Kaydara FBX Binary") {
        return Err(if String::from_utf8_lossy(&b[..b.len().min(400)]).contains("FBX") { "this is an FBX file written as text. Export it as a binary FBX, or as GLB" } else { "this is not an FBX file" }.into());
    }
    let version = b.get(23..27).map_or(0, |x| u32::from_le_bytes(x.try_into().unwrap()));
    let mut r = Reader { b, at: 27, wide: version >= 7500 };
    let mut top = vec![];
    while let Some(n) = r.node(0)? { let last = n.name == "Connections"; top.push(n); if last { break } }
    let find = |name: &str| top.iter().find(|n| n.name == name);
    let objects = find("Objects").ok_or("there is no surface in it")?;
    let models: HashMap<i64, &Node> = objects.kids.iter().filter(|n| n.name == "Model").filter_map(|n| Some((n.whole(0)?, n))).collect();
    let above: HashMap<i64, Vec<i64>> = find("Connections").into_iter().flat_map(|c| &c.kids).filter(|c| c.text(0) == "OO").filter_map(|c| Some((c.whole(1)?, c.whole(2)?))).fold(HashMap::new(), |mut m, (a, b)| { m.entry(a).or_insert_with(Vec::new).push(b); m });
    let own = |n: &Node| {
        let get = |name: &str, or: f64| n.setting(name).unwrap_or([or; 3]);
        let mut m = shift(get("Lcl Translation", 0.0));
        for x in [spin(get("PreRotation", 0.0)), spin(get("Lcl Rotation", 0.0)), grow(get("Lcl Scaling", 1.0))] { m = after(&m, &x) }
        m
    };
    // Some programs have z pointing up.
    let up = find("GlobalSettings").and_then(|g| g.setting("UpAxis")).map_or(1, |x| x[0] as i64);
    let base = if up == 2 { [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0]] } else { HERE };
    let mut raw = Raw::default();
    for g in objects.kids.iter().filter(|n| n.name == "Geometry" && n.text(2) == "Mesh") {
        let (at, poly) = (g.reals("Vertices"), g.wholes("PolygonVertexIndex"));
        let layer = |name: &str, value: &str, index: &str| -> Option<(String, Vec<f64>, Option<Vec<i64>>)> {
            let l = g.kid(name)?;
            let by = |n: &str| l.kid(n).map_or(String::new(), |k| k.text(0).to_string());
            Some((by("MappingInformationType"), l.reals(value).to_vec(), (by("ReferenceInformationType") != "Direct").then(|| l.wholes(index).to_vec())))
        };
        let (normals, uvs) = (layer("LayerElementNormal", "Normals", "NormalsIndex"), layer("LayerElementUV", "UV", "UVIndex"));
        raw.mapped |= uvs.as_ref().is_some_and(|u| !u.1.is_empty());
        let look = |l: &Option<(String, Vec<f64>, Option<Vec<i64>>)>, wide: usize, corner: usize, point: usize, face: usize| -> Option<Vec<f32>> {
            let (how, values, index) = l.as_ref()?;
            let k = match how.as_str() { "ByPolygonVertex" => corner, "ByVertice" | "ByVertex" => point, "ByPolygon" => face, "AllSame" => 0, _ => return None };
            let k = match index { Some(i) if !i.is_empty() => usize::try_from(*i.get(k)?).ok()?, _ => k };
            values.get(k * wide..k * wide + wide).map(|x| x.iter().map(|x| *x as f32).collect())
        };
        // One shape may stand in several places.
        let id = g.whole(0).unwrap_or(0);
        for user in above.get(&id).into_iter().flatten().filter(|m| models.contains_key(m)) {
            let node = models[user];
            let get = |name: &str, or: f64| node.setting(name).unwrap_or([or; 3]);
            let mut place = after(&after(&own(node), &shift(get("GeometricTranslation", 0.0))), &after(&spin(get("GeometricRotation", 0.0)), &grow(get("GeometricScaling", 1.0))));
            let (mut k, mut deep) = (*user, 0);
            while let Some(p) = above.get(&k).and_then(|l| l.iter().find(|p| models.contains_key(p))) { place = after(&own(models[p]), &place); k = *p; deep += 1; if deep > 200 { break } }
            place = after(&base, &place);
            let mirror = flips(&place);
            let (mut first, mut face) = (0, 0);
            for (e, x) in poly.iter().enumerate() {
                if *x >= 0 { continue }
                let corner = |c: usize| -> Res<Corner> {
                    let p = if poly[c] < 0 { !poly[c] } else { poly[c] } as usize;
                    let v = at.get(p * 3..p * 3 + 3).ok_or("the file is broken")?;
                    Ok(Corner {
                        at: put(&place, [v[0] as f32, v[1] as f32, v[2] as f32]),
                        normal: look(&normals, 3, c, p, face).map_or([0.0; 3], |n| turn(&place, [n[0], n[1], n[2]]).map(|x| if mirror { -x } else { x })),
                        uv: look(&uvs, 2, c, p, face).map_or([0.0; 2], |t| [t[0], 1.0 - t[1]]),
                    })
                };
                for k in first + 1..e { let t = [corner(first)?, corner(k)?, corner(k + 1)?]; raw.corners.extend(if mirror { [t[0], t[2], t[1]] } else { t }) }
                if raw.corners.len() > MOST * 3 + 3 { return Err(format!("it has more than {MOST} triangles, which is too much to show")) }
                (first, face) = (e + 1, face + 1);
            }
        }
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spread(m: &Model) -> (V3, V3) { m.corners.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(a, b), c| (std::array::from_fn(|k| a[k].min(c.at[k])), std::array::from_fn(|k| b[k].max(c.at[k])))) }

    #[test]
    fn an_obj_with_squares() {
        let text = "v 0 0 0\nv 2 0 0\nv 2 4 0\nv 0 4 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\nf -4 -3 -2\n";
        let m = finish(obj(text).unwrap()).unwrap();
        assert_eq!(m.corners.len(), 9);
        assert!(m.mapped && m.corners[0].uv == [0.0, 1.0] && m.corners[2].uv == [1.0, 0.0]);
        assert!((m.corners[0].normal[2] - 1.0).abs() < 1e-5);
        let (lo, hi) = spread(&m);
        assert!((hi[1] - 1.0).abs() < 1e-5 && (lo[1] + 1.0).abs() < 1e-5 && (m.ground + 1.0).abs() < 1e-5);
        assert!(obj("v 0 0 0\nf 1 2 3").is_err_and(|e| e.contains("line 2")));
        assert!(finish(obj("v 0 0 0").unwrap()).is_err_and(|e| e.contains("no surface")));
        assert!(finish(obj("v 1 1 1\nf 1 1 1").unwrap()).is_err_and(|e| e.contains("no size")));
    }

    #[test]
    fn our_own_models_come_back() {
        // What a texture is saved with is a model too.
        let r = crate::core::Recipe { material: crate::materials::find("moss").unwrap(), controls: crate::materials::find("moss").unwrap().resolve(&Default::default()).unwrap(), seed: 1, relief: 1.0, tiles: 1 };
        let dir = std::env::temp_dir().join(format!("texmaker-model-{}", std::process::id()));
        crate::core::export(&r, 256, "blender", Some("m"), &dir).unwrap();
        let file = std::fs::read_dir(dir.join("m")).unwrap().flatten().map(|f| f.path()).find(|p| p.extension().is_some_and(|e| e == "glb")).unwrap();
        let m = read(&file).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        // It is a flat sheet, one tile large.
        let (lo, hi) = spread(&m);
        assert!(m.mapped && (hi[0] - lo[0] - 2f32.sqrt()).abs() < 1e-4 && lo[1] == hi[1], "{lo:?} {hi:?}");
        assert!(m.corners.iter().all(|c| c.normal[1].abs() > 0.99 && (0.0..=1.0).contains(&c.uv[0])));
    }

    #[test]
    fn stl_both_ways() {
        let text = "solid x\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 0 3\nendloop\nendfacet\nendsolid";
        let a = finish(stl(text.as_bytes()).unwrap()).unwrap();
        let mut b = vec![0u8; 80];
        b.extend(1u32.to_le_bytes());
        for x in [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 3.0] { b.extend(x.to_le_bytes()) }
        b.extend([0, 0]);
        let b = finish(stl(&b).unwrap()).unwrap();
        assert!(!a.mapped && a.corners.iter().zip(&b.corners).all(|(a, b)| a.at == b.at));
        assert!((spread(&a).1[1] - 1.0).abs() < 1e-5); // z became up
        assert!(a.wrapped().iter().all(|c| (0.0..=1.0).contains(&c.uv[0]) && (0.0..=1.0).contains(&c.uv[1])));
    }

    #[test]
    fn broken_files_say_so() {
        for (kind, data) in [("glb", &b"glTF\x02\0\0\0\xff\xff\xff\xff\xff\xff\xff\xffJSON"[..]), ("fbx", b"Kaydara FBX Binary  \0\x1a\0\xe8\x1c\0\0\xff\xff\xff\x7f\0\0\0\0\0\0\0\0\0"), ("gltf", b"{}"), ("stl", b"nothing"), ("fbx", b"; FBX 7.4.0 project file"), ("obj", b"f 1 2 3")] {
            let p = std::env::temp_dir().join(format!("texmaker-bad-{}.{kind}", std::process::id()));
            std::fs::write(&p, data).unwrap();
            let e = read(&p).unwrap_err();
            std::fs::remove_file(&p).unwrap();
            assert!(e.ends_with('.') && !e.ends_with("..") && e.len() > 20, "{e}");
        }
        assert!(read(Path::new("x.blend")).unwrap_err().contains("glTF"));
    }

    #[test]
    fn matrices() {
        let m = after(&shift([1.0, 2.0, 3.0]), &after(&spin([0.0, 0.0, 90.0]), &grow([2.0, 1.0, 1.0])));
        let p = put(&m, [1.0, 0.0, 0.0]);
        assert!(p.iter().zip([1.0, 4.0, 3.0]).all(|(a, b)| (a - b).abs() < 1e-6), "{p:?}");
        assert!(!flips(&m) && flips(&grow([-1.0, 1.0, 1.0])));
        let n = turn(&grow([4.0, 1.0, 1.0]), norm([1.0, 1.0, 0.0]));
        assert!(n[1] > n[0] * 3.9);
    }
}
