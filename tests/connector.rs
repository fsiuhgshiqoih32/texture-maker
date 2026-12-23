//! Talks to the program the way an AI app does: a child process and JSON lines.

use base64::Engine;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Talk { p: Child, to: Option<ChildStdin>, from: BufReader<ChildStdout>, home: PathBuf }

impl Talk {
    fn new(name: &str) -> Talk {
        let home = std::env::temp_dir().join(format!("texmaker_talk_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let mut p = Command::new(env!("CARGO_BIN_EXE_texmaker")).arg("serve").env("TEXMAKER_HOME", &home).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        Talk { to: p.stdin.take(), from: BufReader::new(p.stdout.take().unwrap()), p, home }
    }
    fn send(&mut self, line: &str) { writeln!(self.to.as_mut().unwrap(), "{line}").unwrap() }
    fn hear(&mut self) -> Value { let mut s = String::new(); self.from.read_line(&mut s).unwrap(); serde_json::from_str(&s).unwrap() }
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.send(&json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}).to_string());
        let r = self.hear();
        assert_eq!(r["id"], 7);
        r
    }
    fn call(&mut self, tool: &str, args: Value) -> Value { self.ask("tools/call", json!({"name": tool, "arguments": args}))["result"].clone() }
    fn good(&mut self, tool: &str, args: Value) -> Value { let r = self.call(tool, args); assert_eq!(r["isError"], false, "{r}"); r }
    fn wrong(&mut self, tool: &str, args: Value) -> String { let r = self.call(tool, args); assert_eq!(r["isError"], true); r["content"][0]["text"].as_str().unwrap().into() }
}

impl Drop for Talk {
    fn drop(&mut self) {
        drop(self.to.take()); // the end of its input ends the program
        let code = self.p.wait().unwrap();
        let _ = std::fs::remove_dir_all(&self.home);
        if !std::thread::panicking() { assert!(code.success()) }
    }
}

fn picture(r: &Value) -> (u32, u32) {
    let d = base64::engine::general_purpose::STANDARD.decode(r["content"][0]["data"].as_str().unwrap()).unwrap();
    assert!(d.len() < 700_000);
    let img = image::load_from_memory(&d).unwrap();
    (img.width(), img.height())
}

