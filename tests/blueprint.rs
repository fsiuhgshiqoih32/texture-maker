//! Boxes and wires: every kind of box works, boards survive saving, and wrong wires are refused.

use serde_json::{Map, json};
use std::collections::HashSet;
use std::sync::Arc;
use texmaker::blueprint::{Board, Edit, KINDS, Type, has_board, pictures, starters, text_of};
use texmaker::core::Recipe;
use texmaker::graph::Live;
use texmaker::materials::Material;

fn made(b: &Board) -> Recipe {
    let w = b.write(None);
    let m = Material::new("board", &w.source).unwrap_or_else(|e| panic!("{e}\n{}", w.source));
    Recipe { controls: m.resolve(&w.controls).unwrap(), material: Arc::new(m), seed: 1, relief: 1.0, tiles: 1 }
}

fn draws(b: &Board, n: usize) -> texmaker::core::Surface {
    let r = made(b);
    r.make(n).unwrap_or_else(|e| panic!("{e}\n{}", text_of(&r.material.source)))
}

/// Connect the first output that fits the finished texture, directly or as its height.
fn show(b: &mut Board, id: u32) {
    for o in &b.block(id).unwrap().kind().outs {
        for to in ["surface", "color"] { if b.connect((id, o.name), (1, to)).is_ok() { return } }
    }
}

#[test]
fn every_box_works_alone_and_with_everything_connected() {
    for k in KINDS.iter().filter(|k| k.name != "result") {
        let mut b = Board::empty();
        let id = if k.name == "library" { b.add_texture("cobblestone", &Map::new(), [0.0, 0.0]) } else { b.add(k.name, [0.0, 0.0]) };
        show(&mut b, id);
        draws(&b, 64);
        // Now something in every socket.
        let ins = b.block(id).unwrap().ins().into_owned();
        for i in ins.iter().filter(|i| i.kind.is_some()) {
            let from = match i.kind.unwrap() {
                Type::Number => if matches!(i.edit, Edit::Bar { step: 1.0, .. }) { let w = b.add("whole", [0.0, 0.0]); (w, "value") } else { (b.add("slider", [0.0, 0.0]), "value") },
                Type::Grey if k.name == "library" => (b.add("slider", [0.0, 0.0]), "value"), // some need one number: see the window
                Type::Grey | Type::Any => (b.add("noise", [0.0, 0.0]), "value"),
                Type::Color => (b.add("tint", [0.0, 0.0]), "color"),
                Type::Surface | Type::All => (b.add("surface", [0.0, 0.0]), "surface"),
                Type::Place => (b.add("bend", [0.0, 0.0]), "place"),
                Type::Pieces => (b.add("cells", [0.0, 0.0]), "pieces"),
            };
            b.connect(from, (id, &i.name)).unwrap_or_else(|e| panic!("{} {}: {e}", k.name, i.name));
        }
        if b.wires.iter().all(|w| w.to.0 != 1) { show(&mut b, id) }
        draws(&b, 64);
    }
}

#[test]
fn choices_all_work() {
    for k in KINDS.iter() {
        for i in &k.ins {
            let Edit::Choice { options } = &i.edit else { continue };
            for o in options {
                let mut b = Board::empty();
                let id = b.add(k.name, [0.0, 0.0]);
                b.block_mut(id).unwrap().set(&i.name, json!(o));
                show(&mut b, id);
                let s = draws(&b, 64);
                if k.name != "math" && k.name != "move" { assert!(s.color[0].iter().any(|x| (x - s.color[0][0]).abs() > 0.02), "{} {o} is one flat colour", k.name) }
            }
        }
    }
}

