//! The 3D view: a photo studio with one object in it.

use crate::shaders::*;
use eframe::glow::{self, HasContext, NativeBuffer, NativeProgram, NativeTexture, NativeUniformLocation, NativeVertexArray, PixelUnpackData};
use std::collections::HashMap;
use std::f32::consts::PI;
use texmaker::core::Surface;
use texmaker::graph::to_srgb;
use texmaker::model::Model;
use texmaker::preview::shrink;
use texmaker::whole::{normals, occlusion};
use rayon::prelude::*;

type V3 = [f32; 3];

pub struct Light { pub name: &'static str, sky: V3, floor: V3, up: V3, down: V3, key: V3, back: V3, boxes: [V3; 3], rise: f32, pub dark: bool }

pub const LIGHTS: [Light; 4] = [
    Light { name: "Studio", sky: [0.50, 0.53, 0.58], floor: [0.13, 0.12, 0.115], up: [0.45, 0.475, 0.51], down: [0.17, 0.165, 0.16], key: [2.7, 2.58, 2.4], back: [0.30, 0.30, 0.295], boxes: [[2.7, 2.6, 2.45], [1.7, 1.85, 2.1], [1.2, 1.2, 1.2]], rise: 0.57, dark: false },
    Light { name: "Sunset", sky: [0.42, 0.34, 0.40], floor: [0.12, 0.07, 0.05], up: [0.36, 0.33, 0.43], down: [0.16, 0.09, 0.06], key: [4.6, 2.5, 1.2], back: [0.27, 0.145, 0.10], boxes: [[4.2, 2.1, 0.9], [0.8, 0.6, 1.1], [0.7, 0.45, 0.5]], rise: 0.28, dark: false },
    Light { name: "Overcast", sky: [0.86, 0.90, 0.95], floor: [0.26, 0.26, 0.25], up: [0.80, 0.84, 0.88], down: [0.30, 0.30, 0.29], key: [0.55, 0.55, 0.55], back: [0.50, 0.52, 0.54], boxes: [[0.6, 0.6, 0.6], [0.3, 0.3, 0.3], [0.9, 0.9, 0.9]], rise: 0.9, dark: false },
    Light { name: "Night", sky: [0.035, 0.05, 0.10], floor: [0.012, 0.012, 0.02], up: [0.045, 0.06, 0.11], down: [0.02, 0.018, 0.03], key: [0.80, 1.05, 1.7], back: [0.022, 0.028, 0.048], boxes: [[0.9, 1.2, 2.0], [2.3, 0.85, 0.45], [0.15, 0.2, 0.4]], rise: 0.7, dark: true },
];
/// The last one is a model that somebody opened.
pub const FLOOR: usize = 3;
pub const SHAPES: [&str; 5] = ["Ball", "Cube", "Pillar", "Floor", "Yours"];
pub const YOURS: usize = 4;
pub const SHOW: [&str; 7] = ["Lit", "Color", "Normal", "Rough", "Metal", "Height", "Shade"];

/// Where the camera is, and what it looks at.
#[derive(Clone, Copy, PartialEq)]
pub struct Shot { pub yaw: f32, pub pitch: f32, pub dist: f32, pub sun: f32, pub light: usize, pub shape: usize, pub show: usize, pub tiles: f32,
    /// Lying flat instead: the middle of the tile and half its size, where the view goes from -1 to 1.
    pub sheet: Option<[f32; 4]> }

/// A drawn texture, packed for the graphics card. Made away from the window's own thread.
pub struct Pack { pub n: usize, color: Vec<u8>, normal: Vec<u8>, metal: Vec<u8>, glow: Option<Vec<u8>>, height: Vec<f32>, coarse: Vec<f32>, low: f32, high: f32, pub average: [u8; 3],
    /// So many tiles lie side by side in this picture.
    pub across: usize,
    /// A sticker on its ground: it belongs into the middle of what is shown.
    pub sticker: bool,
    /// All tiles came out the same.
    pub same: bool }

const COARSE: usize = 128;

fn byte(x: f32) -> u8 { (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8 }

impl Pack {
    pub fn new(s: &Surface) -> Pack { Pack::laid(s, 1) }

    /// A picture that has `across` tiles beside each other.
    pub fn laid(s: &Surface, across: usize) -> Pack {
        let n = s.n;
        let own;
        let nor = match &s.normal { Some(n) => n, None => { own = normals(&s.height, n); &own } };
        let open = occlusion(&s.height, n);
        let four = |f: &(dyn Fn(usize) -> [u8; 4] + Sync)| -> Vec<u8> { (0..n * n).into_par_iter().flat_map_iter(f).collect() };
        let color = four(&|i| [byte(to_srgb(s.color[0][i])), byte(to_srgb(s.color[1][i])), byte(to_srgb(s.color[2][i])), byte(s.rough[i])]);
        let normal = four(&|i| [byte(nor[0][i] * 0.5 + 0.5), byte(nor[1][i] * 0.5 + 0.5), byte(nor[2][i] * 0.5 + 0.5), byte(open[i])]);
        let glow = (s.glow.is_some() || s.alpha.is_some()).then(|| four(&|i| {
            let g = s.glow.as_ref().map_or([0; 3], |g| [0, 1, 2].map(|k| byte(to_srgb(g[k][i]))));
            [g[0], g[1], g[2], s.alpha.as_ref().map_or(255, |a| byte(a[i]))]
        }));
        let (low, high) = s.height.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
        let average = [0, 1, 2].map(|k| byte(to_srgb((s.color[k].iter().map(|x| *x as f64).sum::<f64>() / (n * n) as f64) as f32)));
        Pack { n, color, normal, metal: s.metal.iter().map(|x| byte(*x)).collect(), glow, coarse: shrink(&s.height, n, (COARSE * across).min(n)), height: s.height.clone(), low, high, average, across, sticker: false, same: false }
    }
}

struct Program { p: NativeProgram, at: HashMap<String, NativeUniformLocation> }
struct Mesh { vao: NativeVertexArray, buffers: [NativeBuffer; 2], count: i32, unit: f32, ground: f32 }

pub struct View { lit: Program, back: Program, flat: Program, tex: [(&'static str, NativeTexture); 6], shapes: Vec<Mesh>, low: f32, high: f32, ready: bool, across: f32, sticker: bool, pub same: bool }

fn norm(a: V3) -> V3 { let l = dot(a, a).sqrt(); a.map(|x| x / l) }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
/// Only bulge away from the edges, so that they stay closed.
fn rim(d: &[f32]) -> f32 { (d.iter().copied().fold(1.0, f32::min) / 0.05).min(1.0) }

/// Position, normal, tangent, and u, v with how much the surface may bulge there.
type Corner = [f32; 12];
struct Patch<'a> { nu: usize, nv: usize, f: Box<dyn Fn(f32, f32) -> Corner + 'a> }

fn corner(p: V3, n: V3, t: V3, uv: V3) -> Corner {
    let mut c = [0.0; 12];
    for (i, x) in p.iter().chain(&n).chain(&t).chain(&uv).enumerate() { c[i] = *x }
    c
}

fn patches(shape: usize) -> (Vec<Patch<'static>>, f32, f32) {
    match shape {
        0 => (vec![Patch { nu: 384, nv: 192, f: Box::new(|s, t| {
            let (o, a) = ((s * 2.0 - 1.0) * PI, (0.5 - t) * PI);
            let n = [o.sin() * a.cos(), a.sin(), o.cos() * a.cos()];
            corner(n, n, [o.cos(), 0.0, -o.sin()], [s * 2.0, t, 1.0])
        }) }], PI, -1.03),
        1 => {
            let h = 0.72;
            let side = move |n: V3, r: V3| Patch { nu: 128, nv: 128, f: Box::new(move |s, t| {
                let (u, x, y) = (cross(n, r), s * 2.0 - 1.0, 1.0 - t * 2.0);
                corner(std::array::from_fn(|i| h * (n[i] + r[i] * x + u[i] * y)), n, r, [s, t, rim(&[s, 1.0 - s, t, 1.0 - t])])
            }) };
            (vec![
                side([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), side([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0]), side([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
                side([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), side([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]), side([0.0, -1.0, 0.0], [1.0, 0.0, 0.0]),
            ], 1.44, -0.75)
        }
        2 => {
            let (r, h) = (0.68f32, 0.88f32);
            let c = PI * r;
            let cap = move |y: f32| Patch { nu: 96, nv: 24, f: Box::new(move |s, t| {
                let o = s * 2.0 * PI;
                let (x, z) = (o.sin() * t * r, o.cos() * t * r);
                corner([x, y * h, z], [0.0, y, 0.0], [1.0, 0.0, 0.0], [x / c, z * y / c, rim(&[1.0 - t])])
            }) };
            (vec![Patch { nu: 384, nv: 160, f: Box::new(move |s, t| {
                let o = (s * 2.0 - 1.0) * PI;
                corner([o.sin() * r, h - t * 2.0 * h, o.cos() * r], [o.sin(), 0.0, o.cos()], [o.cos(), 0.0, -o.sin()], [s * 2.0, t * 2.0 * h / c, rim(&[t, 1.0 - t])])
            }) }, cap(1.0), cap(-1.0)], c, -0.91)
        }
        _ => (vec![Patch { nu: 320, nv: 320, f: Box::new(|s, t| corner([(s - 0.5) * 3.6, -0.35, (t - 0.5) * 3.6], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [s * 2.0, t * 2.0, 1.0])) }], 1.8, -0.5),
    }
}

/// A model, ready for the graphics card.
pub struct Body { corners: Vec<Corner>, index: Vec<u32>, ground: f32 }

impl Body {
    pub fn new(m: &Model, wrap: bool) -> Body {
        let wrapped;
        let list = if wrap || !m.mapped { wrapped = m.wrapped(); &wrapped } else { &m.corners };
        let mut b = Body { corners: vec![], index: Vec::with_capacity(list.len()), ground: m.ground - 0.02 };
        let mut known: std::collections::HashMap<[u32; 9], u32> = std::collections::HashMap::new();
        for t in list.chunks_exact(3) {
            // Which way the texture runs across this triangle.
            let d = |k: usize| -> (V3, [f32; 2]) { (std::array::from_fn(|i| t[k].at[i] - t[0].at[i]), std::array::from_fn(|i| t[k].uv[i] - t[0].uv[i])) };
            let ((p, a), (q, c)) = (d(1), d(2));
            let area = a[0] * c[1] - a[1] * c[0];
            let along: V3 = std::array::from_fn(|i| (p[i] * c[1] - q[i] * a[1]) * area.signum());
            let up: V3 = std::array::from_fn(|i| (p[i] * c[0] - q[i] * a[0]) * area.signum()); // v counts downward
            for v in t {
                // Mirrored places have their own corners, or the light would turn over between them.
                let hand = if dot(cross(v.normal, along), up) < 0.0 { -1.0f32 } else { 0.0 };
                let bits = [v.at[0], v.at[1], v.at[2], v.normal[0], v.normal[1], v.normal[2], v.uv[0], v.uv[1], hand].map(f32::to_bits);
                let at = *known.entry(bits).or_insert_with(|| { b.corners.push(corner(v.at, v.normal, [0.0; 3], [v.uv[0], v.uv[1], hand])); b.corners.len() as u32 - 1 });
                for i in 0..3 { b.corners[at as usize][6 + i] += along[i] }
                b.index.push(at);
            }
        }
        for c in &mut b.corners {
            let (n, t) = ([c[3], c[4], c[5]], [c[6], c[7], c[8]]);
            let t: V3 = std::array::from_fn(|i| t[i] - n[i] * dot(t, n));
            // Without any texture coordinates here, any way across will do.
            let t = if dot(t, t) > 1e-16 { norm(t) } else { norm(cross(if n[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] }, n)) };
            c[6..9].copy_from_slice(&t);
        }
        b
    }
}

unsafe fn mesh(gl: &glow::Context, v: &[Corner], idx: &[u32], unit: f32, ground: f32) -> Result<Mesh, String> {
    unsafe {
        let vao = gl.create_vertex_array()?;
        gl.bind_vertex_array(Some(vao));
        let buffers = [gl.create_buffer()?, gl.create_buffer()?];
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffers[0]));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, raw(v), glow::STATIC_DRAW);
        for k in 0..4 {
            gl.enable_vertex_attrib_array(k);
            gl.vertex_attrib_pointer_f32(k, 3, glow::FLOAT, false, 48, k as i32 * 12);
        }
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(buffers[1]));
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, raw(idx), glow::STATIC_DRAW);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
        Ok(Mesh { vao, buffers, count: idx.len() as i32, unit, ground })
    }
}

fn raw<T: Copy>(x: &[T]) -> &[u8] {
    // Plain numbers may always be looked at as bytes.
    unsafe { std::slice::from_raw_parts(x.as_ptr().cast(), std::mem::size_of_val(x)) }
}

unsafe fn program(gl: &glow::Context, vs: &str, fs: &str) -> Result<Program, String> {
    let head = if gl.version().is_embedded { "#version 300 es\nprecision highp float; precision highp sampler2D;\n" } else { "#version 330 core\n" };
    unsafe {
        let p = gl.create_program()?;
        for (kind, text) in [(glow::VERTEX_SHADER, vs.to_string()), (glow::FRAGMENT_SHADER, format!("{COMMON}{fs}"))] {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, &format!("{head}{text}"));
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) { return Err(gl.get_shader_info_log(s)) }
            gl.attach_shader(p, s);
            gl.delete_shader(s); // goes away together with the program
        }
        gl.link_program(p);
        if !gl.get_program_link_status(p) { return Err(gl.get_program_info_log(p)) }
        let at = (0..gl.get_program_parameter_i32(p, glow::ACTIVE_UNIFORMS) as u32).filter_map(|i| {
            let u = gl.get_active_uniform(p, i)?;
            Some((u.name.trim_end_matches("[0]").to_string(), gl.get_uniform_location(p, &u.name)?))
        }).collect();
        Ok(Program { p, at })
    }
}

