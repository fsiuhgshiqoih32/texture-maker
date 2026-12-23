//! The material language: what it computes, and what it says when something is wrong.

use serde_json::Map;
use std::sync::Arc;
use texmaker::core::{Recipe, Surface};
use texmaker::materials::Material;

fn draw(code: &str) -> Result<Surface, String> {
    let m = Arc::new(Material::new("test", code).map_err(|e| e.to_string())?);
    Recipe { controls: m.resolve(&Map::new())?, material: m, seed: 1, relief: 1.0, tiles: 1 }.make(256)
}

/// Every pixel of a grey expression.
fn value(expression: &str) -> Vec<f32> {
    draw(&format!("out height = 0.001 * ({expression})\nout color = #808080")).unwrap_or_else(|e| panic!("{expression}: {e}")).height.iter().map(|x| x * 1000.0).collect()
}

fn mistake(code: &str) -> String {
    match draw(code) { Ok(_) => panic!("no mistake found in: {code}"), Err(e) => e }
}

#[test]
fn arithmetic() {
    for (code, want) in [
        ("1 + 2 * 3", 7.0), ("(1 + 2) * 3", 9.0), ("2 ^ 3 ^ 2", 512.0), ("-2 ^ 2", -4.0), ("-1 % 4", 3.0), ("7 % 4", 3.0), ("1 - 2 - 3", -4.0),
        ("8 / 4 / 2", 1.0), ("1 < 2 && 2 < 1", 0.0), ("1 < 2 || 2 < 1", 1.0), ("!0 + 1", 2.0), ("3 >= 3 ? 5 : 6", 5.0), ("clamp(5)", 1.0),
        ("mix(2, 4, 0.5)", 3.0), ("smooth(0, 1, 0.5)", 0.5), ("smooth(1, 0, 0.25)", 0.84375), ("frac(-0.25)", 0.75), ("round(2.5) + round(3.5)", 6.0),
        ("min(3, 1, 2) + max(3, 1, 2)", 4.0), ("atan2(1, 0) * 2 - PI", 0.0), ("#ffffff.r + rgb(0.25, 0.5, 1).g", 1.5), ("grey(#ffffff)", 1.0), ("pixel * 256", 1.0),
    ] {
        let got = value(code);
        assert!(got.iter().all(|x| (x - want).abs() < 1e-3), "{code} gives {} and not {want}", got[0]);
    }
}

#[test]
fn fields() {
    let u = value("u");
    assert!(u[0] < 0.005 && u[255] > 0.99 && u[0] == u[256]);
    let v = value("v");
    assert!(v[0] < 0.005 && v[255 * 256] > 0.99);
    let moved = value("at(noise(\"a\", 4), u + 0.25, v)");
    let still = value("noise(\"a\", 4)");
    assert!((0..192).all(|x| (moved[x] - still[x + 64]).abs() < 1e-4));
    let share = value("cover(noise(\"m\", 5), 0.3)");
    let part = share.iter().sum::<f32>() / share.len() as f32;
    assert!((part - 0.3).abs() < 0.03, "cover gives {part}");
    assert!(value("highest(u) - lowest(u) + average(0 * u + 3)").iter().all(|x| (x - 3.99609).abs() < 0.001));
}

#[test]
fn control_flow_and_functions() {
    let s = draw("dial k = 0.5 \"k\"\ncount n = 3 in 1..9 \"n\"\nfn f(a, b = 2) = a * b\nfn two(a) {\n  c = a + 1\n  return c, c * 2\n}\nh = 0\nfor i in 0..n { h += f(i) }\nif k > 0.4 { h += 100 } else { h += 1000 }\np, q = two(1)\nh += q\nh += two(3).y\nout height = h / 1000\nout color = #808080").unwrap();
    assert!((s.height[7] - 0.118).abs() < 1e-6, "{}", s.height[7]);
}

#[test]
fn mistakes_name_the_line_and_help() {
    for (code, line, words) in [
        ("h = nois(\"a\", 4)\nout color = #808080", 1, "noise"),
        ("out color = #808080\nout rouhg = 1", 2, "rough"),
        ("a = 1\nb = a + )\nout color = #808080", 2, ""),
        ("x = colr\nout color = #808080", 1, "colr"),
        ("dial a = 2 \"x\"\nout color = #808080", 1, "0"),
        ("noise(4)", 1, ""),
        ("a = noise(\"n\", 4, gian = 0.4)\nout color = #808080", 1, "gain"),
        ("if noise(\"n\", 4) > 0 { a = 1 }\nout color = #808080", 1, "tile"),
        ("look \"A\": wer=1\nout color = #808080", 1, "wer"),
        ("fn f(x) = f(x)\nout color = #808080 * f(1)", 1, ""),
        ("for i in 0..100000000 { a = 1 }\nout color = #808080", 1, ""),
        ("scatter leaves (500, each = 50) { length = 0.1 }\nout color = draw(leaves).color", 1, "too many"),
        ("scatter leaves (4) { shape = \"tree\" }\nout color = draw(leaves).color", 1, "leaf"),
    ] {
        let e = mistake(code);
        assert!(e.contains(&format!("ine {line}")), "{code:?}: {e}");
        assert!(e.contains(words), "{code:?}: {e}");
    }
    assert!(mistake("h = 1").contains("out color"));
}