#[test]
fn boards_survive_saving_and_notice_changes_by_hand() {
    for (name, _, b) in starters() {
        let w = b.write(None);
        assert!(has_board(&w.source), "{name}");
        let (again, by_hand) = Board::read(&w.source).unwrap();
        assert_eq!(b, again, "{name}");
        assert!(!by_hand, "{name}");
        assert_eq!(again.write(None).source, w.source, "{name}");
        assert!(!Board::read(&w.source.replace('\n', "\r\n")).unwrap().1, "{name}: other line ends are no change");
        assert!(Board::read(&w.source.replacen("follow = 0.8", "follow = 0.1", 1).replacen("Made", "Built", 1)).unwrap().1, "{name}: a change by hand");
    }
    assert!(Board::read("out color = #808080").is_none());
    assert!(Board::read("out color = #808080\n// blueprint: {\"boxes\":[]}\n").is_none());
}

#[test]
fn starters_draw_and_tile() {
    for (name, _, b) in starters() {
        let s = draws(&b, 256);
        for (what, x) in texmaker::core::seam(&s) { assert!(x < 2.5, "{name}: seam in {what} {x}") }
        let r = made(&b);
        let w = b.write(None);
        let list = pictures(&r.material, &r.controls, 1, &w.shows, 64, Live::default()).map_err(|_| name).unwrap();
        assert_eq!(list.len(), w.shows.len());
        assert!(list.iter().all(|p| p.pixels.len() == 64 * 64));
        // Boxes that the texture uses do not lie on top of each other.
        for a in &b.blocks { for c in &b.blocks { if a.id < c.id {
            let (p, q) = (b.size(a.id), b.size(c.id));
            assert!(a.at[0] + p[0] <= c.at[0] || c.at[0] + q[0] <= a.at[0] || a.at[1] + p[1] <= c.at[1] || c.at[1] + q[1] <= a.at[1], "{name}: {} lies on {}", a.kind, c.kind);
        } } }
    }
}

#[test]
fn a_texture_as_a_box_looks_like_the_texture() {
    for name in ["cobblestone", "grass", "wood_planks", "lava"] {
        let m = texmaker::materials::find(name).unwrap();
        let r = Recipe { controls: m.resolve(&Map::new()).unwrap(), material: m, seed: 1, relief: 1.0, tiles: 1 };
        let (a, b) = (r.make(128).unwrap(), draws(&Board::around(name, &r.controls), 128));
        let far = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        for k in 0..3 { assert!(far(&a.color[k], &b.color[k]) < 1e-3, "{name} colour") }
        assert!(far(&a.height, &b.height) < 1e-4 && far(&a.rough, &b.rough) < 1e-3, "{name}");
        assert_eq!((a.normal.is_some(), a.glow.is_some(), a.alpha.is_some()), (b.normal.is_some(), b.glow.is_some(), b.alpha.is_some()), "{name}");
    }
}

#[test]
fn wrong_wires_are_refused_with_a_reason() {
    let mut b = Board::empty();
    let (n, m, t, r) = (b.add("noise", [0.0, 0.0]), b.add("math", [0.0, 0.0]), b.add("tiles", [0.0, 0.0]), b.add("random", [0.0, 0.0]));
    assert!(b.connect((n, "value"), (n, "across")).is_err());
    assert!(b.connect((n, "value"), (t, "across")).unwrap_err().contains("one number"));
    assert!(b.connect((n, "value"), (r, "pieces")).unwrap_err().contains("Pieces"));
    b.connect((t, "pieces"), (r, "pieces")).unwrap();
    b.connect((r, "value"), (m, "a")).unwrap();
    let i = b.add("invert", [0.0, 0.0]);
    b.connect((m, "value"), (i, "x")).unwrap();
    assert!(b.connect((i, "value"), (m, "b")).unwrap_err().contains("circle"));
    // A colour runs through boxes that take both, and then no longer fits where one number is needed.
    let c = b.add("color", [0.0, 0.0]);
    assert_eq!(b.gives(i, "value"), Some(Type::Grey));
    b.connect((c, "color"), (m, "a")).unwrap();
    assert_eq!(b.gives(i, "value"), Some(Type::Color));
    b.remove(&HashSet::from([m]));
    assert!(b.wires.iter().all(|w| w.from.0 != m && w.to.0 != m));
    b.remove(&HashSet::from([1]));
    assert!(b.block(1).is_some(), "the finished texture stays");
}