impl View {
    pub fn new(gl: &glow::Context) -> Result<View, String> {
        unsafe {
            let (lit, back, flat) = (program(gl, SHAPE_VS, SHAPE_FS)?, program(gl, QUAD_VS, BACK_FS)?, program(gl, QUAD_VS, FLAT_FS)?);
            let sharp = gl.supported_extensions().contains("GL_EXT_texture_filter_anisotropic") || gl.supported_extensions().contains("GL_ARB_texture_filter_anisotropic");
            let mut tex = vec![];
            for name in ["uColor", "uNormal", "uMetal", "uGlow", "uHeight", "uCoarse"] {
                let t = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                let mips = tex.len() < 4;
                for (what, how) in [(glow::TEXTURE_MIN_FILTER, if mips { glow::LINEAR_MIPMAP_LINEAR } else { glow::LINEAR }), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::REPEAT), (glow::TEXTURE_WRAP_T, glow::REPEAT)] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, what, how as i32);
                }
                if mips && sharp { gl.tex_parameter_f32(glow::TEXTURE_2D, glow::TEXTURE_MAX_ANISOTROPY_EXT, 8.0) }
                tex.push((name, t));
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            let shapes = (0..YOURS).map(|k| {
                let (list, unit, ground) = patches(k);
                let (mut v, mut idx): (Vec<Corner>, Vec<u32>) = (vec![], vec![]);
                for Patch { nu, nv, f } in list {
                    let base = v.len();
                    for j in 0..=nv { for i in 0..=nu { v.push(f(i as f32 / nu as f32, j as f32 / nv as f32)) } }
                    for j in 0..nv { for i in 0..nu {
                        let a = (base + j * (nu + 1) + i) as u32;
                        let b = a + nu as u32 + 1;
                        idx.extend([a, b, a + 1, a + 1, b, b + 1]);
                    } }
                }
                mesh(gl, &v, &idx, unit, ground)
            }).collect::<Result<Vec<_>, String>>()?;
            Ok(View { lit, back, flat, tex: tex.try_into().unwrap(), shapes, low: 0.0, high: 1.0, ready: false, across: 1.0, sticker: false, same: false })
        }
    }

    /// Show another model of somebody's own.
    pub fn put(&mut self, gl: &glow::Context, b: &Body) -> Result<(), String> {
        unsafe {
            let new = mesh(gl, &b.corners, &b.index, 0.0, b.ground)?;
            if self.shapes.len() > YOURS { let old = self.shapes.remove(YOURS); gl.delete_vertex_array(old.vao); for x in old.buffers { gl.delete_buffer(x) } }
            self.shapes.push(new);
        }
        Ok(())
    }

    pub fn load(&mut self, gl: &glow::Context, p: &Pack) {
        let put = |k: usize, inner: u32, format: u32, kind: u32, n: usize, data: &[u8]| unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex[k].1));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, inner as i32, n as i32, n as i32, 0, format, kind, PixelUnpackData::Slice(Some(data)));
            if k < 4 { gl.generate_mipmap(glow::TEXTURE_2D) }
        };
        unsafe { gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1) };
        put(0, glow::SRGB8_ALPHA8, glow::RGBA, glow::UNSIGNED_BYTE, p.n, &p.color);
        put(1, glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE, p.n, &p.normal);
        put(2, glow::R8, glow::RED, glow::UNSIGNED_BYTE, p.n, &p.metal);
        match &p.glow { Some(g) => put(3, glow::SRGB8_ALPHA8, glow::RGBA, glow::UNSIGNED_BYTE, p.n, g), None => put(3, glow::SRGB8_ALPHA8, glow::RGBA, glow::UNSIGNED_BYTE, 1, &[0, 0, 0, 255]) }
        put(4, glow::R16F, glow::RED, glow::FLOAT, p.n, raw(&p.height));
        put(5, glow::R16F, glow::RED, glow::FLOAT, p.coarse.len().isqrt(), raw(&p.coarse));
        unsafe { gl.bind_texture(glow::TEXTURE_2D, None) };
        (self.low, self.high, self.ready) = (p.low, p.high, true);
        (self.across, self.sticker, self.same) = (p.across as f32, p.sticker, p.same);
    }

    /// Draw into the part of the window that is set as the viewport, `w` by `h` pixels.
    pub fn draw(&self, gl: &glow::Context, shot: &Shot, w: f32, h: f32) {
        let l = &LIGHTS[shot.light];
        let (s, c) = shot.sun.sin_cos();
        let spin = |[x, y, z]: V3| [x * c + z * s, y, z * c - x * s];
        let key = spin(norm([-0.62, l.rise.tan() * 0.95, 0.72]));
        let eye = [shot.dist * shot.pitch.cos() * shot.yaw.sin(), shot.dist * shot.pitch.sin(), shot.dist * shot.pitch.cos() * shot.yaw.cos()];
        let back = norm(eye);
        let right = norm(cross([0.0, 1.0, 0.0], back));
        let top = cross(back, right);
        let (f, wide, lift, near, far) = (1.0 / 0.29f32.tan() * (w / h * 1.05).min(1.0), w / h, 0.03, 0.1, 60.0);
        let look = [right[0], top[0], back[0], 0.0, right[1], top[1], back[1], 0.0, right[2], top[2], back[2], 0.0, -dot(right, eye), -dot(top, eye), -dot(back, eye), 1.0];
        let lens = [f / wide, 0.0, 0.0, 0.0, 0.0, f, 0.0, 0.0, 0.0, -lift, (far + near) / (near - far), -1.0, 0.0, 0.0, 2.0 * far * near / (near - far), 0.0];
        let both: [f32; 16] = std::array::from_fn(|i| (0..4).map(|k| lens[k * 4 + i % 4] * look[i / 4 * 4 + k]).sum());
        let zs = [norm([-0.75, 0.75, 0.75]), norm([1.0, 0.15, 0.1]), norm([0.25, 1.0, 0.05])];
        let xs = [norm(cross([0.0, 1.0, 0.0], zs[0])), norm(cross([0.0, 1.0, 0.0], zs[1])), norm(cross([0.0, 0.0, 1.0], zs[2]))];
        let shape = self.shapes.get(shot.shape).unwrap_or(&self.shapes[0]); // until the model is here
        let start = |p: &Program| unsafe {
            gl.use_program(Some(p.p));
            let v3 = |n: &str, x: &[f32]| if let Some(at) = p.at.get(n) { gl.uniform_3_f32_slice(Some(at), x) };
            let f1 = |n: &str, x: f32| if let Some(at) = p.at.get(n) { gl.uniform_1_f32(Some(at), x) };
            let v2 = |n: &str, x: &[f32]| if let Some(at) = p.at.get(n) { gl.uniform_2_f32_slice(Some(at), x) };
            for (n, x) in [("uSky", l.sky), ("uFloor", l.floor), ("uUp", l.up), ("uDown", l.down), ("uKey", l.key), ("uKeyDir", key), ("uBack", l.back), ("uEye", eye), ("uRight", right), ("uTop", top), ("uAhead", back.map(|x| -x))] { v3(n, &x) }
            v3("uBoxZ", zs.map(spin).as_flattened());
            v3("uBoxX", xs.map(spin).as_flattened());
            v3("uBoxC", l.boxes.as_flattened());
            v2("uBoxS", &[0.42, 0.42, 0.16, 0.95, 0.9, 0.12]);
            v2("uLens", &[wide / f, 1.0 / f]);
            let flat = shot.sheet.unwrap_or([0.0, 0.0, 0.80 * (h / w).min(1.0), 0.80 * (w / h).min(1.0)]);
            v2("uMove", &flat[..2]);
            v2("uFit", &flat[2..]);
            let middle = [[1.0, 0.5], [0.5, 0.5], [1.0, 0.412], [1.0, 1.0]].get(shot.shape).filter(|_| self.sticker);
            v2("uShift", &middle.map_or([0.0; 2], |m| m.map(|m: f32| (0.5 - m * shot.tiles) / self.across)));
            for (n, x) in [("uLow", self.low), ("uHigh", self.high), ("uMid", (self.low + self.high) / 2.0), ("uTiles", if shot.sheet.is_some() { 1.0 } else { shot.tiles / self.across }), ("uUnit", shape.unit), ("uGround", shape.ground), ("uLift", lift),
                ("uShade", if shot.show > 0 { 0.0 } else if shot.shape == 3 { 0.5 } else { 1.0 })] { f1(n, x) }
            if let Some(at) = p.at.get("uVP") { gl.uniform_matrix_4_f32_slice(Some(at), false, &both) }
            if let Some(at) = p.at.get("uMode") { gl.uniform_1_i32(Some(at), if shot.sheet.is_some() { 8 } else { shot.show as i32 }) }
            for (i, (n, t)) in self.tex.iter().enumerate() {
                if let Some(at) = p.at.get(*n) {
                    gl.active_texture(glow::TEXTURE0 + i as u32);
                    gl.bind_texture(glow::TEXTURE_2D, Some(*t));
                    gl.uniform_1_i32(Some(at), i as i32);
                }
            }
        };
        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.depth_mask(true);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.bind_vertex_array(Some(shape.vao));
            gl.depth_mask(false);
            start(&self.back);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.depth_mask(true);
            if self.ready && (shot.show > 0 || shot.sheet.is_some()) {
                start(&self.flat);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            } else if self.ready {
                start(&self.lit);
                gl.draw_elements(glow::TRIANGLES, shape.count, glow::UNSIGNED_INT, 0);
            }
            gl.bind_vertex_array(None);
            gl.use_program(None);
            gl.disable(glow::DEPTH_TEST);
            gl.active_texture(glow::TEXTURE0);
        }
    }
}
