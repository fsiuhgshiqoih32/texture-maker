//! The same two shapes, saved by a 3D program in every kind of file, must look the same here.

use std::path::Path;
use texmaker::model::{Model, read};

fn open(name: &str) -> Model { read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/models").join(name)).unwrap() }

/// Rounded and sorted, because every kind of file has another order.
fn places(m: &Model, normals: bool, uvs: bool) -> Vec<[i32; 8]> {
    let mut list: Vec<[i32; 8]> = m.corners.iter().map(|c| {
        let r = |x: f32, k: f32| (x * k + 0.35).floor() as i32;
        let (n, t) = (if normals { c.normal } else { [0.0; 3] }, if uvs { c.uv } else { [0.0; 2] });
        [r(c.at[0], 50.0), r(c.at[1], 50.0), r(c.at[2], 50.0), r(n[0], 10.0), r(n[1], 10.0), r(n[2], 10.0), r(t[0], 50.0), r(t[1], 50.0)]
    }).collect();
    list.sort();
    list.dedup();
    list
}

#[test]
fn every_kind_of_file_shows_the_same() {
    let glb = open("two.glb");
    assert!(glb.mapped && glb.corners.len() == (12 * 4 - 4 + 12) * 3, "{}", glb.corners.len());
    for (name, normals, uvs) in [("two.fbx", true, true), ("two_z_up.fbx", true, true), ("two.obj", true, true), ("two.stl", false, false)] {
        let m = open(name);
        assert_eq!(m.mapped, uvs, "{name}");
        assert_eq!(m.corners.len(), glb.corners.len(), "{name}");
        let (a, b) = (places(&glb, normals, uvs), places(&m, normals, uvs));
        let missing: Vec<_> = a.iter().filter(|x| !b.iter().any(|y| x.iter().zip(y).all(|(x, y)| (x - y).abs() <= 1))).collect();
        assert!(missing.is_empty(), "{name}: {} of {} are elsewhere, such as {:?}", missing.len(), a.len(), &missing[..missing.len().min(4)]);
        // The front side is the one that the normals point away from.
        for t in m.corners.chunks_exact(3) {
            let d = |k: usize| -> [f32; 3] { std::array::from_fn(|i| t[k].at[i] - t[0].at[i]) };
            let (p, q) = (d(1), d(2));
            let n = [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0]];
            assert!(n.iter().zip(t[0].normal).map(|(a, b)| a * b).sum::<f32>() > 0.0, "{name}");
        }
    }
}

/// Anything can be dropped on the window. A damaged file is read as far as it goes, or refused.
#[test]
fn damaged_files_do_no_harm() {
    let dir = std::env::temp_dir().join(format!("texmaker_test_{}_damaged", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = texmaker::rng::Rng::new(7, "damaged");
    let mut upto = |n: usize| (r.next() * n as f64) as usize;
    let mut refused = 0;
    for (k, name) in ["two.glb", "two.obj", "two.stl", "two.fbx", "two_z_up.fbx"].into_iter().enumerate() {
        let whole = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/models").join(name)).unwrap();
        let path = dir.join(format!("{k}_{name}"));
        for i in 0..80 {
            let mut b = whole.clone();
            match i % 4 {
                0 => b.truncate(upto(whole.len())),
                1 => { let a = upto(b.len()); let e = (a + upto(400)).min(b.len()); b.drain(a..e); }
                2 => for _ in 0..6 { let a = upto(b.len()); b[a] = upto(256) as u8 },
                _ => for _ in 0..3 { let a = upto(b.len() - 4); b[a..a + 4].copy_from_slice(&[u32::MAX, i32::MAX as u32, f32::NAN.to_bits(), f32::INFINITY.to_bits(), 0][upto(5)].to_le_bytes()) },
            }
            std::fs::write(&path, &b).unwrap();
            match read(&path) {
                Ok(m) => assert!(m.corners.iter().all(|c| c.at.iter().chain(&c.normal).chain(&c.uv).all(|x| x.is_finite())), "{name}, damaged file {i}"),
                Err(e) => { assert!(!e.is_empty()); refused += 1 }
            }
        }
    }
    assert!((50..400).contains(&refused), "{refused} refused");
    std::fs::remove_dir_all(dir).unwrap();
}