#[test]
fn sliders_become_settings() {
    let mut b = Board::empty();
    let (s, s2, w, c, n, f) = (b.add("slider", [0.0; 2]), b.add("slider", [0.0; 2]), b.add("whole", [0.0; 2]), b.add("tint", [0.0; 2]), b.add("noise", [0.0; 2]), b.add("surface", [0.0; 2]));
    for (id, name) in [(s, "How \"shiny\" is it?"), (s2, "how shiny is it"), (w, "u"), (c, "Größe")] { b.block_mut(id).unwrap().set("name", json!(name)) }
    b.block_mut(s2).unwrap().set("lo", json!(0.2)); b.block_mut(s2).unwrap().set("hi", json!(0.9));
    b.connect((s, "value"), (f, "metal")).unwrap(); b.connect((s2, "value"), (f, "rough")).unwrap(); b.connect((w, "value"), (n, "across")).unwrap();
    b.connect((c, "color"), (f, "color")).unwrap(); b.connect((n, "value"), (f, "height")).unwrap(); b.connect((f, "surface"), (1, "surface")).unwrap();
    let r = made(&b);
    let names: Vec<&str> = r.material.program.controls.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(names, ["how_shiny_is_it", "how_shiny_is_it_2", "n_u", "größe"]);
    assert!(r.material.program.idle.is_empty(), "{:?}", r.material.program.idle);
    let s = r.make(64).unwrap();
    assert!((s.metal[0] - 0.5).abs() < 1e-3 && (s.rough[0] - 0.55).abs() < 1e-3);
}

#[test]
fn copies_keep_their_wires() {
    let (_, _, mut b) = starters().remove(0);
    let n = b.blocks.len();
    let all: HashSet<u32> = b.blocks.iter().map(|b| b.id).collect();
    let text = b.copy(&all);
    let part = Board::from_copy(&text).unwrap();
    let mut other = Board::empty();
    let new = other.paste(&part, [0.0, 0.0]);
    assert_eq!(new.len(), n - 1);
    assert_eq!(other.wires.len(), b.wires.len() - 1, "all but the one into the finished texture");
    let one: HashSet<u32> = b.blocks.iter().filter(|b| b.kind == "layer").map(|b| b.id).collect();
    let before = b.wires.len();
    b.double(&one);
    assert_eq!(b.wires.len(), before + 3, "a copy listens to the same boxes");
}

#[test]
fn a_mistake_leads_to_its_box() {
    let mut b = Board::empty();
    let id = b.add_texture("no_such_texture", &Map::new(), [0.0, 0.0]);
    b.connect((id, "surface"), (1, "surface")).unwrap();
    let w = b.write(None);
    assert_eq!(w.wrong[0].0, id);
    draws(&b, 64); // and still draws
    let (again, _) = Board::read(&w.source).unwrap();
    assert_eq!(again.wires.len(), 1, "its wires stay until it is back");

    // A picture where a texture needs one number.
    let mut b = Board::around("cobblestone", &Map::new());
    let (n, stone) = (b.add("noise", [0.0, 0.0]), b.blocks[1].id);
    let dial = b.block(stone).unwrap().ins().iter().find(|i| i.kind == Some(Type::Grey)).unwrap().name.to_string();
    b.connect((n, "value"), (stone, &dial)).unwrap();
    let r = made(&b);
    if let Err(f) = r.material.check(&r.controls) {
        let (id, text) = b.explain(&b.write(None), &f).unwrap();
        assert!(id == stone && text.contains("single number"), "{text}");
    }
}

