//! The connector for Claude and other AI apps: an MCP server over stdin and stdout.
//!
//! Newline-delimited JSON-RPC 2.0. Only protocol messages go to stdout.

use crate::core::{self, ENGINES, Look, Recipe, SIZES};
use crate::lang::Control;
use crate::materials::Material;
use crate::{VERSION, fit, guide, live, materials, set, tiles};
use base64::Engine;
use serde_json::{Map, Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Makes seamless PBR textures for games and 3D. It has a library of materials with controls, and it runs materials \
you write yourself in a small language, so you can make any surface.\n\n\
1. list_materials, with pictures if you want to see them. If one is close, preview_texture with its controls or looks.\n\
2. If none fits, read guide, then write your own: read_material shows the code of any material, which is the best start for a similar one. \
Send it to preview_texture as code.\n\
3. Look at every preview and judge it like an artist: does it read as the material at first glance, does the light bring out its shape, does it repeat visibly \
in the view like in a game? Your own code is shown next to a finished texture of the library: say honestly which of the two is better and why, then close the gap. \
Follow the advice in checks; for ground and rock it compares with measured photos. Improve it several times; the first version is rarely good. Use variants to compare ideas in one picture.\n\
4. When part of your code looks wrong, preview_texture with show draws single steps of it. When the user has a photo to match, look at it, pick or write the material, \
then let match_photo find the settings.\n\
5. save_material puts your material in the user's library, with its controls. make_texture writes the finished files.\n\
6. For a large floor or wall, use tiles: 4, so that it does not look repeated. What a game puts on top of other things, such as blood, cracks or bullet holes, \
is in the group Stickers.\n\
7. When several textures belong together, such as everything for a village, use preview_set until they match, then make_set.\n\n\
If the user has a picture that should become the texture itself, use the material from_photo.";

fn tools() -> Value {
    let recipe = json!({
        "material": {"type": "string", "description": "Name of a material from list_materials."},
        "code": {"type": "string", "description": "Instead of a name: the whole text of a material you wrote (see guide)."},
        "look": {"type": "string", "description": "One of the material's ready-made looks."},
        "controls": {"type": "object", "description": "Settings of this material, e.g. {\"rust\": 0.6, \"color\": \"#3f6f78\"}. They go on top of the look. What is left out keeps its default."},
        "seed": {"type": "integer", "minimum": 0, "description": "Another seed gives another variation. Default 1."},
        "relief": {"type": "number", "minimum": 0, "maximum": 4, "description": "Multiplies the depth of the bumps. Default 1."},
        "tiles": {"type": "integer", "minimum": 1, "maximum": tiles::MOST, "description": "More than 1: that many different tiles with the same border, which fit together in any order, so that a large floor or wall does not repeat visibly. For a sticker: that many different ones. Default 1."},
    });
    let with = |more: Value| {
        let mut m = recipe.as_object().unwrap().clone();
        m.extend(more.as_object().unwrap().clone());
        Value::Object(m)
    };
    let variant = json!({"type": "object", "properties": recipe, "additionalProperties": false});
    let mut part = recipe.as_object().unwrap().clone();
    part.extend(json!({
        "name": {"type": "string", "description": "Name of its folder and files, e.g. roof. Default: the material's name."},
        "as": {"type": "string", "enum": ["floor", "wall"], "description": "How the picture shows it. Default: what suits the material."},
        "tile_meters": {"type": "number", "minimum": 0.05, "maximum": 50, "description": "How wide one tile is in the game. Default 2."},
    }).as_object().unwrap().clone());
    let parts = json!({"type": "array", "minItems": 1, "maxItems": set::MOST, "items": {"type": "object", "properties": part, "additionalProperties": false}, "description": "The textures, e.g. [{\"name\": \"wall\", \"material\": \"half_timbered\"}, {\"name\": \"path\", \"material\": \"cobblestone\", \"look\": \"Mossy\"}]. Walls are shown standing on the first floor."});
    let shared = json!({"type": "object", "description": "Settings for every material that has a control of this name, so that all have the same weather, e.g. {\"moss\": 0.4, \"dirt\": 0.5}. What a texture sets itself goes before."});
    json!([
        {
            "name": "list_materials", "title": "List materials",
            "description": "The materials in the library by group, with their ready-made looks. A search word finds materials and single looks. With pictures you also see them.",
            "inputSchema": {"type": "object", "properties": {
                "search": {"type": "string", "description": "For example: wood, floor, emerald, castle."},
                "pictures": {"type": "boolean", "description": "Also show them in one picture, a small ball each: one per material, or every look that fits when the search leaves up to 60. Default false."},
            }, "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        },
        {
            "name": "read_material", "title": "Read a material",
            "description": "Everything about one material: its controls with ranges and defaults, its looks, and its code. Copy and change the code to make a new material.",
            "inputSchema": {"type": "object", "properties": {"material": {"type": "string"}}, "required": ["material"], "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        },
        {
            "name": "guide", "title": "Guide to writing materials",
            "description": "How to write your own material: the language, every function, and what makes a texture look real. Read it once before writing code.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        },
        {
            "name": "preview_texture", "title": "Preview a texture",
            "description": "Draws a texture in about a second and shows it: on a ball, as a wall of 2 x 2 tiles, close up, like in a game, and as maps; code you wrote also next to a finished texture. Also returns measured facts and advice. Changes no texture files. \
With variants, up to 6 versions appear side by side instead.",
            "inputSchema": {"type": "object", "properties": with(json!({
                "variants": {"type": "array", "maxItems": 6, "items": variant, "description": "Versions to compare. Each one lists only what differs from the settings above, e.g. [{\"seed\": 2}, {\"controls\": {\"rust\": 0.9}}]."},
                "compare_with": {"type": "string", "description": "Full path of a reference picture. It is shown next to the texture, with its main colours."},
                "close_up": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "Where the close-up looks: x and y of its middle and its width, in tile widths. Default [0.5, 0.5, 0.4]; [0.2, 0.7, 0.1] is a very close look at small detail."},
                "as": {"type": "string", "enum": ["floor", "wall"], "description": "How the view like in a game shows it: a floor from eye height, or a long wall. Default: what suits the material."},
                "tile_meters": {"type": "number", "minimum": 0.05, "maximum": 50, "description": "How wide one tile is in that view. Default 2."},
                "beside": {"type": "string", "description": "Which finished texture of the library to show next to it, e.g. \"tree_bark\", \"bark: Pine\" or a search word. Code you wrote gets the most similar one by itself; \"none\" leaves it out."},
                "show": {"type": "array", "items": {"type": "string"}, "maxItems": 6, "description": "Look inside instead: names from the code, e.g. [\"crack\", \"rusty\", \"t.edge\"]. Each is drawn as a grey picture with its lowest and highest value. The way to find out which line goes wrong."},
            })), "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        },
        {
            "name": "match_photo", "title": "Match a photo",
            "description": "Finds the settings that bring a material closest to a photo: it tries hundreds of versions in a few seconds. Works for library materials and for code you wrote; \
the more controls the code has for colours, sizes and amounts, the better the match. Shows photo, result and starting point side by side.",
            "inputSchema": {"type": "object", "properties": with(json!({
                "photo": {"type": "string", "description": "Full path of the picture. Best a flat surface, shot straight on, that fills the frame."},
                "keep": {"type": "array", "items": {"type": "string"}, "description": "Controls that must stay as they are."},
                "seconds": {"type": "number", "minimum": 2, "maximum": 40, "description": "How long to search. Default 12."},
            })), "required": ["photo"], "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        },
        {
            "name": "save_material", "title": "Save a material",
            "description": "Add a material you wrote to the user's library. It then shows up in the Texture Maker window and in list_materials, with its controls and looks.",
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string", "description": "Letters, digits, - and _, e.g. dragon_skin."},
                "code": {"type": "string", "description": "The whole text of the material."},
                "replace": {"type": "boolean", "description": "Overwrite the user's material of this name. Default false."},
            }, "required": ["name", "code"], "additionalProperties": false},
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false},
        },
        {
            "name": "make_texture", "title": "Make a texture",
            "description": "Write the finished files to out_dir/name/: color, normal, roughness, metallic, ao, 16-bit height (glow where the material has it; transparency is inside color), packed maps where the engine wants them, \
a .glb with the finished material, a preview and the recipe. Making the same name again needs replace.",
            "inputSchema": {"type": "object", "properties": with(json!({
                "size": {"type": "integer", "enum": SIZES, "description": "Pixels per side. Default 1024. Roblox shows at most 1024."},
                "engine": {"type": "string", "enum": ENGINES.map(|e| e.0), "description": ENGINES.map(|e| format!("{}: {}", e.0, e.1)).join(" ") + " Default blender."},
                "name": {"type": "string", "description": "Name of the folder and files. Default: the material's name."},
                "out_dir": {"type": "string", "description": "Full path of the folder to write into. Default: Texture Maker/textures in the user's Documents."},
                "replace": {"type": "boolean", "description": "Overwrite an earlier texture of this name. Default false."},
            })), "additionalProperties": false},
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false},
        },
        {
            "name": "preview_set", "title": "Preview a set",
            "description": "Shows several textures that belong together, such as the walls, roof, path and wood of a village, in the same light and as in a game, and says which one does not fit. Changes no files.",
            "inputSchema": {"type": "object", "properties": {"textures": parts, "shared": shared}, "required": ["textures"], "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false},
        },
        {
            "name": "make_set", "title": "Make a set",
            "description": "Writes all textures of a set to out_dir/name/, each into a folder of its own with the same files as make_texture, and one picture of all together. Look at it with preview_set first.",
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string", "description": "Name of the set and its folder, e.g. old_village."},
                "textures": parts, "shared": shared,
                "size": {"type": "integer", "enum": SIZES, "description": "Pixels per side, for all of them. Default 1024. Roblox shows at most 1024."},
                "engine": {"type": "string", "enum": ENGINES.map(|e| e.0), "description": "As in make_texture. Default blender."},
                "out_dir": {"type": "string", "description": "Full path of the folder to write into. Default: Texture Maker/textures in the user's Documents."},
                "replace": {"type": "boolean", "description": "Overwrite an earlier set of this name. Default false."},
            }, "required": ["name", "textures"], "additionalProperties": false},
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false},
        },
    ])
}

fn text(s: impl Into<String>) -> Value {
    json!({"type": "text", "text": s.into()})
}

fn picture(jpeg: &[u8]) -> Value {
    json!({"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(jpeg), "mimeType": "image/jpeg"})
}

fn data(v: &Value) -> Value {
    text(serde_json::to_string_pretty(v).unwrap())
}

/// The materials that fit a search, best first, each with the numbers of the looks that fit.
fn matching(search: &str) -> Vec<(Arc<Material>, Vec<usize>)> {
    let mut out: Vec<(Arc<Material>, Vec<usize>)> = vec![];
    for (m, k) in materials::search(&materials::all(), search) {
        match out.iter_mut().find(|x| Arc::ptr_eq(&x.0, &m)) { Some(x) => x.1.push(k), None => out.push((m, vec![k])) }
    }
    out
}

/// The library as a short text.
pub fn library(search: &str) -> String {
    let found = matching(search);
    let brief = found.len() > 12;
    let mut groups: Vec<(String, Vec<String>)> = vec![];
    for (m, fit) in &found {
        let p = &m.program;
        let names = |fits: bool| (1..=p.looks.len()).filter(|k| fit.contains(k) == fits).map(|k| p.looks[k - 1].0.as_str()).collect::<Vec<_>>().join(", ");
        let group = if m.built_in { p.group.clone() } else { "Yours".to_string() };
        let mut line = format!("- {}: {}", m.name, p.about);
        // Say which looks were found, unless it was the material itself.
        if !fit.contains(&0) { line += &format!(" Looks that fit: {}.", names(true)); }
        let others = if fit.contains(&0) { p.looks.iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join(", ") } else { names(false) };
        if !others.is_empty() { line += &format!(" {}: {others}.", if fit.contains(&0) { "Looks" } else { "Other looks" }); }
        if !brief { line += &format!(" Controls: {}.", p.controls.iter().map(|c| c.0.as_str()).collect::<Vec<_>>().join(", ")); }
        match groups.iter_mut().find(|g| g.0 == group) { Some(g) => g.1.push(line), None => groups.push((group, vec![line])) }
    }
    let mut out: Vec<String> = groups.into_iter().map(|(g, lines)| format!("{g}\n{}", lines.join("\n"))).collect();
    if out.is_empty() { out.push(format!("Nothing matches \"{search}\". Call list_materials without a search word, or write a new material (see guide).")) }
    else if brief { out.push("read_material shows the controls of one material.".into()) }
    let broken = materials::yours().1;
    if !broken.is_empty() {
        out.push(format!("These files in {} have mistakes:\n{}", materials::folder().display(), broken.iter().map(|(n, e)| format!("- {n}: {e}")).collect::<Vec<_>>().join("\n")));
    }
    out.join("\n\n")
}

/// Join a variant onto the settings it differs from.
fn join(base: &Map<String, Value>, more: &Map<String, Value>) -> Map<String, Value> {
    let mut out = base.clone();
    let other = ["material", "code"].iter().any(|k| more.contains_key(*k));
    if other { ["material", "code", "look", "controls"].iter().for_each(|k| { out.remove(*k); }) }
    if more.contains_key("look") { out.remove("controls"); }
    for (k, v) in more {
        match (k.as_str(), out.get_mut(k), v) {
            ("controls", Some(Value::Object(old)), Value::Object(new)) => old.extend(new.clone()),
            _ => { out.insert(k.clone(), v.clone()); }
        }
    }
    out
}

fn call(name: &str, args: &Map<String, Value>, allowed: &Value) -> Result<Vec<Value>, String> {
    let known = allowed.as_object().unwrap();
    if let Some(k) = args.keys().find(|k| !known.contains_key(*k)) {
        let hint = if known.contains_key("controls") { " Settings of a material go inside controls." } else { "" };
        return Err(format!("{name} does not take {k}.{hint}"));
    }
    let get = |k: &str| args.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    let yes = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(false);
    let need = |k: &str| get(k).ok_or_else(|| format!("{k} is missing"));
    let names = |k: &str| match args.get(k) {
        Some(Value::Array(a)) if !a.is_empty() => a.iter().map(|x| x.as_str().map(|s| s.trim().to_string()).ok_or_else(|| format!("{k} must be a list of names"))).collect::<Result<Vec<_>, _>>().map(Some),
        None | Some(Value::Null | Value::Array(_)) => Ok(None),
        _ => Err(format!("{k} must be a list of names")),
    };
    Ok(match name {
        "list_materials" => {
            let search = get("search").unwrap_or("");
            let mut out = vec![text(library(search))];
            if yes("pictures") {
                // Without a picture to work from, from_photo has nothing to show.
                let found: Vec<_> = matching(search).into_iter().filter(|m| !m.0.program.controls.iter().any(|c| c.1 == Control::Picture)).collect();
                let few = found.iter().map(|f| f.1.len()).sum::<usize>() <= 60;
                let list: Vec<_> = found.iter().flat_map(|(m, fit)| fit.iter().take(if few { fit.len() } else { 1 }).map(|k| (m.clone(), *k))).take(150).collect();
                if !list.is_empty() { out.insert(0, picture(&core::postable(&core::gallery(&list, if list.len() <= 12 { 6 } else { 10 })?))); }
            }
            out
        }
        "read_material" => {
            let m = materials::find(need("material")?)?;
            let mut spec = m.spec();
            spec["code"] = Value::Null;
            spec.as_object_mut().unwrap().remove("code");
            vec![data(&spec), text(format!("The code of {}:\n\n{}", m.name, crate::blueprint::text_of(&m.source)))]
        }
        "guide" => vec![text(guide::text())],
        "preview_texture" => {
            if let Some(names) = names("show")? {
                let (jpeg, report) = core::inside(&Recipe::read(args)?, &names)?;
                return Ok(vec![picture(&jpeg), data(&report)]);
            }
            match args.get("variants").and_then(Value::as_array).filter(|v| !v.is_empty()) {
                Some(list) => {
                    if list.len() > 6 { return Err("up to 6 variants fit in one picture".into()) }
                    let recipes = list.iter().enumerate().map(|(i, v)| {
                        let v = v.as_object().ok_or("every variant must be an object")?;
                        Recipe::read(&join(args, v)).map_err(|e| format!("variant {}: {e}", i + 1))
                    }).collect::<Result<Vec<_>, String>>()?;
                    let (jpeg, report) = core::versions(&recipes, &Look::read(args)?)?;
                    vec![picture(&jpeg), data(&report)]
                }
                None => {
                    let r = Recipe::read(args)?;
                    let (jpeg, report) = core::preview(&r, &Look::read(args)?)?;
                    live::tell(&r);
                    vec![picture(&jpeg), data(&report)]
                }
            }
        }
        "match_photo" => {
            let seconds = args.get("seconds").and_then(Value::as_f64).unwrap_or(12.0).clamp(2.0, 40.0);
            let (r, jpeg, report) = fit::matched(&Recipe::read(args)?, need("photo")?, seconds, &names("keep")?.unwrap_or_default())?;
            live::tell(&r);
            vec![picture(&jpeg), data(&report)]
        }
        "save_material" => {
            let (name, code) = (need("name")?, need("code")?);
            let path = materials::save(name, code, yes("replace"))?;
            live::tell(&Recipe::read(&Map::from_iter([("material".to_string(), json!(name))]))?);
            vec![text(format!("Saved to {}. The user finds {name} under Yours in the Texture Maker window, and every tool here knows it by that name.", path.display()))]
        }
        "make_texture" => {
            let r = Recipe::read(args)?;
            let size = args.get("size").filter(|v| !v.is_null()).map_or(Ok(1024), core::read_size)?;
            let out = get("out_dir").map_or_else(core::default_out, PathBuf::from);
            if !out.is_absolute() { return Err(format!("out_dir must be a full path, got {}", out.display())) }
            let name = get("name").unwrap_or(&r.material.name).to_string();
            if core::place(&name, &out)?.1 && !yes("replace") {
                return Err(format!("There already is a texture called {name} in {}. Pick another name, or pass replace: true if it should be overwritten.", out.display()));
            }
            let (jpeg, report) = core::export(&r, size, get("engine").unwrap_or("blender"), Some(&name), &out)?;
            live::tell(&r);
            vec![picture(&jpeg), data(&report)]
        }
        "preview_set" => { let (jpeg, report) = set::show(args)?; vec![picture(&jpeg), data(&report)] }
        "make_set" => {
            let size = args.get("size").filter(|v| !v.is_null()).map_or(Ok(1024), core::read_size)?;
            let out = get("out_dir").map_or_else(core::default_out, PathBuf::from);
            if !out.is_absolute() { return Err(format!("out_dir must be a full path, got {}", out.display())) }
            let (jpeg, report) = set::make(args, need("name")?, size, get("engine").unwrap_or("blender"), &out, yes("replace"))?;
            vec![picture(&jpeg), data(&report)]
        }
        _ => unreachable!(),
    })
}

/// Answer one request. Notifications get no answer.
pub fn handle(message: &Value) -> Option<Value> {
    let bad = |code: i32, text: &str| json!({"jsonrpc": "2.0", "id": message.get("id").cloned().unwrap_or(Value::Null), "error": {"code": code, "message": text}});
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        if message.get("result").is_some() || message.get("error").is_some() { return None }
        return Some(bad(-32600, "Invalid request"));
    };
    let id = message.get("id")?;
    let params = message.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => {
            let wanted = params["protocolVersion"].as_str().unwrap_or("");
            json!({
                "protocolVersion": if VERSIONS.contains(&wanted) { wanted } else { VERSIONS[0] },
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "texture-maker", "title": "Texture Maker", "version": VERSION},
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let all = tools();
            let Some(tool) = all.as_array().unwrap().iter().find(|t| t["name"] == name) else { return Some(bad(-32602, &format!("Unknown tool: {name}"))) };
            let empty = Map::new();
            let args = params["arguments"].as_object().unwrap_or(&empty);
            let done = std::panic::catch_unwind(|| call(name, args, &tool["inputSchema"]["properties"]))
                .unwrap_or_else(|_| Err("Texture Maker ran into an error of its own. Try simpler settings.".into()));
            match done {
                Ok(content) => json!({"content": content, "isError": false}),
                Err(e) => json!({"content": [text(e)], "isError": true}),
            }
        }
        _ => return Some(bad(-32601, &format!("Method not found: {method}"))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

pub fn serve() -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = match line { Ok(l) => l, Err(e) if e.kind() == std::io::ErrorKind::InvalidData => "?".into(), Err(e) => return Err(e) };
        if line.trim().is_empty() { continue }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(m) => handle(&m),
            Err(_) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}})),
        };
        if let Some(r) = reply {
            writeln!(out, "{r}")?;
            out.flush()?;
        }
    }
    Ok(())
}