#[test]
fn nonsense_never_panics() {
    for code in ["", "((((", "\"", "out", "out color", "a = ", "}", "{", "fn", "fn f(", "#", "#12", "🌱 = 1", "a = 1 ? 2", "look", "count n = 5 in 9..2", "scatter", "out color = 1/0", "out color = sqrt(-1) + ln(0)", "x = \"text\" + 1"] {
        let _ = draw(code);
    }
    let deep = format!("out color = {}1{}", "(".repeat(5000), ")".repeat(5000));
    let _ = draw(&deep);
    let _ = draw(&format!("out color = 1{}", " + 1".repeat(50_000)));
    let _ = draw(&format!("out color = {}1", "-".repeat(50_000)));
    let _ = draw(&"if 1 {\n".repeat(20_000));
    let s = draw("z = floor(u / 2)\nout color = 1 / z\nout height = sqrt(-1 - u)\nout rough = ln(z)").unwrap();
    assert!(s.height.iter().chain(&s.rough).chain(&s.color[0]).all(|x| x.is_finite()));
}

#[test]
fn the_guide_is_true() {
    let guide = texmaker::guide::text();
    let blocks: Vec<&str> = guide.split("```").skip(1).step_by(2).collect();
    assert_eq!(blocks.len(), 5);
    draw(blocks[0]).unwrap();
    draw(blocks[3]).unwrap();
    // The second shows headers, the third needs a ground to lie on.
    let head = blocks[1].replace("                      group", "\ngroup");
    draw(&format!("{head}\nout color = color * wear * rows * (weave == \"twill\")")).map(|_| ()).unwrap_or_else(|e| assert!(e.contains("picture"), "{e}"));
    draw(&format!("h = 0.01 * noise(\"h\", 4)\nmask = 1\nground = #4a3a2a\n{}", blocks[2])).unwrap();
    let sticker = draw(&blocks[4].replace("...", "cover = smooth(0.4, 0.3, hypot(u - 0.5, v - 0.5))\nout color = #302010")).unwrap();
    let alpha = sticker.alpha.unwrap();
    assert!(alpha.iter().any(|a| *a > 0.9) && alpha[..64].iter().all(|a| *a < 0.01));
    assert!(!guide.contains("{{"));
}

/// Draw the red channel of a small material.
fn red(code: &str, n: usize) -> Vec<f32> {
    let m = Material::new("t", code).unwrap();
    let r = texmaker::core::Recipe { controls: m.resolve(&serde_json::Map::new()).unwrap(), material: std::sync::Arc::new(m), seed: 3, relief: 1.0, tiles: 1 };
    r.make(n).unwrap().color[0].clone()
}

#[test]
fn kinds_get_their_shares() {
    let k = red("t = tiles(64)\nout color = rgb(kind(t.id, \"k\", 0.5, 0.3) / 2, 0, 0)", 256);
    let share = |x: f32| k.iter().filter(|v| (**v - x).abs() < 0.01).count() as f32 / k.len() as f32;
    assert!((share(0.0) - 0.5).abs() < 0.03 && (share(0.5) - 0.3).abs() < 0.03 && (share(1.0) - 0.2).abs() < 0.03, "{} {} {}", share(0.0), share(0.5), share(1.0));
    // One share is enough: the rest is kind 1.
    let k = red("t = tiles(64)\nout color = rgb(kind(t.id, \"k\", 0.25), 0, 0)", 256);
    assert!((k.iter().sum::<f32>() / k.len() as f32 - 0.75).abs() < 0.03);
}

#[test]
fn soft_joins_stay_close() {
    for (x, want) in [("soft_min(0.3, 0.7, 0.05)", 0.3), ("soft_min(0.5, 0.5, 0.05)", 0.45), ("soft_max(0.3, 0.7, 0.05)", 0.7), ("soft_max(0.5, 0.5, 0.05)", 0.55), ("soft_min(0.4, 0.6, 0)", 0.4)] {
        let got = red(&format!("out color = rgb({x}, 0, 0) * (u < 2)"), 256)[0];
        assert!((got - want).abs() < 1e-4, "{x} gives {got}");
    }
}

