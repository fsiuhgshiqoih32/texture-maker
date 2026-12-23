//! A ready-made material: a flat 1 m square with every map connected, as one .glb.
//!
//! Blender, Godot, Roblox Studio's importer and glTF plugins for Unity and Unreal read this
//! format, so nobody has to wire the images up by hand.

use serde_json::{Value, json};

pub struct Picture {
    pub label: &'static str,
    pub kind: &'static str,
    pub data: Vec<u8>,
}

/// Pictures in order: color, normal (OpenGL style, as glTF requires), orm, and maybe glow.
/// What can be seen through is a MASK with hard edges or a soft BLEND.
pub fn build(name: &str, pictures: &[Picture], see_through: Option<&str>) -> Vec<u8> {
    let (mut blob, mut views, mut accessors): (Vec<u8>, Vec<Value>, Vec<Value>) = (vec![], vec![], vec![]);
    let mut put = |data: &[u8], target: Option<u32>| {
        while blob.len() % 4 != 0 { blob.push(0) }
        let mut view = json!({"buffer": 0, "byteOffset": blob.len(), "byteLength": data.len()});
        if let Some(t) = target { view["target"] = json!(t) }
        views.push(view);
        blob.extend(data);
        views.len() - 1
    };
    let floats = |list: &[f32]| list.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let place = [-0.5, 0.0, 0.5, 0.5, 0.0, 0.5, 0.5, 0.0, -0.5, -0.5, 0.0, -0.5];
    for (data, kind) in [
        (floats(&place), "VEC3"),
        (floats(&[0.0, 1.0, 0.0].repeat(4)), "VEC3"),
        (floats(&[1.0, 0.0, 0.0, 1.0].repeat(4)), "VEC4"),
        (floats(&[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]), "VEC2"),
    ] {
        accessors.push(json!({"bufferView": put(&data, Some(34962)), "componentType": 5126, "count": 4, "type": kind}));
    }
    accessors[0]["min"] = json!([-0.5, 0.0, -0.5]);
    accessors[0]["max"] = json!([0.5, 0.0, 0.5]);
    let faces: Vec<u8> = [0u16, 1, 2, 0, 2, 3].iter().flat_map(|x| x.to_le_bytes()).collect();
    accessors.push(json!({"bufferView": put(&faces, Some(34963)), "componentType": 5123, "count": 6, "type": "SCALAR"}));
    let images: Vec<Value> = pictures.iter()
        .map(|p| json!({"name": format!("{name}_{}", p.label), "mimeType": format!("image/{}", p.kind), "bufferView": put(&p.data, None)})).collect();
    while blob.len() % 4 != 0 { blob.push(0) }

    let mut material = json!({
        "name": name, "normalTexture": {"index": 1}, "occlusionTexture": {"index": 2},
        "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicRoughnessTexture": {"index": 2}},
    });
    if pictures.len() > 3 {
        material["emissiveTexture"] = json!({"index": 3});
        material["emissiveFactor"] = json!([1, 1, 1]);
    }
    if let Some(how) = see_through {
        material["alphaMode"] = json!(how);
        material["doubleSided"] = json!(true);
    }
    let doc = json!({
        "asset": {"version": "2.0", "generator": "Texture Maker"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": name}],
        "meshes": [{"name": name, "primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1, "TANGENT": 2, "TEXCOORD_0": 3}, "indices": 4, "material": 0}]}],
        "materials": [material],
        "textures": (0..pictures.len()).map(|i| json!({"source": i, "sampler": 0})).collect::<Vec<_>>(),
        "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}],
        "images": images, "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": blob.len()}],
    });
    let mut text = doc.to_string().into_bytes();
    while text.len() % 4 != 0 { text.push(b' ') }
    let mut out = vec![];
    out.extend(b"glTF");
    for x in [2, 12 + 8 + text.len() as u32 + 8 + blob.len() as u32, text.len() as u32] { out.extend(x.to_le_bytes()) }
    out.extend(b"JSON");
    out.extend(&text);
    out.extend((blob.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(&blob);
    out
}