#[test]
fn protocol() {
    let mut t = Talk::new("protocol");
    let r = t.ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}));
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    t.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#); // gets no answer
    assert_eq!(t.ask("ping", json!({}))["result"], json!({}));
    let tools = t.ask("tools/list", json!({}))["result"]["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), 9);
    for tool in &tools { assert_eq!(tool["inputSchema"]["type"], "object"); assert!(tool["annotations"]["readOnlyHint"].is_boolean()) }
    for (line, code) in [("{nope", -32700), ("[1]", -32600), (r#"{"jsonrpc":"2.0","id":1,"method":"no/such"}"#, -32601), (r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"x"}}"#, -32602)] {
        t.send(line);
        assert_eq!(t.hear()["error"]["code"], code, "{line}");
    }
    // Broken text does not end it.
    t.to.as_mut().unwrap().write_all(b"\xff\xfe\n").unwrap();
    assert_eq!(t.hear()["error"]["code"], -32700);
    assert_eq!(t.ask("ping", json!({}))["result"], json!({}));
}

#[test]
fn mistakes_come_back_as_help() {
    let mut t = Talk::new("mistakes");
    assert!(t.wrong("preview_texture", json!({"material": "brick", "rust": 1})).contains("inside controls"));
    assert!(t.wrong("preview_texture", json!({"material": "brik"})).contains("brick"));
    assert!(t.wrong("preview_texture", json!({"material": "brick", "controls": {"dirt": 5}})).contains("from 0 to 1"));
    assert!(t.wrong("preview_texture", json!({"material": "brick", "look": "Nope"})).contains("Old factory"));
    assert!(t.wrong("preview_texture", json!({"code": "out color = nois(\"a\", 4)"})).contains("noise"));
    assert!(t.wrong("preview_texture", json!({"material": "brick", "show": ["nope"]})).contains("grout"));
    assert!(t.wrong("match_photo", json!({"material": "brick", "photo": "C:/no/such.jpg"})).contains("no file"));
    assert!(t.wrong("make_texture", json!({"material": "brick", "size": 1000})).contains("512"));
    assert!(t.wrong("make_texture", json!({"material": "brick", "out_dir": "here"})).contains("full path"));
    assert!(t.wrong("save_material", json!({"name": "brick", "code": "out color = #808080"})).contains("built-in"));
    assert!(t.wrong("save_material", json!({"name": "../x", "code": "out color = #808080"})).contains("letters"));
}

#[test]
fn an_ai_makes_its_own_material() {
    let mut t = Talk::new("own");
    assert!(t.good("guide", json!({}))["content"][0]["text"].as_str().unwrap().contains("scatter"));
    let code = "about \"Blue slime.\"\ngroup \"Creature\"\ncolor color = #3060a0 \"Colour.\"\ndial wet = 0.5 \"Shine.\"\nlook \"Red\": color=#a03020\nc = cells(\"c\", 6)\nh = 0.02 * smooth(0, 0.3, c.edge)\nout color = tint(color, 0.7 + 20 * h)\nout height = h\nout rough = mix(0.8, 0.1, wet)";
    assert!(picture(&t.good("preview_texture", json!({"code": code}))).0 > 1000);
    picture(&t.good("preview_texture", json!({"code": code, "show": ["h", "c.edge", "color"]})));
    picture(&t.good("preview_texture", json!({"code": code, "variants": [{}, {"look": "Red"}, {"controls": {"wet": 1}, "seed": 4}]})));
    t.good("save_material", json!({"name": "goo", "code": code}));
    assert!(t.wrong("save_material", json!({"name": "goo", "code": code})).contains("already"));
    t.good("save_material", json!({"name": "goo", "code": code, "replace": true}));
    let list = t.good("list_materials", json!({"search": "goo", "pictures": true}));
    assert!(list["content"][1]["text"].as_str().unwrap().contains("Yours\n- goo: Blue slime. Looks: Red."), "{list}");
    picture(&list);
    let read = t.good("read_material", json!({"material": "goo"}));
    assert!(read["content"][1]["text"].as_str().unwrap().contains(code));

    let args = json!({"material": "goo", "look": "Red", "size": 256, "engine": "godot"});
    let r = t.good("make_texture", args.clone());
    picture(&r);
    let report: Value = serde_json::from_str(r["content"][1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(PathBuf::from(report["folder"].as_str().unwrap()), t.home.join("textures").join("goo"));
    for f in report["files"].as_object().unwrap().values() { assert!(t.home.join("textures/goo").join(f.as_str().unwrap()).is_file()) }
    assert!(t.wrong("make_texture", args.clone()).contains("replace"));
    // The window finds the latest recipe.
    let live: Value = serde_json::from_str(&std::fs::read_to_string(t.home.join("live.json")).unwrap()).unwrap();
    assert_eq!((&live["material"], &live["controls"]["color"]), (&json!("goo"), &json!("#a03020")));
    // And matches a photo.
    let photo = t.home.join("textures/goo/goo_color.png");
    let r = t.good("match_photo", json!({"material": "goo", "photo": photo, "seconds": 2, "keep": ["wet"]}));
    picture(&r);
    // A broken file in the folder is reported and harms nothing.
    std::fs::write(t.home.join("materials/broken.material"), "out color = (").unwrap();
    assert!(t.good("list_materials", json!({}))["content"][0]["text"].as_str().unwrap().contains("broken"));
}

#[test]
fn fitting_tiles_and_stickers_for_an_ai() {
    let mut t = Talk::new("tiles");
    let r = t.good("preview_texture", json!({"material": "grass", "tiles": 4}));
    assert!(picture(&r).0 > 1000);
    let r = t.good("make_texture", json!({"material": "grass", "tiles": 3, "size": 256}));
    let report: Value = serde_json::from_str(r["content"][1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(report["more_tiles"].as_array().unwrap().len(), 2);
    assert!(t.home.join("textures/grass/grass_3_color.png").is_file());
    assert!(t.wrong("preview_texture", json!({"material": "grass", "tiles": 99})).contains("9"));
    let code = "about \"Red dot.\"\ngroup \"Stickers\"\non \"concrete\"\nout color = #a01010\nout alpha = smooth(0.3, 0.28, hypot(u - 0.5, v - 0.5) + 0.02 * noise(\"d\", 5))";
    picture(&t.good("preview_texture", json!({"code": code, "tiles": 2})));
    let r = t.good("make_texture", json!({"code": code, "name": "dot", "size": 256}));
    assert!(r["content"][1]["text"].as_str().unwrap().contains("sticker"), "{r}");
}

fn report(r: &Value) -> Value { serde_json::from_str(r["content"][1]["text"].as_str().unwrap()).unwrap() }

#[test]
fn a_whole_set_for_an_ai() {
    let mut t = Talk::new("set");
    let flat = "about \"Flat.\"\ndial moss = 0.2 \"Moss.\"\nout color = mix(#808080, #406020, moss)";
    let set = json!([{"material": "brick", "controls": {"dirt": 0.1}}, {"material": "brick", "look": "Old factory"}, {"name": "yard", "material": "dirt"}, {"name": "own", "code": flat, "as": "wall"}]);
    let args = json!({"textures": set, "shared": {"dirt": 0.7, "moss": 0.6, "banana": 1}});
    let r = t.good("preview_set", args.clone());
    assert!(picture(&r).0 > 1000);
    let r = report(&r);
    let names: Vec<_> = r["textures"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["brick", "brick_2", "yard", "own"]);
    // What a texture sets itself goes before what is shared.
    assert_eq!((&r["textures"][0]["recipe"]["controls"]["dirt"], &r["textures"][1]["recipe"]["controls"]["dirt"], &r["textures"][3]["recipe"]["controls"]["moss"]), (&json!(0.1), &json!(0.7), &json!(0.6)));
    assert!(r["together"].to_string().contains("banana") && !r["together"].to_string().contains("moss"), "{r}");

    let mut make = args.clone();
    for (k, v) in [("name", json!("village")), ("size", json!(256)), ("engine", json!("unreal"))] { make[k] = v }
    let r = report(&t.good("make_set", make.clone()));
    let folder = t.home.join("textures/village");
    assert_eq!(PathBuf::from(r["folder"].as_str().unwrap()), t.home.join("textures").join("village"));
    for one in r["textures"].as_array().unwrap() { for f in one["files"].as_object().unwrap().values() { assert!(folder.join(one["name"].as_str().unwrap()).join(f.as_str().unwrap()).is_file(), "{f}") } }
    assert!(folder.join("village_set.jpg").is_file() && folder.join("own/own_orm.png").is_file());
    assert!(t.wrong("make_set", make.clone()).contains("replace"));
    make["replace"] = json!(true);
    t.good("make_set", make.clone());
    // The file it leaves makes the same set again.
    let again: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("village_set.json")).unwrap()).unwrap();
    let again = report(&t.good("preview_set", json!({"textures": again["textures"]})));
    for k in 0..4 { assert_eq!(again["textures"][k]["recipe"]["controls"], r["textures"][k]["recipe"]["controls"]) }

    for (list, word) in [(json!([]), "list"), (json!([{"material": "brik"}]), "brick"), (json!([{"material": "brick", "dirt": 1}]), "inside controls"), (json!([{"name": "../x", "material": "brick"}]), "texture 1"), (json!([{"name": "a", "material": "brick"}, {"name": "A", "material": "dirt"}]), "already")] {
        assert!(t.wrong("preview_set", json!({"textures": list})).contains(word), "{word}");
    }
    assert!(t.wrong("make_set", json!({"textures": [{"material": "brick"}], "name": "village", "size": 256})).contains("replace"));
}

#[test]
fn an_example_a_view_like_in_a_game_and_photos() {
    let mut t = Talk::new("example");
    let code = "about \"Smooth grey rock.\"\ngroup \"Rock\"\nh = noise(\"h\", 4)\nout color = #77736c * (1 + 0.1 * h)\nout height = 0.02 * h";
    let r = t.good("preview_texture", json!({"code": code}));
    let (w, h) = picture(&r);
    assert!(w > 1000 && h > 1000);
    let r = report(&r);
    assert!(r["example"]["material"].is_string(), "{r}");
    let checks = &r["checks"];
    assert!(checks["compared_with_photos"]["photos"].as_str().unwrap().contains("of rock"), "{r}");
    assert!(checks["advice"].to_string().contains("Too smooth"), "{r}");
    // Without an example, as a wall, or next to a chosen one.
    let r = report(&t.good("preview_texture", json!({"code": code, "beside": "none", "as": "wall", "tile_meters": 4})));
    assert!(r["example"].is_null(), "{r}");
    let r = report(&t.good("preview_texture", json!({"material": "brick", "beside": "bark: Pine"})));
    assert!(r["example"]["material"].to_string().contains("bark") && r["checks"]["compared_with_photos"].is_null(), "{r}");
    assert!(t.wrong("preview_texture", json!({"material": "brick", "beside": "zzqxv"})).len() > 5);
    assert!(t.wrong("preview_texture", json!({"material": "brick", "as": "ceiling"})).contains("floor"));
    assert!(t.wrong("preview_texture", json!({"material": "brick", "tile_meters": -1})).len() > 5);
}