#[test]
fn stickers_are_stuck_where_somebody_clicked() {
    let mut b = Board::around("brick", &Map::new());
    let end = b.blocks.iter().find(|b| b.kind == "result").unwrap().id;
    let wall = b.wire_to(end, "surface").unwrap().from.0;
    let grate = b.add_texture("metal_grate", &Map::new(), [0.0, 400.0]);
    let stick = b.add("stick", [300.0, 0.0]);
    b.connect((wall, "surface"), (stick, "under")).unwrap();
    // One in the middle as long as nobody clicked.
    b.connect((grate, "surface"), (stick, "sticker")).unwrap();
    b.connect((stick, "surface"), (end, "surface")).unwrap();
    let count = |b: &Board| b.write(None).source.lines().filter(|l| l.contains("= stick(")).count();
    assert_eq!(count(&b), 1);
    b.block_mut(stick).unwrap().set("places", json!("200 200 300 0; 700 300 250 45; 500 800 200 90; 900 900 200 10"));
    let w = b.write(None);
    assert!(w.wrong.is_empty(), "{:?}", w.wrong);
    assert_eq!(count(&b), 4);
    // Three different ones take turns.
    assert_eq!(w.source.matches("material(\"metal_grate\"").count(), 3, "{}", w.source);
    draws(&b, 256);
    assert_eq!(Board::read(&w.source).unwrap().0.write(None).source, w.source);
    b.block_mut(stick).unwrap().set("kinds", json!(1));
    assert_eq!(b.write(None).source.matches("material(\"metal_grate\"").count(), 1);
    // Nothing is stuck on when all are taken away, and nonsense is said, not drawn.
    b.block_mut(stick).unwrap().set("places", json!(""));
    assert_eq!(count(&b), 0);
    draws(&b, 256);
    b.block_mut(stick).unwrap().set("places", json!("1 2 3"));
    assert_eq!(b.write(None).wrong[0].0, stick);
}

#[test]
fn pictures_of_boxes_know_what_is_see_through() {
    let mut b = Board::around("brick", &Map::new());
    let grate = b.add_texture("metal_grate", &Map::new(), [0.0, 400.0]);
    let r = made(&b);
    let w = b.write(None);
    let list = pictures(&r.material, &r.controls, 1, &w.shows, 64, Live::default()).map_err(|_| "").unwrap();
    for p in list { assert_eq!(p.solid.is_some(), p.id == grate, "{}", p.id) }
}

#[test]
fn boxes_keep_the_size_they_were_pulled_to() {
    let mut b = starters().remove(0).2;
    let plain = b.write(None).source;
    let id = b.blocks.iter().find(|x| Board::has_picture(x)).unwrap().id;
    let (before, top) = (b.size(id), b.top(b.block(id).unwrap()));
    b.block_mut(id).unwrap().size = [430.0, 260.0];
    // The part with the picture grows with it, everything below keeps its height.
    assert_eq!(b.block(id).unwrap().pic(), 260.0);
    assert_eq!(b.size(id), [430.0, before[1] - top + 260.0 + 14.0]);

    let w = b.write(None);
    let (read, changed) = Board::read(&w.source).unwrap();
    assert!(read == b && !changed);
    // The size changes nothing about the texture, and boxes that were left alone are written as before.
    assert_eq!(text_of(&w.source), text_of(&plain));
    b.block_mut(id).unwrap().size = [0.0; 2];
    assert_eq!(b.write(None).source, plain);

    // Copies are as large, and in order nothing lies on anything else.
    for x in &mut b.blocks { x.size = [250.0 + 60.0 * (x.id % 5) as f32, 100.0 + 50.0 * (x.id % 3) as f32] }
    let copy = b.double(&HashSet::from([id]));
    let copy = *copy.iter().next().unwrap();
    assert_eq!(b.block(copy).unwrap().size, b.block(id).unwrap().size);
    b.add("note", [0.0; 2]);
    b.tidy();
    let place: Vec<_> = b.blocks.iter().map(|x| (x.at, b.size(x.id))).collect();
    for (i, (p, s)) in place.iter().enumerate() {
        for (q, t) in &place[..i] { assert!((0..2).any(|k| p[k] + s[k] <= q[k] || q[k] + t[k] <= p[k]), "{p:?} {s:?} {q:?} {t:?}") }
    }
    // Nonsense in a file does no harm.
    let odd = w.source.replace("[430.0,260.0]", "[\"x\",-1e300]");
    assert_ne!(odd, w.source);
    assert_eq!(Board::read(&odd).unwrap().0.block(id).unwrap().size, [0.0; 2]);
}