#[test]
fn maze_looks_the_same_at_every_size() {
    let code = "out color = rgb(0.5 + 0.5 * maze(\"m\", 12), 0, 0)";
    let (a, b) = (red(code, 256), red(code, 512));
    let off: f32 = (0..256 * 256).map(|i| { let (x, y) = (i % 256 * 2, i / 256 * 2); (a[i] - (b[y * 512 + x] + b[y * 512 + x + 1] + b[(y + 1) * 512 + x] + b[(y + 1) * 512 + x + 1]) / 4.0).abs() }).sum::<f32>() / 65536.0;
    assert!(off < 0.03, "{off}");
    let (lo, hi) = a.iter().fold((1f32, 0f32), |(l, h), x| (l.min(*x), h.max(*x)));
    assert!(lo < 0.1 && hi > 0.95, "{lo} {hi}");
}

#[test]
fn close_up_is_read_and_checked() {
    use texmaker::core::read_close;
    assert_eq!(read_close(&serde_json::json!("0.3, 0.7,0.1")).unwrap(), [0.3, 0.7, 0.1]);
    assert_eq!(read_close(&serde_json::json!([0, 1, 1])).unwrap(), [0.0, 1.0, 1.0]);
    for bad in [serde_json::json!("1,2"), serde_json::json!([0.5, 0.5, 0]), serde_json::json!([0.5, 0.5, 3]), serde_json::json!(true)] { assert!(read_close(&bad).is_err(), "{bad}") }
}

#[test]
fn stickers_go_where_they_should() {
    let dot = "s = surface(#ffffff, alpha = smooth(0.32, 0.3, max(abs(u - 0.5), 2 * abs(v - 0.5))))\ng = surface(#000000)\n";
    let n = 256;
    let at = |code: &str, x: f32, y: f32| red(&format!("{dot}out surface = {code}"), n)[(y * n as f32) as usize * n + (x * n as f32) as usize];
    // A lying bar, 0.6 wide and 0.3 high in its own picture.
    assert!(at("stick(g, s)", 0.5, 0.5) > 0.99 && at("stick(g, s)", 0.6, 0.5) > 0.99 && at("stick(g, s)", 0.5, 0.6) < 0.01);
    assert!(at("stick(g, s, 0.2, 0.7)", 0.2, 0.7) > 0.99 && at("stick(g, s, 0.2, 0.7)", 0.5, 0.5) < 0.01);
    // Turned by a quarter it stands.
    assert!(at("stick(g, s, turn = 90)", 0.5, 0.6) > 0.99 && at("stick(g, s, turn = 90)", 0.6, 0.5) < 0.01);
    assert!(at("stick(g, s, size = 0.1)", 0.52, 0.5) > 0.99 && at("stick(g, s, size = 0.1)", 0.6, 0.5) < 0.01);
    // Over the border it goes on at the other side.
    assert!(at("stick(g, s, 1, 0.5)", 0.05, 0.5) > 0.99 && at("stick(g, s, 1, 0.5)", 0.95, 0.5) > 0.99);
    // What is not see-through is stuck on as a square, like a poster.
    let k = red("out surface = stick(surface(#000000), surface(#ffffff), size = 0.5)", n);
    assert!(k[70 * n + 70] > 0.99 && k[60 * n + 60] < 0.01);
}

#[test]
fn a_sticker_says_what_it_is_shown_on() {
    let m = Material::new("t", "group \"Stickers\"\non \"asphalt\"\nout alpha = 0.5\nout color = #ffffff").unwrap();
    assert_eq!(m.program.on, "asphalt");
}

#[test]
fn painted_strokes_cover_what_they_should() {
    let n = 256;
    let k = red("out color = rgb(by_hand(\"100 0 100: 500 500; 50 0 -100: 500 500; 60 0 50: 950 200, 1050 200\"), 0, 0)", n);
    let at = |x: f32, y: f32| k[(y * n as f32) as usize * n + (x * n as f32) as usize];
    assert!(at(0.5, 0.5) < 0.01, "rubbed out in the middle");
    assert!(at(0.58, 0.5) > 0.99 && at(0.5, 0.7) < 0.01);
    assert!((at(0.02, 0.2) - 0.5).abs() < 0.01 && (at(0.97, 0.2) - 0.5).abs() < 0.01, "goes on over the border");
}
