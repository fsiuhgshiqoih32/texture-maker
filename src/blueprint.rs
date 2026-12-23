//! Materials made of boxes and wires. A board is written as an ordinary material: one or a few
//! lines of code for every box, and the board itself in a comment on the last line. So everything
//! that works with materials works with these too, and the window can open the boxes again.
//!
//! Between boxes every grey value runs from 0 to 1. A height of 1 is `HIGH` tile widths.

use crate::lang::{Control, Fault};
use crate::materials::{Material, Values, find};
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

/// What a grey height of 1 means, in tile widths.
pub const HIGH: f64 = 0.04;

const MARK: &str = "// blueprint: ";

type Text = Cow<'static, str>;

// ------------------------------------------------------------------ the kinds

/// What runs through a wire.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Type {
    /// One number for the whole tile.
    Number,
    /// A grey picture: one number for every pixel.
    Grey,
    Color,
    /// Color, roughness, metal and height together.
    Surface,
    /// Where on the tile something is read.
    Place,
    /// Which piece of a pattern a pixel belongs to.
    Pieces,
    /// Grey or color, whichever comes in.
    Any,
    /// The same, and whole surfaces too.
    All,
}

impl Type {
    pub fn name(self) -> &'static str {
        match self { Type::Number => "one number", Type::Grey => "a grey picture", Type::Color => "a color", Type::Surface => "a whole surface", Type::Place => "a place", Type::Pieces => "pieces of a pattern", Type::Any => "a grey picture or a color", Type::All => "a picture or a whole surface" }
    }
}

/// What can be set on the box itself while no wire is connected.
#[derive(Clone, PartialEq, Debug)]
pub enum Edit {
    /// Only a wire can give this.
    Nothing,
    /// A number between two others. `step` 1 means whole numbers, 0 any; `fine` gives small numbers more room.
    Bar { or: f64, lo: f64, hi: f64, step: f64, fine: bool, percent: bool },
    Color { or: Text },
    Choice { options: Vec<Text> },
    Text { or: Text },
    /// A picture file on the computer.
    File,
    /// What was painted with a brush, as the text that `hand` reads.
    Strokes,
    /// Where something is stuck on, as the text that `stamps` reads.
    Stamps,
}

#[derive(Clone, Debug)]
pub struct In {
    pub name: Text,
    pub title: Text,
    pub about: Text,
    /// Nothing can be connected if this is missing.
    pub kind: Option<Type>,
    pub edit: Edit,
    /// Shown only when the box is opened wide.
    pub more: bool,
}

#[derive(Clone, Debug)]
pub struct Out { pub name: &'static str, pub title: &'static str, pub kind: Type }

pub struct Kind {
    pub name: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub about: &'static str,
    /// More words that find it in the search.
    pub also: &'static str,
    pub ins: Vec<In>,
    pub outs: Vec<Out>,
}

fn edit(name: &'static str, title: &'static str, about: &'static str, kind: Option<Type>, edit: Edit) -> In {
    In { name: name.into(), title: title.into(), about: about.into(), kind, edit, more: false }
}
fn wire(name: &'static str, title: &'static str, about: &'static str, kind: Type) -> In { edit(name, title, about, Some(kind), Edit::Nothing) }
fn part(name: &'static str, title: &'static str, about: &'static str, kind: Type, or: f64) -> In { edit(name, title, about, Some(kind), Edit::Bar { or, lo: 0.0, hi: 1.0, step: 0.0, fine: false, percent: true }) }
fn bar(name: &'static str, title: &'static str, about: &'static str, or: f64, lo: f64, hi: f64) -> In { edit(name, title, about, Some(Type::Number), Edit::Bar { or, lo, hi, step: 0.0, fine: false, percent: false }) }
fn tiny(name: &'static str, title: &'static str, about: &'static str, or: f64, hi: f64) -> In { edit(name, title, about, Some(Type::Number), Edit::Bar { or, lo: 0.0, hi, step: 0.0, fine: true, percent: true }) }
fn count(name: &'static str, title: &'static str, about: &'static str, or: f64, lo: f64, hi: f64) -> In { edit(name, title, about, Some(Type::Number), Edit::Bar { or, lo, hi, step: 1.0, fine: hi > 40.0, percent: false }) }
fn paint(name: &'static str, title: &'static str, about: &'static str, or: &'static str) -> In { edit(name, title, about, Some(Type::Color), Edit::Color { or: or.into() }) }
fn choice(name: &'static str, title: &'static str, about: &'static str, options: &[&'static str]) -> In { edit(name, title, about, None, Edit::Choice { options: options.iter().map(|o| Text::from(*o)).collect() }) }
fn more(mut i: In) -> In { i.more = true; i }
fn seed() -> In { more(edit("seed", "Variation", "Another number arranges the same pattern differently", None, Edit::Bar { or: 1.0, lo: 1.0, hi: 50.0, step: 1.0, fine: false, percent: false })) }
fn place() -> In { more(wire("place", "Place", "Connect Bend or Move and repeat to change where the pattern lies", Type::Place)) }

fn grey(name: &'static str, title: &'static str) -> Out { Out { name, title, kind: Type::Grey } }
fn pieces() -> Out { Out { name: "pieces", title: "Pieces", kind: Type::Pieces } }
fn skin() -> Vec<Out> {
    vec![Out { name: "surface", title: "Surface", kind: Type::Surface }, Out { name: "color", title: "Color", kind: Type::Color }, grey("rough", "Roughness"), grey("metal", "Metal"), grey("height", "Height")]
}

/// Every kind of box, in the order of the menu.
pub static KINDS: LazyLock<Vec<Kind>> = LazyLock::new(|| {
    let k = |name, title, group, about, also, ins, outs| Kind { name, title, group, about, also, ins, outs };
    let surface = || wire("surface", "Surface", "The surface to change", Type::Surface);
    vec![
        k("result", "Finished texture", "Surfaces", "What the texture looks like in the end. Connect a surface, or single parts.", "output result material end", vec![
            wire("surface", "Surface", "All parts at once. What is connected below takes their place.", Type::Surface),
            wire("color", "Color", "The color without any light on it", Type::Color),
            wire("rough", "Roughness", "Black is a mirror, white is matte", Type::Grey),
            wire("metal", "Metal", "White is bare metal, black is anything else", Type::Grey),
            wire("height", "Height", "White is high, black is low", Type::Grey),
            more(part("depth", "Height strength", "How deep the connected height goes", Type::Number, 0.3)),
            more(wire("glow", "Glow", "The color of light that it gives off", Type::Color)),
            more(wire("solid", "Solid", "Where this is black, the texture has a hole", Type::Grey)),
        ], vec![]),
        k("library", "Library texture", "Surfaces", "A texture from the library with all its settings", "material", vec![], skin()),
        k("surface", "Make a surface", "Surfaces", "Your own color, roughness and height as one surface", "material plain paint plastic", vec![
            paint("color", "Color", "The color without any light on it", "#8a7f72"),
            part("rough", "Roughness", "0 is a mirror, 100 is matte", Type::Grey, 0.7),
            part("metal", "Metal", "100 is bare metal, 0 is anything else", Type::Grey, 0.0),
            wire("height", "Height", "White is high, black is low", Type::Grey),
            part("depth", "Height strength", "How deep the connected height goes", Type::Number, 0.3),
            more(wire("glow", "Glow", "The color of light that it gives off", Type::Color)),
            more(wire("solid", "Solid", "Where this is black, the texture has a hole", Type::Grey)),
        ], skin()),
        k("layer", "Lay over", "Surfaces", "Puts one surface on top of another: moss on stone, paint on metal", "blend mix layer cover combine", vec![
            wire("under", "Below", "The surface underneath", Type::Surface),
            wire("over", "On top", "The surface that covers it", Type::Surface),
            part("mask", "Where", "White is covered, black is not", Type::Grey, 0.5),
            part("follow", "Follow the shape", "0 replaces the ground, 100 lies on it like moss or snow", Type::Number, 0.8),
        ], skin()),
        k("stick", "Stick on", "Surfaces", "Puts see-through things exactly where you click: bullet holes, blood, cracks, posters", "sticker decal stamp place bullet hole blood crack", vec![
            wire("under", "Below", "The surface it is stuck on", Type::Surface),
            wire("sticker", "Sticker", "A see-through texture, such as those in the group Stickers", Type::Surface),
            edit("places", "Places", "Opens the texture to click where it goes", None, Edit::Stamps),
            count("kinds", "Different ones", "So many different ones take turns, so that no two neighbors look the same. For a sticker from the library.", 3.0, 1.0, 4.0),
        ], skin()),
        k("scatter", "Scatter things", "Surfaces", "Leaves, grass, twigs or stones of paper, lying on a surface", "leaves grass petals hair pieces", vec![
            wire("surface", "Ground", "The surface they lie on", Type::Surface),
            part("where", "Where", "White is full of them, black has none", Type::Grey, 1.0),
            choice("shape", "Shape", "What they are", &["leaf", "oak", "maple", "dry", "blade", "clover", "petal", "disc", "stick", "strand", "chip"]),
            count("across", "How many across", "Twice as many across are four times as many in all", 14.0, 1.0, 200.0),
            tiny("length", "Length", "Of one piece, compared with the whole texture", 0.07, 0.4),
            tiny("width", "Width", "Compared with the length", 0.35, 1.0),
            paint("color", "Color", "Of most pieces", "#8a5a2c"),
            part("vary", "Different colors", "How much the pieces differ from each other", Type::Number, 0.4),
            more(part("lift", "Stand up", "0 lies flat, 100 stands", Type::Number, 0.15)),
            more(part("tidy", "Same direction", "0 lies every way, 100 all the same way", Type::Number, 0.0)),
            more(part("rough", "Roughness", "0 is a mirror, 100 is matte", Type::Number, 0.65)),
            seed(),
        ], skin().into_iter().chain([grey("cover", "Where they lie")]).collect()),
        k("bumps", "Add bumps", "Surfaces", "Presses a grey picture into a surface or raises it", "emboss height relief carve", vec![
            surface(),
            wire("height", "Bumps", "White is high, black is low", Type::Grey),
            edit("depth", "Strength", "Below 0 it is pressed in", Some(Type::Number), Edit::Bar { or: 0.3, lo: -1.0, hi: 1.0, step: 0.0, fine: false, percent: true }),
        ], skin()),
        k("dirt", "Dirt in the hollows", "Surfaces", "Lets dirt gather where the surface is low", "grime dust", vec![
            surface(),
            part("amount", "Amount", "How much of the surface is dirty", Type::Number, 0.4),
            paint("color", "Color", "Of the dirt", "#3a3022"),
            more(part("strength", "Strength", "How much the dirt hides", Type::Number, 0.8)),
            seed(),
        ], skin()),
        k("wear", "Worn edges", "Surfaces", "Rubs off what sticks out", "scratched used old", vec![
            surface(),
            part("amount", "Amount", "How much is worn off", Type::Number, 0.3),
            paint("color", "Below it", "The color that comes out", "#9a958f"),
            part("metal", "Metal", "100 if bare metal comes out", Type::Number, 0.0),
            more(part("rough", "Roughness", "Of the worn places", Type::Number, 0.45)),
            seed(),
        ], skin()),
        k("wet", "Make it wet", "Surfaces", "Water that stands in the low places and darkens the rest", "rain puddle water", vec![
            surface(),
            part("amount", "Water", "How much is under water", Type::Number, 0.35),
            part("damp", "Damp around it", "How dark the rest gets", Type::Number, 0.6),
            more(paint("color", "Water color", "Of deep water", "#1d2320")),
        ], skin()),
        k("grade", "Change the colors", "Surfaces", "Turns, strengthens or brightens the colors of a whole surface", "recolor hue saturation brightness gloss", vec![
            surface(),
            bar("hue", "Hue", "Turns the colors, in degrees", 0.0, -180.0, 180.0),
            edit("strength", "Color strength", "0 is grey, 100 is unchanged", Some(Type::Number), Edit::Bar { or: 1.0, lo: 0.0, hi: 2.0, step: 0.0, fine: false, percent: true }),
            edit("light", "Brightness", "100 is unchanged", Some(Type::Number), Edit::Bar { or: 1.0, lo: 0.0, hi: 2.0, step: 0.0, fine: false, percent: true }),
            edit("gloss", "Shine", "Above 0 is smoother, below 0 more matte", Some(Type::Number), Edit::Bar { or: 0.0, lo: -1.0, hi: 1.0, step: 0.0, fine: false, percent: true }),
        ], skin()),

        k("noise", "Clouds", "Patterns", "Soft random patches, large or fine. The most useful pattern of all.", "noise perlin random blotches grain", vec![
            count("across", "Patches across", "Few are large patches, many are fine grain", 6.0, 1.0, 300.0),
            count("detail", "Detail", "How many finer layers lie on top", 5.0, 1.0, 10.0),
            part("gain", "Roughness", "How strong the fine detail is", Type::Number, 0.5),
            more(edit("stretch", "Stretch", "Above 1 lies wide, below 1 stands tall", Some(Type::Number), Edit::Bar { or: 1.0, lo: 0.02, hi: 50.0, step: 0.0, fine: true, percent: false })),
            more(edit("contrast", "Contrast", "How far black and white lie apart", Some(Type::Number), Edit::Bar { or: 1.0, lo: 0.0, hi: 3.0, step: 0.0, fine: false, percent: true })),
            seed(), place(),
        ], vec![grey("value", "Clouds")]),
        k("veins", "Veins", "Patterns", "Thin bright lines that wander and branch", "ridges marble wrinkles lightning", vec![
            count("across", "Veins across", "Few are large, many are fine", 5.0, 1.0, 100.0),
            count("detail", "Detail", "How many finer veins lie between", 4.0, 1.0, 8.0),
            bar("thin", "Thinness", "How thin the lines are", 8.0, 2.0, 40.0),
            seed(), place(),
        ], vec![grey("value", "Veins")]),
        k("cells", "Cells", "Patterns", "Irregular cells side by side: scales, mosaic, dry earth", "voronoi worley cellular mosaic", vec![
            count("across", "Cells across", "", 8.0, 2.0, 100.0),
            part("jitter", "Disorder", "0 is a square grid", Type::Number, 0.9),
            seed(), place(),
        ], vec![grey("edge", "Border distance"), grey("round", "Round bumps"), pieces()]),
        k("tiles", "Tiles and bricks", "Patterns", "Tiles, bricks, hexagons, herringbone or roof tiles with joints", "brick grid hexagon plank floor wall pavement", vec![
            choice("shape", "Shape", "How they are laid", &["tiles", "bricks", "hexagons", "herringbone", "roof tiles"]),
            count("across", "Across", "How many side by side", 6.0, 1.0, 60.0),
            count("down", "Down", "How many rows. Bricks and roof tiles need an even number.", 6.0, 1.0, 120.0),
            tiny("joint", "Joint", "How wide the gap between them is", 0.006, 0.06),
            tiny("round", "Round edges", "How far the edge is rounded", 0.012, 0.08),
            place(),
        ], vec![grey("face", "Tiles, not joints"), grey("round", "Rounded height"), grey("along", "Across each tile"), grey("down", "Down each tile"), pieces()]),
        k("stones", "Pebbles", "Patterns", "Rounded stones lying apart from each other", "stones gravel rocks bumps", vec![
            count("across", "Places across", "", 10.0, 2.0, 80.0),
            part("share", "How many", "How many of the places have a stone", Type::Number, 0.7),
            part("size", "Size", "Of the largest ones", Type::Number, 0.55),
            seed(),
        ], vec![grey("height", "Height"), grey("mask", "Where they lie"), pieces()]),
        k("cracks", "Cracks", "Patterns", "Branching cracks that fade in and out", "broken fissure", vec![
            count("across", "Pieces between them", "Across the texture", 6.0, 2.0, 60.0),
            tiny("width", "Width", "Of the widest cracks", 0.003, 0.03),
            part("amount", "Amount", "How much of the surface is cracked", Type::Number, 0.5),
            seed(),
        ], vec![grey("value", "Cracks")]),
        k("scratches", "Scratches", "Patterns", "Thin straight or bent lines at random places", "strokes lines fibres hair", vec![
            count("count", "How many", "", 200.0, 1.0, 5000.0),
            tiny("length", "Length", "Compared with the whole texture", 0.15, 1.0),
            tiny("width", "Width", "Compared with the whole texture", 0.0015, 0.03),
            bar("angle", "Direction", "In degrees. 0 lies flat, 90 stands.", 0.0, -90.0, 90.0),
            part("spread", "Disorder", "0 is all the same direction", Type::Number, 1.0),
            more(edit("curve", "Bend", "How much they curve", Some(Type::Number), Edit::Bar { or: 0.0, lo: 0.0, hi: 1.0, step: 0.0, fine: false, percent: true })),
            seed(),
        ], vec![grey("value", "Scratches")]),
        k("maze", "Winding lines", "Patterns", "Lines of even width that wind about: zebra, coral, worm tracks", "maze fingerprint zebra coral", vec![
            count("across", "Lines across", "", 14.0, 3.0, 60.0), seed(),
        ], vec![grey("value", "Lines")]),
        k("stripes", "Stripes", "Patterns", "Waves, stripes or folds, straight or slanted", "waves lines corrugated", vec![
            count("across", "Side by side", "How many from left to right", 8.0, 0.0, 100.0),
            count("down", "One above the other", "How many from top to bottom. Both together make them slanted.", 0.0, 0.0, 100.0),
            choice("shape", "Shape", "Of each stripe", &["wave", "stripe", "fold", "step"]),
            part("share", "Thickness", "Of the bright part of a stripe", Type::Number, 0.5),
            place(),
        ], vec![grey("value", "Stripes")]),
        k("dots", "Dots", "Patterns", "Circles, rings, squares or diamonds in rows", "circle ring square diamond studs holes polka", vec![
            choice("shape", "Shape", "", &["circle", "ring", "square", "diamond"]),
            count("across", "Across", "How many side by side", 8.0, 1.0, 80.0),
            part("size", "Size", "100 touches the next one", Type::Grey, 0.6),
            part("soft", "Soft edge", "0 is sharp", Type::Number, 0.1),
            choice("rows", "Rows", "How the rows stand to each other", &["straight", "shifted"]),
            place(),
        ], vec![grey("value", "Dots"), pieces()]),
        k("picture", "Your picture", "Patterns", "A picture or photo from your computer, made seamless", "photo image file texture sample", vec![
            edit("file", "Picture", "Any JPG, PNG or WebP on this computer", None, Edit::File),
            part("zoom", "Zoom", "Show a smaller part of it, larger", Type::Number, 0.0),
            part("even", "Remove shadows", "Evens out bright corners and shadows", Type::Number, 0.7),
        ], vec![Out { name: "color", title: "Color", kind: Type::Color }]),

        k("paint", "Paint by hand", "Masks", "You paint where something goes. Connect it to Where of a Lay over box.", "brush draw mask splat place spot", vec![
            edit("strokes", "Paint", "Opens the texture to paint on it", None, Edit::Strokes),
            part("ragged", "Ragged edge", "How naturally the border frays. 0 is as smooth as the brush.", Type::Number, 0.4),
            more(count("fine", "Fineness of the edge", "Few are large bays, many are small teeth", 12.0, 2.0, 80.0)),
            seed(),
        ], vec![grey("value", "Painted")]),
        k("cover", "Highest part", "Masks", "White where a picture is highest, for exactly as much of the texture as you say", "mask threshold amount cover", vec![
            wire("x", "Picture", "What decides where", Type::Grey),
            part("amount", "Amount", "How much of the texture becomes white", Type::Number, 0.4),
            part("soft", "Soft edge", "0 is sharp", Type::Number, 0.15),
        ], vec![grey("value", "Mask")]),
        k("edges", "Edges and hollows", "Masks", "Finds what sticks out and what lies deep", "curvature worn dirt cavity", vec![
            wire("height", "Height", "The height to look at", Type::Grey),
            tiny("width", "Width", "How wide an edge is", 0.006, 0.05),
        ], vec![grey("edges", "Edges"), grey("hollows", "Hollows")]),
        k("levels", "Contrast", "Masks", "Everything below the first value becomes black, above the second white", "levels smoothstep sharpen threshold", vec![
            part("x", "Picture", "", Type::Grey, 0.5),
            part("lo", "Black below", "", Type::Grey, 0.3),
            part("hi", "White above", "", Type::Grey, 0.7),
        ], vec![grey("value", "Result")]),
        k("pick", "Pick some pieces", "Masks", "Chooses whole tiles, cells or pebbles at random", "random select choose", vec![
            wire("pieces", "Pieces", "From a pattern", Type::Pieces),
            part("amount", "Amount", "How many are chosen", Type::Number, 0.3),
            seed(),
        ], vec![grey("value", "Mask")]),
        k("random", "Random grey for each piece", "Masks", "Gives every tile, cell or pebble its own shade of grey", "per tile variation", vec![
            wire("pieces", "Pieces", "From a pattern", Type::Pieces),
            part("lo", "Darkest", "", Type::Grey, 0.0),
            part("hi", "Brightest", "", Type::Grey, 1.0),
            seed(),
        ], vec![grey("value", "Grey")]),
        k("drip", "Drips", "Masks", "Lets a picture run down: rain streaks, rust, soot", "smear water stain leak run", vec![
            wire("x", "Picture", "Where it starts to run", Type::Grey),
            part("length", "Length", "How far it runs", Type::Number, 0.25),
        ], vec![grey("value", "Drips")]),

        k("mix", "Mix", "Grey pictures", "A where the mask is black, B where it is white", "lerp blend interpolate", vec![
            part("a", "A", "", Type::Grey, 0.0), part("b", "B", "", Type::Grey, 1.0), part("t", "Mask", "", Type::Grey, 0.5),
        ], vec![grey("value", "Result")]),
        k("math", "Calculate", "Grey pictures", "Adds, multiplies or compares two pictures", "math add subtract multiply divide min max power plus minus times", vec![
            choice("how", "How", "", &["multiply", "add", "subtract", "lowest", "highest", "difference", "power", "divide"]),
            part("a", "A", "", Type::Any, 0.5), part("b", "B", "", Type::Any, 0.5),
        ], vec![Out { name: "value", title: "Result", kind: Type::Any }]),
        k("invert", "Turn around", "Grey pictures", "Black becomes white and white becomes black", "invert one minus negative reverse", vec![part("x", "Picture", "", Type::Any, 0.0)], vec![Out { name: "value", title: "Result", kind: Type::Any }]),
        k("range", "Fit into a range", "Grey pictures", "Black becomes the first value, white the second", "remap map range", vec![
            part("x", "Picture", "", Type::Grey, 0.5), part("lo", "Black becomes", "", Type::Grey, 0.2), part("hi", "White becomes", "", Type::Grey, 0.8),
        ], vec![grey("value", "Result")]),
        k("blur", "Blur", "Grey pictures", "Makes a picture soft", "smooth soften", vec![
            wire("x", "Picture", "", Type::Any), tiny("radius", "Radius", "Compared with the whole texture", 0.01, 0.2),
        ], vec![Out { name: "value", title: "Result", kind: Type::Any }]),

        k("color", "Color", "Colors", "One color for as many boxes as you like", "constant", vec![paint("color", "Color", "", "#8a5a33")], vec![Out { name: "color", title: "Color", kind: Type::Color }]),
        k("ramp", "Color ramp", "Colors", "Turns a grey picture into colors, from dark to bright", "gradient map colorize", vec![
            part("t", "Picture", "Black takes the first color, white the last", Type::Grey, 0.5),
            edit("c1", "Black", "", None, Edit::Color { or: "#201a14".into() }),
            edit("c2", "Dark", "", None, Edit::Color { or: "#4a3a28".into() }),
            edit("c3", "Bright", "", None, Edit::Color { or: "#8a7350".into() }),
            edit("c4", "White", "", None, Edit::Color { or: "#c8b58c".into() }),
            more(part("p2", "Place of dark", "", Type::Number, 0.33)), more(part("p3", "Place of bright", "", Type::Number, 0.66)),
        ], vec![Out { name: "color", title: "Color", kind: Type::Color }]),
        k("blend", "Mix two colors", "Colors", "The first where the mask is black, the second where it is white", "lerp", vec![
            paint("a", "First", "", "#5c4a36"), paint("b", "Second", "", "#a08a68"), part("t", "Mask", "", Type::Grey, 0.5),
        ], vec![Out { name: "color", title: "Color", kind: Type::Color }]),
        k("shade", "Shade a color", "Colors", "Makes a color darker and brighter, as a grey picture says", "tint brighter darker variation", vec![
            paint("color", "Color", "", "#8a5a33"),
            part("light", "Picture", "Black makes it darker, white brighter, grey leaves it", Type::Grey, 0.5),
            part("strength", "Strength", "", Type::Number, 0.3),
            more(edit("warm", "Warmth", "Above 0 the bright parts are warmer, below 0 cooler", Some(Type::Number), Edit::Bar { or: 0.0, lo: -1.0, hi: 1.0, step: 0.0, fine: false, percent: true })),
        ], vec![Out { name: "color", title: "Color", kind: Type::Color }]),
        k("hue", "Change a color", "Colors", "Turns, strengthens or brightens a color", "saturation brightness recolor", vec![
            paint("color", "Color", "", "#8a5a33"),
            bar("hue", "Hue", "In degrees", 0.0, -180.0, 180.0),
            edit("strength", "Strength", "0 is grey, 100 is unchanged", Some(Type::Number), Edit::Bar { or: 1.0, lo: 0.0, hi: 2.0, step: 0.0, fine: false, percent: true }),
            edit("light", "Brightness", "100 is unchanged", Some(Type::Number), Edit::Bar { or: 1.0, lo: 0.0, hi: 2.0, step: 0.0, fine: false, percent: true }),
        ], vec![Out { name: "color", title: "Color", kind: Type::Color }]),

        k("bend", "Bend", "Places", "Makes straight patterns crooked. Connect it to the Place of a pattern.", "warp distort wobble", vec![
            count("across", "Bends across", "Few are wide curves, many are a tremble", 5.0, 1.0, 100.0),
            tiny("amount", "Strength", "How far it is bent", 0.02, 0.2),
            count("detail", "Detail", "", 3.0, 1.0, 8.0),
            seed(), place(),
        ], vec![Out { name: "place", title: "Place", kind: Type::Place }]),
        k("move", "Move and repeat", "Places", "Shifts, turns, mirrors or repeats. Connect it to the Place of a pattern.", "rotate scale tile offset mirror", vec![
            count("times", "Repeat", "How often it fits into the texture", 1.0, 1.0, 16.0),
            edit("right", "To the right", "", Some(Type::Number), Edit::Bar { or: 0.0, lo: -0.5, hi: 0.5, step: 0.0, fine: false, percent: true }),
            edit("down", "Down", "", Some(Type::Number), Edit::Bar { or: 0.0, lo: -0.5, hi: 0.5, step: 0.0, fine: false, percent: true }),
            choice("turn", "Turn", "", &["not", "a quarter", "upside down", "three quarters"]),
            choice("mirror", "Mirror", "", &["no", "yes"]),
            place(),
        ], vec![Out { name: "place", title: "Place", kind: Type::Place }]),
        k("look", "Read at a place", "Places", "Bends, moves or repeats something finished, even a whole surface", "warp move distort sample at", vec![
            wire("x", "Picture", "A picture or a whole surface", Type::All), wire("place", "Place", "From Bend or Move and repeat", Type::Place),
        ], vec![Out { name: "value", title: "Result", kind: Type::All }]),

        k("slider", "Slider", "Settings", "Becomes a slider on the Settings page. Connect it to as many values as you like.", "parameter dial control expose", vec![
            edit("name", "Name", "What the slider is called", None, Edit::Text { or: "Amount".into() }),
            edit("value", "Value", "", None, Edit::Bar { or: 0.5, lo: 0.0, hi: 1.0, step: 0.0, fine: false, percent: true }),
            more(edit("lo", "At 0 %", "What the slider gives when it is all the way down", None, Edit::Bar { or: 0.0, lo: 0.0, hi: 1.0, step: 0.0, fine: false, percent: false })),
            more(edit("hi", "At 100 %", "What the slider gives when it is all the way up", None, Edit::Bar { or: 1.0, lo: 0.0, hi: 1.0, step: 0.0, fine: false, percent: false })),
        ], vec![Out { name: "value", title: "Value", kind: Type::Number }]),
        k("whole", "Whole number", "Settings", "Becomes a slider with whole numbers on the Settings page", "count integer parameter", vec![
            edit("name", "Name", "What it is called", None, Edit::Text { or: "Count".into() }),
            edit("value", "Value", "", None, Edit::Bar { or: 6.0, lo: 1.0, hi: 40.0, step: 1.0, fine: false, percent: false }),
            more(edit("lo", "Lowest", "", None, Edit::Bar { or: 1.0, lo: 0.0, hi: 300.0, step: 1.0, fine: true, percent: false })),
            more(edit("hi", "Highest", "", None, Edit::Bar { or: 40.0, lo: 1.0, hi: 300.0, step: 1.0, fine: true, percent: false })),
        ], vec![Out { name: "value", title: "Value", kind: Type::Number }]),
        k("tint", "Color setting", "Settings", "Becomes a color on the Settings page", "color parameter", vec![
            edit("name", "Name", "What it is called", None, Edit::Text { or: "Color".into() }),
            edit("color", "Color", "", None, Edit::Color { or: "#8a5a33".into() }),
        ], vec![Out { name: "color", title: "Color", kind: Type::Color }]),
        k("note", "Note", "Settings", "A few words to yourself. It changes nothing.", "comment text", vec![edit("text", "Text", "", None, Edit::Text { or: "Write something".into() })], vec![]),
    ]
});

pub fn kind(name: &str) -> Option<&'static Kind> { KINDS.iter().find(|k| k.name == name) }

// ------------------------------------------------------------------ the board

#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub id: u32,
    pub kind: &'static str,
    pub at: [f32; 2],
    /// Only what differs from how the box comes.
    pub values: Values,
    /// 0 is only the title, 1 the usual, 2 everything.
    pub open: u8,
    /// How wide it was pulled, and how high its picture or its text. 0 is as it comes.
    pub size: [f32; 2],
}

/// An end of a wire: a box and the name of a socket.
pub type End = (u32, String);

#[derive(Clone, PartialEq, Debug)]
pub struct Wire { pub from: End, pub to: End }

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Board { pub blocks: Vec<Block>, pub wires: Vec<Wire> }

/// A board as code.
pub struct Written {
    pub source: String,
    /// Which box a line of the code belongs to.
    pub lines: Vec<(usize, u32)>,
    /// Names in the code that show what a box gives.
    pub shows: Vec<(u32, Show)>,
    /// What the controls stand at.
    pub controls: Values,
    /// Boxes that cannot work as they are, and why.
    pub wrong: Vec<(u32, String)>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Show { Grey(String), Color(String), Surface(String), Place(String) }

/// The settings of a library texture that a box can offer.
fn library_ins(m: &Material) -> Vec<In> {
    let mut k = 0;
    let mut list: Vec<In> = m.program.controls.iter().map(|(name, c, about, _)| {
        k += 1;
        let (kind, edit) = match c {
            Control::Dial { default } => (Some(Type::Grey), Edit::Bar { or: *default, lo: 0.0, hi: 1.0, step: 0.0, fine: false, percent: true }),
            Control::Count { default, lo, hi, step } => (Some(Type::Number), Edit::Bar { or: *default as f64, lo: *lo as f64, hi: *hi as f64, step: *step as f64, fine: *hi > 100, percent: false }),
            Control::Color { default } => (Some(Type::Color), Edit::Color { or: default.clone().into() }),
            Control::Choice { options } => (None, Edit::Choice { options: options.iter().map(|o| o.clone().into()).collect() }),
            Control::Picture => (None, Edit::File),
        };
        In { name: name.clone().into(), title: title(name).into(), about: about.clone().into(), kind, edit, more: k > 5 }
    }).collect();
    let own = |n: &str| m.control(n).is_some();
    if !own("times") { list.push(more(count("times", "Repeat", "How often it fits into the texture", 1.0, 1.0, 16.0))) }
    if !own("seed") { list.push(seed()) }
    if !own("place") { list.push(place()) }
    list
}

/// `wood_planks` to `Wood planks`.
pub fn title(s: &str) -> String {
    let mut out = String::new();
    for c in s.replace('_', " ").chars() {
        match out.chars().last() {
            None => out.extend(c.to_uppercase()),
            Some(before) => { if c.is_ascii_digit() && before.is_alphabetic() { out.push(' ') } out.push(c) }
        }
    }
    out
}

/// A number as short as it can be written without losing anything that shows.
fn short(x: f64) -> String {
    let x = if x.abs() < 1e-9 { 0.0 } else { x };
    let digits = if x.abs() >= 100.0 { 2 } else if x.abs() >= 1.0 { 4 } else { 6 };
    let s = format!("{x:.digits$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

fn quoted(s: &str) -> String { format!("\"{}\"", s.replace(['"', '\n', '\r'], "'")) }

/// A stable number for a text, to notice that code was changed by hand.
fn mark_of(text: &str) -> String {
    let mut h = 0xcbf29ce484222325u64;
    for b in text.trim().bytes().filter(|b| *b != b'\r') { h = (h ^ b as u64).wrapping_mul(0x100000001b3) }
    format!("{h:016x}")
}

/// The code of a material without the board behind it.
pub fn text_of(source: &str) -> &str {
    match source.rfind(MARK) { Some(at) if at == 0 || source.as_bytes()[at - 1] == b'\n' => &source[..at], _ => source }
}

/// Was this material made of boxes?
pub fn has_board(source: &str) -> bool { text_of(source).len() < source.len() }

const RESERVED: [&str; 24] = ["if", "else", "for", "in", "fn", "return", "out", "scatter", "and", "or", "not", "true", "false", "u", "v", "x", "y", "i", "pi", "tau", "pixel", "look", "about", "group"];

impl Block {
    pub fn kind(&self) -> &'static Kind { kind(self.kind).unwrap() }

    pub fn wide(&self) -> f32 { if self.size[0] > 0.0 { self.size[0].clamp(NARROWEST, WIDEST) } else { WIDE } }

    /// The side of its picture. The names of what it gives need their room beside it.
    pub fn pic(&self) -> f32 { (if self.size[1] > 0.0 { self.size[1].max(PIC / 2.0) } else { PIC }).min(self.wide() - (WIDE - PIC)) }

    /// How high the text of a note is.
    pub fn text_height(&self) -> f32 { if self.size[1] > 0.0 { self.size[1].clamp(ROW, WIDEST) } else { 3.0 * ROW } }

    /// The library texture that this box shows.
    pub fn material(&self) -> Option<Result<Arc<Material>, String>> {
        (self.kind == "library").then(|| find(self.values.get("material").and_then(Value::as_str).unwrap_or_default()).map_err(|e| e.split(" Available: ").next().unwrap_or_default().trim_end().to_string()))
    }

    pub fn ins(&self) -> Cow<'static, [In]> {
        match self.material() {
            None => Cow::Borrowed(&self.kind().ins),
            Some(Ok(m)) => Cow::Owned(library_ins(&m)),
            Some(Err(_)) => Cow::Borrowed(&[]),
        }
    }

    pub fn title(&self) -> String {
        if self.kind == "library" { title(self.values.get("material").and_then(Value::as_str).unwrap_or("?")) } else { self.kind().title.into() }
    }

    pub fn number(&self, name: &str) -> f64 {
        self.values.get(name).and_then(Value::as_f64).unwrap_or_else(|| match self.ins().iter().find(|i| i.name == name).map(|i| i.edit.clone()) { Some(Edit::Bar { or, .. }) => or, _ => 0.0 })
    }

    pub fn text(&self, name: &str) -> String {
        self.values.get(name).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| match self.ins().iter().find(|i| i.name == name).map(|i| i.edit.clone()) {
            Some(Edit::Color { or } | Edit::Text { or }) => or.into_owned(),
            Some(Edit::Choice { options }) => options.first().cloned().unwrap_or_default().into_owned(),
            Some(Edit::Stamps) => crate::stamps::FIRST.into(),
            _ => String::new(),
        })
    }

    /// Set a value, or forget it if that is how the box comes.
    pub fn set(&mut self, name: &str, v: Value) {
        self.values.remove(name);
        let usual = match self.ins().iter().find(|i| i.name == name).map(|i| i.edit.clone()) {
            Some(Edit::Bar { or, .. }) => v.as_f64() == Some(or),
            Some(Edit::Color { or } | Edit::Text { or }) => v.as_str() == Some(&*or),
            Some(Edit::Choice { options }) => v.as_str() == options.first().map(|o| &**o),
            _ => false,
        };
        if !usual { self.values.insert(name.into(), v); }
    }

    /// Its name in the code.
    fn var(&self) -> String {
        let word = if self.kind == "library" { self.values.get("material").and_then(Value::as_str).unwrap_or("texture") } else { self.kind };
        let word: String = word.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        format!("{}{word}_{}", if word.starts_with(|c: char| c.is_ascii_digit()) { "m_" } else { "" }, self.id)
    }

    /// Its name on the Settings page, if it is a setting.
    fn setting(&self) -> Option<String> {
        if !["slider", "whole", "tint"].contains(&self.kind) { return None }
        let mut s = String::new();
        for c in self.text("name").trim().chars().flat_map(char::to_lowercase) {
            if c.is_alphanumeric() { s.push(c) } else if !s.ends_with('_') && !s.is_empty() { s.push('_') }
        }
        let s: String = s.trim_end_matches('_').chars().take(40).collect();
        let s = if s.is_empty() { self.kind.to_string() } else { s };
        Some(if s.starts_with(|c: char| c.is_numeric()) || RESERVED.contains(&s.as_str()) { format!("n_{s}") } else { s })
    }
}

impl Board {
    pub fn block(&self, id: u32) -> Option<&Block> { self.blocks.iter().find(|b| b.id == id) }
    pub fn block_mut(&mut self, id: u32) -> Option<&mut Block> { self.blocks.iter_mut().find(|b| b.id == id) }

    pub fn add(&mut self, kind: &'static str, at: [f32; 2]) -> u32 {
        let id = self.blocks.iter().map(|b| b.id).max().unwrap_or(0) + 1;
        self.blocks.push(Block { id, kind, at, values: Map::new(), open: 1, size: [0.0; 2] });
        id
    }

    pub fn add_texture(&mut self, name: &str, controls: &Values, at: [f32; 2]) -> u32 {
        let id = self.add("library", at);
        let b = self.block_mut(id).unwrap();
        b.values.insert("material".into(), json!(name));
        for (k, v) in controls { b.set(k, v.clone()) }
        id
    }

    /// Only the box for the finished texture.
    pub fn empty() -> Board {
        let mut b = Board::default();
        b.add("result", [0.0, 0.0]);
        b
    }

    /// A material of the library as one box.
    pub fn around(name: &str, controls: &Values) -> Board {
        let mut b = Board::empty();
        let id = b.add_texture(name, controls, [-300.0, 0.0]);
        b.connect((id, "surface"), (1, "surface")).ok();
        b.tidy();
        b
    }

    /// Take boxes away, with their wires. The box for the finished texture stays.
    pub fn remove(&mut self, ids: &HashSet<u32>) {
        self.blocks.retain(|b| b.kind == "result" || !ids.contains(&b.id));
        let left: HashSet<u32> = self.blocks.iter().map(|b| b.id).collect();
        self.wires.retain(|w| left.contains(&w.from.0) && left.contains(&w.to.0));
    }

    /// The boxes once more, a little beside them, with the wires between them and into them.
    pub fn double(&mut self, ids: &HashSet<u32>) -> HashSet<u32> {
        let part = Board { blocks: self.blocks.iter().filter(|b| ids.contains(&b.id)).cloned().collect(), wires: self.wires.iter().filter(|w| ids.contains(&w.to.0)).cloned().collect() };
        self.paste(&part, [36.0, 36.0])
    }

    /// Add the boxes of another board. Wires from boxes that it does not have go to ours of the same number.
    pub fn paste(&mut self, part: &Board, by: [f32; 2]) -> HashSet<u32> {
        let mut new = HashMap::new();
        for b in part.blocks.iter().filter(|b| b.kind != "result") {
            let id = self.add(b.kind, [b.at[0] + by[0], b.at[1] + by[1]]);
            let n = self.block_mut(id).unwrap();
            (n.values, n.open, n.size) = (b.values.clone(), b.open, b.size);
            new.insert(b.id, id);
        }
        for w in &part.wires {
            let Some(to) = new.get(&w.to.0) else { continue };
            let from = match new.get(&w.from.0) { Some(f) => *f, None if self.block(w.from.0).is_some() && !part.blocks.iter().any(|b| b.id == w.from.0) => w.from.0, None => continue };
            self.connect((from, &w.from.1), (*to, &w.to.1)).ok();
        }
        new.into_values().collect()
    }

    pub fn wire_to(&self, to: u32, socket: &str) -> Option<&Wire> { self.wires.iter().find(|w| w.to.0 == to && w.to.1 == socket) }

    /// What an output gives here: some depend on what goes in.
    pub fn gives(&self, id: u32, out: &str) -> Option<Type> { self.gives_at(id, out, 0) }

    fn gives_at(&self, id: u32, out: &str, deep: usize) -> Option<Type> {
        let b = self.block(id)?;
        let o = b.kind().outs.iter().find(|o| o.name == out)?;
        if !matches!(o.kind, Type::Any | Type::All) || deep > 200 { return Some(if deep > 200 { Type::Grey } else { o.kind }) }
        let mut best = Type::Number;
        for i in b.ins().iter().filter(|i| matches!(i.kind, Some(Type::Any | Type::All))) {
            match self.wire_to(id, &i.name).and_then(|w| self.gives_at(w.from.0, &w.from.1, deep + 1)) {
                Some(Type::Surface) => best = Type::Surface,
                Some(Type::Color) if best != Type::Surface => best = Type::Color,
                Some(Type::Grey) if best == Type::Number => best = Type::Grey,
                None if i.edit == Edit::Nothing && best == Type::Number => best = Type::Grey,
                _ => {}
            }
        }
        Some(if b.kind != "math" && b.kind != "invert" && best == Type::Number { Type::Grey } else { best })
    }

    /// May this output go into this input?
    pub fn fits(&self, from: (u32, &str), to: (u32, &str)) -> Result<(), String> {
        let give = self.gives(from.0, from.1).ok_or("that box is gone")?;
        let b = self.block(to.0).ok_or("that box is gone")?;
        let ins = b.ins();
        let i = ins.iter().find(|i| i.name == to.1).ok_or("that box is gone")?;
        let Some(want) = i.kind else { return Err(format!("{} can only be set on the box.", i.title)) };
        if from.0 == to.0 || self.comes_from(from.0, to.0) { return Err("That would go around in a circle.".into()) }
        use Type::*;
        let good = match want {
            Number => give == Number,
            Grey | Color | Any => matches!(give, Number | Grey | Color) || give == Surface,
            Surface => matches!(give, Surface | Color),
            All => matches!(give, Number | Grey | Color | Surface),
            Place => give == Place,
            Pieces => give == Pieces,
        };
        if good { return Ok(()) }
        Err(match want {
            Number => format!("{} needs one number for the whole texture. Use a Slider or Whole number box.", i.title),
            Pieces => format!("{} needs the Pieces of a pattern such as Tiles and bricks or Cells.", i.title),
            Place => format!("{} needs a box from the group Places, such as Bend.", i.title),
            _ => format!("{} needs {}, but this gives {}.", i.title, want.name(), give.name()),
        })
    }

    /// Does the box `id` use anything that `other` gives?
    fn comes_from(&self, id: u32, other: u32) -> bool {
        let (mut open, mut seen) = (vec![id], HashSet::new());
        while let Some(x) = open.pop() {
            if x == other { return true }
            if seen.insert(x) { open.extend(self.wires.iter().filter(|w| w.to.0 == x).map(|w| w.from.0)) }
        }
        false
    }

    /// Draw a wire. An input has only one, so the old one goes.
    pub fn connect(&mut self, from: (u32, &str), to: (u32, &str)) -> Result<(), String> {
        self.fits(from, to)?;
        self.wires.retain(|w| !(w.to.0 == to.0 && w.to.1 == to.1));
        self.wires.push(Wire { from: (from.0, from.1.into()), to: (to.0, to.1.into()) });
        self.check();
        Ok(())
    }

    /// Drop wires that no longer fit, because what comes in somewhere else has changed.
    pub fn check(&mut self) {
        loop {
            let bad = self.wires.iter().position(|w| {
                let rest = Board { blocks: self.blocks.clone(), wires: self.wires.iter().filter(|x| *x != w).cloned().collect() };
                rest.fits((w.from.0, &w.from.1), (w.to.0, &w.to.1)).is_err() && self.block(w.to.0).is_none_or(|b| !matches!(b.material(), Some(Err(_))))
            });
            match bad { Some(k) => { self.wires.remove(k); } None => return }
        }
    }

    /// The first free input of a box that takes this.
    pub fn open_input(&self, from: (u32, &str), to: u32) -> Option<String> {
        let b = self.block(to)?;
        let give = self.gives(from.0, from.1)?;
        let fit = |i: &&In| self.fits(from, (to, &i.name)).is_ok();
        let free = |i: &&In| self.wire_to(to, &i.name).is_none();
        let ins = b.ins();
        ins.iter().filter(fit).filter(free).find(|i| i.kind == Some(give)).or_else(|| ins.iter().filter(fit).find(free)).or_else(|| ins.iter().find(fit)).map(|i| i.name.to_string())
    }

    /// Boxes in an order in which each comes after what it needs.
    fn order(&self) -> Vec<u32> {
        let mut done: Vec<u32> = vec![];
        let mut open: Vec<u32> = self.blocks.iter().map(|b| b.id).collect();
        open.sort_by_key(|id| (self.block(*id).unwrap().kind == "result", *id));
        while !open.is_empty() {
            let k = open.iter().position(|id| self.wires.iter().filter(|w| w.to.0 == *id).all(|w| !open.contains(&w.from.0))).unwrap_or(0);
            done.push(open.remove(k));
        }
        done
    }

    /// Everything that the finished texture uses.
    pub fn used(&self) -> HashSet<u32> {
        let (mut open, mut seen) = (self.blocks.iter().filter(|b| b.kind == "result").map(|b| b.id).collect::<Vec<_>>(), HashSet::new());
        while let Some(x) = open.pop() { if seen.insert(x) { open.extend(self.wires.iter().filter(|w| w.to.0 == x).map(|w| w.from.0)) } }
        seen
    }

    // ------------------------------------------------------------- how it lies

    /// Put the boxes in columns, in the order in which things flow, with as few crossings as is easy.
    pub fn tidy(&mut self) {
        let mut column: HashMap<u32, usize> = HashMap::new();
        for id in self.order().into_iter().rev() { // from the result to the left
            let c = self.wires.iter().filter(|w| w.from.0 == id).filter_map(|w| column.get(&w.to.0)).max().map_or(0, |c| c + 1);
            column.insert(id, c);
        }
        // What is connected to nothing lies apart, below everything.
        let apart: Vec<u32> = self.blocks.iter().filter(|b| b.kind != "result" && !self.wires.iter().any(|w| w.from.0 == b.id || w.to.0 == b.id)).map(|b| b.id).collect();
        let last = column.iter().filter(|(id, _)| !apart.contains(id)).map(|(_, c)| *c).max().unwrap_or(0);
        const GAP: [f32; 2] = [64.0, 26.0];
        let mut lowest = 0f32;
        let mut tops: HashMap<u32, f32> = HashMap::new();
        let mut left = WIDE + GAP[0]; // where the column to the right begins
        for c in 0..=last {
            let mut list: Vec<(f32, u32)> = self.order().into_iter().filter(|id| column[id] == c && !apart.contains(id)).map(|id| {
                // Level with the boxes it goes into, so that the main line runs along the top.
                let to: Vec<f32> = self.wires.iter().filter(|w| w.from.0 == id).filter_map(|w| {
                    let b = self.block(w.to.0)?;
                    let k = self.rows(b).0.iter().position(|i| i.name == w.to.1)? as f32;
                    Some(tops.get(&w.to.0)? + k * ROW)
                }).collect();
                (if to.is_empty() { 0.0 } else { to.iter().sum::<f32>() / to.len() as f32 }, id)
            }).collect();
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            // The widest box says how wide the column is, and they all end at the same line.
            let right = left - GAP[0];
            left = right - list.iter().map(|x| self.size(x.1)[0]).fold(0.0, f32::max);
            let mut free = f32::MIN;
            for (want, id) in list {
                let y = want.max(free).round();
                self.block_mut(id).unwrap().at = [right - self.size(id)[0], y];
                tops.insert(id, y);
                free = y + self.size(id)[1] + GAP[1];
                lowest = lowest.max(free);
            }
        }
        let mut x = WIDE;
        for id in apart { x -= self.size(id)[0]; self.block_mut(id).unwrap().at = [x, lowest + 40.0]; x -= 30.0 }
    }

    /// The inputs that a box shows, and whether there is a line below them that opens it wide.
    pub fn rows(&self, b: &Block) -> (Vec<In>, bool) {
        let ins = b.ins();
        let wired = |i: &In| self.wire_to(b.id, &i.name).is_some();
        let hidden = ins.iter().any(|i| i.more && !wired(i));
        (ins.iter().filter(|i| match b.open { 0 => wired(i), 1 => !i.more || wired(i), _ => true }).cloned().collect(), b.open > 0 && hidden)
    }

    /// Boxes whose picture would say nothing more than their value does have none.
    pub fn has_picture(b: &Block) -> bool { b.open > 0 && !["result", "slider", "whole", "tint", "color", "note"].contains(&b.kind) }

    /// How high the part with the picture and the outputs is.
    pub fn top(&self, b: &Block) -> f32 {
        let outs = if b.kind().outs.is_empty() { 6.0 } else { b.kind().outs.len() as f32 * OUT + 8.0 };
        if Board::has_picture(b) { outs.max(b.pic() + 14.0) } else { outs }
    }

    pub fn size(&self, id: u32) -> [f32; 2] {
        let Some(b) = self.block(id) else { return [WIDE, 0.0] };
        if b.kind == "note" { return [b.wide(), if b.open == 0 { HEAD } else { HEAD + b.text_height() }] }
        let (rows, more) = self.rows(b);
        [b.wide(), HEAD + self.top(b) + (rows.len() + more as usize) as f32 * ROW + 8.0]
    }

    // --------------------------------------------------------- to code and back

    /// The boxes that are settings, and what each is called in the code.
    pub fn settings(&self) -> Vec<(u32, String)> {
        let mut taken: HashSet<String> = self.blocks.iter().map(Block::var).collect();
        self.blocks.iter().filter_map(|b| {
            let base = b.setting()?;
            let mut name = base.clone();
            let mut k = 2;
            while !taken.insert(name.clone()) { name = format!("{base}_{k}"); k += 1 }
            Some((b.id, name))
        }).collect()
    }

    pub fn write(&self, about: Option<&str>) -> Written {
        let mut w = Writer { board: self, code: vec![], shows: vec![], wrong: vec![] };
        let mut head: Vec<String> = vec![];
        let mut controls = Map::new();
        let mut names: HashMap<u32, String> = HashMap::new();
        for (id, name) in self.settings() {
            let b = self.block(id).unwrap();
            let about = quoted(&format!("{}.", b.text("name").trim().trim_end_matches('.')));
            match b.kind {
                "slider" => { let x = (b.number("value").clamp(0.0, 1.0) * 1000.0).round() / 1000.0; head.push(format!("dial {name} = {} {about}", short(x))); controls.insert(name.clone(), json!(x)); }
                "whole" => {
                    let (lo, hi) = (b.number("lo").round(), b.number("hi").round());
                    let (lo, hi) = (lo.min(hi), hi.max(lo));
                    let x = b.number("value").round().clamp(lo, hi);
                    head.push(format!("count {name} = {x} in {lo}..{hi} {about}"));
                    controls.insert(name.clone(), json!(x as i64));
                }
                _ => { let c = b.text("color"); head.push(format!("color {name} = {c} {about}")); controls.insert(name.clone(), json!(c)); }
            }
            names.insert(b.id, name);
        }
        for id in self.order() { w.block(self.block(id).unwrap(), &names) }
        let mut used: Vec<String> = vec![];
        for b in self.blocks.iter().filter(|b| b.kind == "library") { let t = b.title().to_lowercase(); if !used.contains(&t) { used.push(t) } }
        let about = about.map(str::to_string).unwrap_or_else(|| match used.len() {
            0 => "Made of boxes and wires.".into(),
            1 => format!("Made of boxes and wires, with {}.", used[0]),
            n => format!("Made of boxes and wires, with {} and {}.", used[..n - 1].join(", "), used[n - 1]),
        });
        let mut text = format!("about {}\ngroup \"Blueprint\"\n", quoted(&about));
        for h in &head { text += h; text.push('\n') }
        text.push('\n');
        let first = text.lines().count() + 1;
        let mut lines = vec![];
        for (k, (id, line)) in w.code.iter().enumerate() { lines.push((first + k, *id)); text += line; text.push('\n') }
        let board = json!({
            "v": 1, "code": mark_of(&text),
            "boxes": self.blocks.iter().map(|b| {
                let mut x = vec![json!(b.id), json!(b.kind), json!(b.at[0].round()), json!(b.at[1].round()), json!(b.open), json!(b.values)];
                if b.size != [0.0; 2] { x.push(json!(b.size.map(f32::round))) }
                x
            }).collect::<Vec<_>>(),
            "wires": self.wires.iter().map(|w| json!([w.from.0, w.from.1, w.to.0, w.to.1])).collect::<Vec<_>>(),
        });
        Written { source: format!("{text}{MARK}{board}\n"), lines, shows: w.shows, controls, wrong: w.wrong }
    }

    fn from_json(v: &Value) -> Option<Board> {
        let mut b = Board::default();
        for x in v.get("boxes")?.as_array()? {
            let kind = kind(x.get(1)?.as_str()?)?.name;
            b.blocks.push(Block { id: x.get(0)?.as_u64()? as u32, kind, at: [x.get(2)?.as_f64()? as f32, x.get(3)?.as_f64()? as f32], open: x.get(4)?.as_u64()?.min(2) as u8, values: x.get(5)?.as_object()?.clone(),
                size: [0, 1].map(|k| x.get(6).and_then(|s| s.get(k)).and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, WIDEST as f64) as f32) });
        }
        let ids: HashSet<u32> = b.blocks.iter().map(|b| b.id).collect();
        if ids.len() != b.blocks.len() || b.blocks.iter().filter(|b| b.kind == "result").count() != 1 { return None }
        for x in v.get("wires")?.as_array()? {
            let w = Wire { from: (x.get(0)?.as_u64()? as u32, x.get(1)?.as_str()?.into()), to: (x.get(2)?.as_u64()? as u32, x.get(3)?.as_str()?.into()) };
            if ids.contains(&w.from.0) && ids.contains(&w.to.0) { b.wires.push(w) }
        }
        b.check();
        Some(b)
    }

    /// The board behind a material. The second part says whether the code above it was changed by hand since.
    pub fn read(source: &str) -> Option<(Board, bool)> {
        let text = text_of(source);
        let v: Value = serde_json::from_str(source[text.len()..].strip_prefix(MARK)?.trim()).ok()?;
        Some((Board::from_json(&v)?, v.get("code").and_then(Value::as_str) != Some(&mark_of(text))))
    }

    /// For the clipboard.
    pub fn copy(&self, ids: &HashSet<u32>) -> String {
        let b = Board { blocks: self.blocks.iter().filter(|b| ids.contains(&b.id) || b.kind == "result").cloned().collect(), wires: self.wires.iter().filter(|w| ids.contains(&w.from.0) && ids.contains(&w.to.0)).cloned().collect() };
        b.write(None).source.lines().last().unwrap_or_default().to_string()
    }

    pub fn from_copy(text: &str) -> Option<Board> { Board::from_json(&serde_json::from_str(text.trim().strip_prefix(MARK)?).ok()?) }

    /// The boxes behind a mistake in the code, and what to say about it.
    pub fn explain(&self, w: &Written, f: &Fault) -> Option<(u32, String)> {
        let id = w.lines.iter().find(|l| l.0 == f.line)?.1;
        let text = if f.text.contains("must be the same for the whole tile") { "One of its settings needs a single number here, not a picture. Use a Slider box.".to_string() }
            else if f.text.contains("uses itself") { "A texture cannot be a part of itself.".into() }
            else { let mut c = f.text.chars(); c.next().map(|x| x.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() };
        Some((id, text))
    }
}

/// Sizes of a box, shared by the window and `tidy`.
pub const WIDE: f32 = 232.0;
pub const NARROWEST: f32 = 190.0;
pub const WIDEST: f32 = 900.0;

pub const HEAD: f32 = 30.0;
pub const ROW: f32 = 27.0;
pub const OUT: f32 = 22.0;
pub const PIC: f32 = 92.0;

// ----------------------------------------------------------------- box to code

struct Writer<'a> { board: &'a Board, code: Vec<(u32, String)>, shows: Vec<(u32, Show)>, wrong: Vec<(u32, String)> }

impl Writer<'_> {
    /// How the code calls what an output gives.
    fn gives(&self, id: u32, out: &str, names: &HashMap<u32, String>) -> String {
        let b = self.board.block(id).unwrap();
        let var = b.var();
        if let Some(n) = names.get(&id) { return if b.kind == "slider" { var } else { n.clone() } }
        let single = b.kind().outs.len() == 1;
        if single { return var }
        if b.kind().outs[0].name == "surface" {
            return match out { "surface" => var, "height" => format!("{var}.height / {HIGH}"), "cover" => format!("{var}_cover"), o => format!("{var}.{o}") };
        }
        format!("{var}_{out}")
    }

    /// What an input gets: the wire, else the value on the box, else nothing.
    fn get(&self, b: &Block, i: &In, names: &HashMap<u32, String>) -> Option<String> {
        if let Some(w) = self.board.wire_to(b.id, &i.name) {
            let give = self.board.gives(w.from.0, &w.from.1)?;
            let x = self.gives(w.from.0, &w.from.1, names);
            return Some(match (give, i.kind?) {
                (Type::Color, Type::Grey) => format!("grey({x})"),
                (Type::Surface, Type::Grey) => format!("grey({x}.color)"),
                (Type::Surface, Type::Color | Type::Any) => format!("{x}.color"),
                (Type::Color, Type::Surface) => format!("surface({x})"),
                _ if x.contains(" / ") => format!("({x})"),
                _ => x,
            });
        }
        match &i.edit {
            Edit::Nothing => None,
            Edit::Bar { step, .. } => { let x = b.number(&i.name); Some(short(if *step > 0.0 { x.round() } else { x })) }
            Edit::Color { or } => { let c = b.text(&i.name); Some(if crate::lang::hex(&c).is_some() { c } else { or.to_string() }) }
            Edit::Choice { .. } | Edit::Text { .. } | Edit::File | Edit::Strokes | Edit::Stamps => Some(quoted(&b.text(&i.name))),
        }
    }

    /// The code of a texture from the library. `other` is 0, or the number of another one of the same kind.
    fn library(&self, b: &Block, other: usize, names: &HashMap<u32, String>) -> String {
        let material = b.values.get("material").and_then(Value::as_str).unwrap_or_default();
        let Some(Ok(m)) = b.material() else { return "surface(#b04a4a)".into() };
        if self.wrong.iter().any(|w| w.0 == b.id) { return "surface(#b04a4a)".into() }
        let own = |n: &str| m.control(n).is_some();
        let ins = b.ins();
        let v = |n: &str| ins.iter().find(|i| i.name == n).and_then(|i| self.get(b, i, names)).unwrap_or_else(|| "0.5".into());
        let mut args = vec![quoted(material)];
        for (key, ..) in &m.program.controls {
            if self.board.wire_to(b.id, key).is_some() || b.values.contains_key(key) { args.push(format!("{key} = {}", v(key))) }
        }
        let seed = b.number("seed").round() + 100.0 * other as f64;
        if !own("seed") && seed > 1.0 { args.push(format!("seed = {seed}")) }
        let mut s = format!("material({})", args.join(", "));
        if !own("times") && v("times") != "1" { s = format!("repeat({s}, {})", v("times")) }
        if !own("place") && let Some(w) = self.board.wire_to(b.id, "place") { let p = self.gives(w.from.0, &w.from.1, names); s = format!("at({s}, {p}_x, {p}_y)") }
        s
    }

    fn block(&mut self, b: &Block, names: &HashMap<u32, String>) {
        let var = b.var();
        let ins = b.ins();
        let all: HashMap<String, String> = ins.iter().filter_map(|i| Some((i.name.to_string(), self.get(b, i, names)?))).collect();
        let has = |n: &str| all.contains_key(n);
        // What is still missing gets a value that shows something, so that the picture never stops.
        let v = |n: &str| all.get(n).cloned().unwrap_or_else(|| match ins.iter().find(|i| i.name == n).and_then(|i| i.kind) { Some(Type::Surface) => "surface(#8f8b86)".into(), Some(Type::Pieces) => "0".into(), _ => "0.5".into() });
        let choice = |n: &str| b.text(n);
        let n = |n: &str| b.number(n);
        let salt = b.values.get("seed").and_then(Value::as_f64).filter(|x| *x > 1.0).map_or(String::new(), |x| format!("~{x}"));
        let tag = |extra: &str| quoted(&format!("{var}{extra}{salt}"));
        // Where a pattern lies.
        let at = if let Some(w) = self.board.wire_to(b.id, "place") { let p = self.gives(w.from.0, &w.from.1, names); Some((format!("{p}_x"), format!("{p}_y"))) } else { None };
        let uv = at.as_ref().map_or(String::new(), |(x, y)| format!(", u = {x}, v = {y}"));
        let (u0, v0) = at.clone().unwrap_or(("u".into(), "v".into()));
        let mut code: Vec<String> = vec![];
        let mut say = |s: String| code.push(s);
        let mut show = None;
        match b.kind {
            "result" => {
                let mut s = if has("surface") { v("surface") } else { String::new() };
                let mut parts = vec![];
                for (from, to) in [("color", "color"), ("rough", "rough"), ("metal", "metal"), ("glow", "glow"), ("solid", "alpha")] { if has(from) { parts.push(format!("{to} = {}", v(from))) } }
                if has("height") { parts.push(format!("height = {} * {HIGH} * {}", v("height"), v("depth"))) }
                if s.is_empty() { if !has("color") { parts.insert(0, "color = #9a9793".into()) } s = format!("surface({})", parts.join(", ")) }
                else if !parts.is_empty() { s = format!("change({s}, {})", parts.join(", ")) }
                say(format!("out surface = {s}"));
            }
            "library" => {
                if let Some(Err(e)) = b.material() { self.wrong.push((b.id, e)) }
                if let Some(Ok(m)) = b.material() && m.program.controls.iter().any(|(k, c, ..)| *c == Control::Picture && b.text(k).is_empty()) { self.wrong.push((b.id, "Choose a picture first.".into())) }
                let s = self.library(b, 0, names);
                say(format!("{var} = {s}"));
                show = Some(Show::Surface(var.clone()));
            }
            "surface" => {
                let mut s = format!("color = {}, rough = {}, metal = {}", v("color"), v("rough"), v("metal"));
                if has("height") { s += &format!(", height = {} * {HIGH} * {}", v("height"), v("depth")) }
                if has("glow") { s += &format!(", glow = {}", v("glow")) }
                if has("solid") { s += &format!(", alpha = {}", v("solid")) }
                say(format!("{var} = surface({s})"));
                show = Some(Show::Surface(var.clone()));
            }
            "layer" => {
                if !has("over") && has("under") { say(format!("{var} = {}", v("under"))) }
                else if !has("under") && has("over") { say(format!("{var} = {}", v("over"))) }
                else { say(format!("{var} = blend({}, {}, {}, follow = {})", v("under"), v("over"), v("mask"), v("follow"))) }
                show = Some(Show::Surface(var.clone()));
            }
            "stick" => {
                let stamps = match crate::stamps::read(&b.text("places")) { Ok(s) => s, Err(e) => { self.wrong.push((b.id, format!("The {e}."))); vec![] } };
                // Others of the same kind come from other seeds.
                let maker = self.board.wire_to(b.id, "sticker").and_then(|w| self.board.block(w.from.0)).filter(|m| m.kind == "library" && matches!(m.material(), Some(Ok(_))) && !self.wrong.iter().any(|w| w.0 == m.id)).cloned();
                let kinds = if maker.is_some() { (n("kinds").round() as usize).clamp(1, 4).min(stamps.len()) } else { 1 };
                if let Some(m) = &maker { for k in 1..kinds { say(format!("{var}_{} = {}", k + 1, self.library(m, k, names))) } }
                say(format!("{var} = {}", v("under")));
                if has("sticker") { for (i, s) in stamps.iter().enumerate() {
                    let which = match i % kinds { 0 => v("sticker"), k => format!("{var}_{}", k + 1) };
                    say(format!("{var} = stick({var}, {which}, {}, {}, size = {}, turn = {})", short(s.x as f64), short(s.y as f64), short(s.size as f64), short(s.turn as f64)));
                } }
                show = Some(Show::Surface(var.clone()));
            }
            "scatter" => {
                let shape = choice("shape");
                let thick = match shape.as_str() { "blade" => 0.12, "stick" | "strand" => 0.05, _ => 0.5 };
                let crease = match shape.as_str() { "stick" | "strand" => 1.0, "oak" | "maple" | "dry" => 0.5, _ => 0.25 };
                say(format!("{var}_g = {}", v("surface")));
                say(format!("{var}_w = clamp({})", v("where")));
                say(format!("{var}_h = blur({var}_g.height, 0.004)"));
                say(format!("scatter {var}_s ({}, tag = {}) {{", v("across"), tag("")));
                say(format!("  keep = rnd() < at({var}_w)"));
                say(format!("  shape = {}", quoted(&shape)));
                say(format!("  angle = PI / 2 + (rnd() - 0.5) * TAU * (1 - {})", v("tidy")));
                say(format!("  length = {} * rnd(0.7, 1.15)", v("length")));
                say(format!("  width = length * {} * {thick}", v("width")));
                say("  bend = gauss(0.15)".into());
                say(format!("  rise = {} * 1.4 + rnd(0, 0.12)", v("lift")));
                say(format!("  droop = {} * 1.2", v("lift")));
                say(format!("  z = at({var}_h) + rnd(0, 0.006)"));
                say(format!("  crease = {crease}"));
                say(format!("  rough = {}", v("rough")));
                // The color is read where the piece stands, so that a picture can paint them.
                say(format!("  color = tint(at({}), 1 + gauss(0.45) * {}, gauss(0.3) * {})", v("color"), v("vary"), v("vary")));
                say("}".into());
                say(format!("{var}_p = draw({var}_s, {var}_g.height)"));
                say(format!("{var} = blend({var}_g, {var}_p, {var}_p.cover)"));
                say(format!("{var}_cover = {var}_p.cover"));
                show = Some(Show::Surface(var.clone()));
            }
            "bumps" => {
                say(format!("{var}_g = {}", v("surface")));
                say(if has("height") { format!("{var} = change({var}_g, height = {var}_g.height + {} * {HIGH} * {})", v("height"), v("depth")) } else { format!("{var} = {var}_g") });
                show = Some(Show::Surface(var.clone()));
            }
            "dirt" => {
                say(format!("{var}_g = {}", v("surface")));
                say(format!("{var}_n = noise({}, 7, octaves = 6, gain = 0.6)", tag("")));
                say(format!("{var}_m = cover(0.55 * {var}_n - 0.7 * worn({var}_g.height, 0.012) - 0.4 * worn({var}_g.height, 0.003), {}, 0.45) * {}", v("amount"), v("strength")));
                say(format!("{var} = change({var}_g, color = mix({var}_g.color, {} * (1 + 0.25 * {var}_n), {var}_m), rough = mix({var}_g.rough, 0.92, {var}_m), metal = {var}_g.metal * (1 - {var}_m))", v("color")));
                show = Some(Show::Surface(var.clone()));
            }
            "wear" => {
                say(format!("{var}_g = {}", v("surface")));
                say(format!("{var}_n = noise({}, 9, octaves = 6, gain = 0.65)", tag("")));
                say(format!("{var}_m = cover(0.5 * {var}_n + worn({var}_g.height, 0.006) + 0.5 * worn({var}_g.height, 0.0025), {}, 0.12)", v("amount")));
                say(format!("{var} = change({var}_g, color = mix({var}_g.color, {} * (1 + 0.12 * {var}_n), {var}_m), rough = mix({var}_g.rough, {} + 0.1 * {var}_n, {var}_m), metal = mix({var}_g.metal, {}, {var}_m), height = {var}_g.height - 0.0008 * {var}_m)", v("color"), v("rough"), v("metal")));
                show = Some(Show::Surface(var.clone()));
            }
            "wet" => {
                say(format!("{var}_g = {}", v("surface")));
                say(format!("{var}_f = blur({var}_g.height, 0.02) + 0.35 * ({var}_g.height - blur({var}_g.height, 0.02))"));
                say(format!("{var}_m = cover(-{var}_f, {}, 0.0025)", v("amount")));
                say(format!("{var}_l = highest({var}_m > 0.5 ? {var}_f : lowest({var}_f))")); // the level of the water
                say(format!("{var}_e = clamp({var}_l - {var}_f, 0) / (highest({var}_f) - lowest({var}_f) + 0.000001)"));
                say(format!("{var}_c = {var}_g.color * (1 - 0.5 * {} * (1 - {var}_g.metal))", v("damp")));
                say(format!("{var} = change({var}_g, color = mix({var}_c, {}, {var}_m * (1 - exp(-4 * {var}_e))), rough = mix({var}_g.rough * (1 - 0.45 * {}), 0.05, {var}_m), height = mix({var}_g.height, max({var}_l, {var}_g.height * 0.15 + {var}_l * 0.85), {var}_m))", v("color"), v("damp")));
                show = Some(Show::Surface(var.clone()));
            }
            "grade" => {
                say(format!("{var}_g = {}", v("surface")));
                say(format!("{var} = change({var}_g, color = saturate(hue({var}_g.color, {}), {}) * {}, rough = clamp({var}_g.rough - 0.6 * {}))", v("hue"), v("strength"), v("light"), v("gloss")));
                show = Some(Show::Surface(var.clone()));
            }
            "noise" => {
                let down = if v("stretch") == "1" { String::new() } else { format!(", max(1, round({} * {}))", v("across"), v("stretch")) };
                say(format!("{var} = clamp(0.5 + 0.4 * {} * noise({}, {}{down}, octaves = {}, gain = {}{uv}))", v("contrast"), tag(""), v("across"), v("detail"), v("gain")));
                show = Some(Show::Grey(var.clone()));
            }
            "veins" => { say(format!("{var} = clamp(1.4 * ridges({}, {}, octaves = {}, sharp = {}{uv}))", tag(""), v("across"), v("detail"), v("thin"))); show = Some(Show::Grey(var.clone())); }
            "cells" => {
                say(format!("{var}_c = cells({}, {}, jitter = {}{uv})", tag(""), v("across"), v("jitter")));
                say(format!("{var}_edge = clamp(2.2 * {var}_c.edge)"));
                say(format!("{var}_round = sqrt(clamp(1 - 1.5 * {var}_c.near ^ 2))"));
                say(format!("{var}_pieces = {var}_c.id"));
                show = Some(Show::Grey(format!("{var}_edge")));
            }
            "tiles" => {
                let even = format!("2 * max(1, round({} / 2))", v("down"));
                let t = match choice("shape").as_str() {
                    "bricks" => format!("bricks({}, {even}{uv})", v("across")),
                    "hexagons" => format!("hexes({}{uv})", v("across")),
                    "herringbone" => format!("herringbone(max(1, round({} / 3)){uv})", v("across")),
                    "roof tiles" => format!("scales({}, {even}{uv})", v("across")),
                    _ => format!("tiles({}, {}{uv})", v("across"), v("down")),
                };
                say(format!("{var}_t = {t}"));
                if choice("shape") == "roof tiles" {
                    say(format!("{var}_face = smooth(0, max({}, pixel), {var}_t.d)", v("joint")));
                    say(format!("{var}_round = (0.25 + 0.75 * {var}_t.y) * (0.6 + 0.4 * smooth(0, {} + pixel, {var}_t.d))", v("round")));
                    say(format!("{var}_down = {var}_t.y"));
                } else {
                    say(format!("{var}_d = {var}_t.d - 0.5 * {}", v("joint")));
                    say(format!("{var}_face = smooth(-0.7 * pixel, 0.7 * pixel, {var}_d)"));
                    say(format!("{var}_round = sqrt(clamp(1 - (1 - clamp({var}_d / ({} + pixel))) ^ 2))", v("round")));
                    say(format!("{var}_down = clamp({var}_t.y / {var}_t.h + 0.5)"));
                }
                say(format!("{var}_along = clamp({var}_t.x / {var}_t.w + 0.5)"));
                say(format!("{var}_pieces = {var}_t.id"));
                show = Some(Show::Grey(format!("{var}_round")));
            }
            "stones" => {
                say(format!("{var}_p = pebbles({}, {}, {}, {} * 0.9 + 0.05, 0)", tag(""), v("across"), v("share"), v("size")));
                say(format!("{var}_height = clamp({var}_p.x / (highest({var}_p.x) + 0.000001))"));
                say(format!("{var}_mask = {var}_p.y"));
                say(format!("{var}_pieces = {var}_p.id"));
                show = Some(Show::Grey(format!("{var}_height")));
            }
            "cracks" => { say(format!("{var} = cracks({}, {}, width = {}, amount = {})", tag(""), v("across"), v("width"), v("amount"))); show = Some(Show::Grey(var.clone())); }
            "scratches" => {
                say(format!("{var} = strokes({}, {}, {}, {}, angle = {} * PI / 180, spread = PI * {}, curve = {})", tag(""), v("count"), v("length"), v("width"), v("angle"), v("spread"), v("curve")));
                show = Some(Show::Grey(var.clone()));
            }
            "maze" => { say(format!("{var} = clamp(0.5 + 0.5 * maze({}, {}))", tag(""), v("across"))); show = Some(Show::Grey(var.clone())); }
            "stripes" => {
                say(format!("{var}_p = frac({u0} * {} + {v0} * {})", v("across"), v("down")));
                let share = v("share");
                say(match choice("shape").as_str() {
                    // The soft step is as wide as a pixel, so that edges stay clean at every size.
                    "stripe" => format!("{var} = smooth(-1.5, 1.5, (0.5 * {share} - abs({var}_p - 0.5)) / (pixel * max(1, {} + {})))", v("across"), v("down")),
                    "fold" => format!("{var} = min({var}_p / max({share}, 0.001), (1 - {var}_p) / max(1 - {share}, 0.001))"),
                    "step" => format!("{var} = {var}_p"),
                    _ => format!("{var} = (0.5 - 0.5 * cos(TAU * {var}_p)) ^ (2 ^ (2 - 4 * {share}))"),
                });
                show = Some(Show::Grey(var.clone()));
            }
            "dots" => {
                say(if choice("rows") == "shifted" { format!("{var}_t = bricks({0}, 2 * max(1, round({0} / 2)){uv})", v("across")) } else { format!("{var}_t = tiles({}{uv})", v("across")) });
                let (x, y) = (format!("abs({var}_t.x / {var}_t.w) * 2"), format!("abs({var}_t.y / {var}_t.h) * 2"));
                let size = v("size");
                say(match choice("shape").as_str() {
                    "square" => format!("{var}_r = {size} - max({x}, {y})"),
                    "diamond" => format!("{var}_r = {size} - ({x} + {y})"),
                    "ring" => format!("{var}_r = 0.18 * {size} - abs(0.82 * {size} - hypot({x}, {y}))"),
                    _ => format!("{var}_r = {size} - hypot({x}, {y})"),
                });
                say(format!("{var}_value = smooth(-pixel * {0}, pixel * {0} + 0.8 * {1}, {var}_r)", v("across"), v("soft")));
                say(format!("{var}_pieces = {var}_t.id"));
                show = Some(Show::Grey(format!("{var}_value")));
            }
            "picture" => {
                let file = choice("file");
                if file.is_empty() || !std::path::Path::new(&file).is_file() {
                    self.wrong.push((b.id, if file.is_empty() { "Choose a picture first.".into() } else { format!("There is no picture at {file} any more.") }));
                    say(format!("{var} = #9a9793"));
                } else { say(format!("{var} = photo({}, {}, {})", quoted(&file), v("zoom"), v("even"))) }
                show = Some(Show::Color(var.clone()));
            }
            "cover" => { say(format!("{var} = cover({}, {}, 0.002 + 0.5 * {} ^ 1.5)", v("x"), v("amount"), v("soft"))); show = Some(Show::Grey(var.clone())); }
            "edges" => {
                say(format!("{var}_w = worn({}, {})", v("height"), v("width")));
                say(format!("{var}_edges = clamp({var}_w)"));
                say(format!("{var}_hollows = clamp(-{var}_w)"));
                show = Some(Show::Grey(format!("{var}_edges")));
            }
            "levels" => { say(format!("{var} = smooth({}, {} + 0.0001, {})", v("lo"), v("hi"), v("x"))); show = Some(Show::Grey(var.clone())); }
            "pick" => { say(format!("{var} = per({}, {}) < {}", v("pieces"), tag(""), v("amount"))); show = Some(Show::Grey(var.clone())); }
            "random" => { say(format!("{var} = mix({}, {}, per({}, {}))", v("lo"), v("hi"), v("pieces"), tag(""))); show = Some(Show::Grey(var.clone())); }
            "paint" => {
                say(format!("{var}_p = by_hand({})", v("strokes")));
                if v("ragged") == "0" { say(format!("{var} = {var}_p")) } else {
                    say(format!("{var}_x, {var}_y = warp({}, {}, 0.05 * {} / sqrt({}), octaves = 5)", tag(""), v("fine"), v("ragged"), v("fine")));
                    say(format!("{var}_q = at({var}_p, {var}_x, {var}_y)"));
                    say(format!("{var}_n = noise({}, round({} * 1.7), octaves = 6, gain = 0.6)", tag("_n"), v("fine")));
                    say(format!("{var} = clamp({var}_q + 6 * {} * {var}_n * {var}_q * (1 - {var}_q))", v("ragged")));
                }
                show = Some(Show::Grey(var.clone()));
            }
            "drip" => { say(format!("{var} = clamp(1.6 * drip({}, {}))", v("x"), v("length"))); show = Some(Show::Grey(var.clone())); }
            "mix" => { say(format!("{var} = mix({}, {}, clamp({}))", v("a"), v("b"), v("t"))); show = Some(Show::Grey(var.clone())); }
            "math" => {
                let (a, c) = (v("a"), v("b"));
                say(format!("{var} = {}", match choice("how").as_str() {
                    "add" => format!("{a} + {c}"), "subtract" => format!("{a} - {c}"), "lowest" => format!("min({a}, {c})"), "highest" => format!("max({a}, {c})"),
                    "difference" => format!("abs({a} - {c})"), "power" => format!("max({a}, 0) ^ (4 * {c})"), "divide" => format!("{a} / max({c}, 0.001)"), _ => format!("{a} * {c}"),
                }));
                show = Some(if self.board.gives(b.id, "value") == Some(Type::Color) { Show::Color(var.clone()) } else { Show::Grey(var.clone()) });
            }
            "invert" => { say(format!("{var} = 1 - {}", v("x"))); show = Some(if self.board.gives(b.id, "value") == Some(Type::Color) { Show::Color(var.clone()) } else { Show::Grey(var.clone()) }); }
            "range" => { say(format!("{var} = mix({}, {}, {})", v("lo"), v("hi"), v("x"))); show = Some(Show::Grey(var.clone())); }
            "blur" => { say(format!("{var} = blur({}, {})", v("x"), v("radius"))); show = Some(if self.board.gives(b.id, "value") == Some(Type::Color) { Show::Color(var.clone()) } else { Show::Grey(var.clone()) }); }
            "color" => { say(format!("{var} = {}", v("color"))); show = Some(Show::Color(var.clone())); }
            "ramp" => {
                let (a, c) = (n("p2").clamp(0.01, 0.98), n("p3").clamp(0.02, 0.99));
                let (a, c) = if a < c { (a, c) } else { (a, (a + 0.01).min(0.995)) };
                // Places on a ramp are fixed, so sliders cannot move them.
                say(format!("{var} = ramp({}, 0, {}, {}, {}, {}, {}, 1, {})", v("t"), v("c1"), short(a), v("c2"), short(c), v("c3"), v("c4")));
                show = Some(Show::Color(var.clone()));
            }
            "blend" => { say(format!("{var} = mix({}, {}, clamp({}))", v("a"), v("b"), v("t"))); show = Some(Show::Color(var.clone())); }
            "shade" => {
                say(format!("{var}_s = 2 * ({} - 0.5) * {}", v("light"), v("strength")));
                say(format!("{var} = tint({}, max(1 + {var}_s, 0), 0.6 * {var}_s * {})", v("color"), v("warm")));
                show = Some(Show::Color(var.clone()));
            }
            "hue" => { say(format!("{var} = saturate(hue({}, {}), {}) * {}", v("color"), v("hue"), v("strength"), v("light"))); show = Some(Show::Color(var.clone())); }
            "bend" => { say(format!("{var}_x, {var}_y = warp({}, {}, {}, octaves = {}{uv})", tag(""), v("across"), v("amount"), v("detail"))); show = Some(Show::Place(var.clone())); }
            "move" => {
                say(format!("{var}_a = {}({u0} * {} - {})", if choice("mirror") == "yes" { "-" } else { "" }, v("times"), v("right")));
                say(format!("{var}_b = {v0} * {} - {}", v("times"), v("down")));
                let (x, y) = match choice("turn").as_str() { "a quarter" => (format!("{var}_b"), format!("-{var}_a")), "upside down" => (format!("-{var}_a"), format!("-{var}_b")), "three quarters" => (format!("-{var}_b"), format!("{var}_a")), _ => (format!("{var}_a"), format!("{var}_b")) };
                say(format!("{var}_x = {x}"));
                say(format!("{var}_y = {y}"));
                show = Some(Show::Place(var.clone()));
            }
            "look" => {
                say(match &at { Some((x, y)) => format!("{var} = at({}, {x}, {y})", v("x")), None => format!("{var} = {}", v("x")) });
                show = Some(match self.board.gives(b.id, "value") { Some(Type::Surface) => Show::Surface(var.clone()), Some(Type::Color) => Show::Color(var.clone()), _ => Show::Grey(var.clone()) });
            }
            "slider" => { let (lo, hi) = (n("lo"), n("hi")); let name = &names[&b.id]; say(if (lo, hi) == (0.0, 1.0) { format!("{var} = {name}") } else { format!("{var} = {} + {} * {name}", short(lo), short(hi - lo)) }) }
            "tint" => show = Some(Show::Color(names[&b.id].clone())),
            _ => {}
        }
        self.code.extend(code.into_iter().map(|c| (b.id, c)));
        if let Some(s) = show { self.shows.push((b.id, s)) }
    }
}

// ------------------------------------------------------------ pictures of boxes

/// What a box gives as a small picture, and its average color.
pub struct Picture { pub id: u32, pub side: usize, pub pixels: Vec<[u8; 3]>, pub average: [u8; 3],
    /// Where it is solid, if it is see-through somewhere.
    pub solid: Option<Vec<u8>> }

impl Show {
    fn names(&self) -> Vec<String> {
        match self {
            Show::Grey(n) | Show::Color(n) => vec![n.clone()],
            Show::Surface(n) => vec![format!("{n}.color"), format!("{n}.height"), format!("{n}.alpha")],
            Show::Place(n) => vec![format!("{n}_x"), format!("{n}_y")],
        }
    }
}

/// A picture of every box of a board.
pub fn pictures(m: &Material, controls: &Values, seed: u32, shows: &[(u32, Show)], n: usize, live: crate::graph::Live) -> Result<Vec<Picture>, crate::run::Oops> {
    let names: Vec<String> = shows.iter().flat_map(|s| s.1.names()).collect();
    let mut fields = m.look_inside(controls, n, seed, &names, live)?.into_iter();
    let srgb = |x: f32| (crate::graph::to_srgb(x.clamp(0.0, 1.0)) * 255.0).round() as u8;
    Ok(shows.iter().map(|(id, show)| {
        let list: Vec<Vec<Vec<f32>>> = fields.by_ref().take(show.names().len()).collect();
        let tone = |i: usize| -> [f32; 3] { std::array::from_fn(|k| { let f = &list[0][k.min(list[0].len() - 1)]; f[i] }) };
        let pixels: Vec<[u8; 3]> = match show {
            Show::Color(_) => (0..n * n).map(|i| tone(i).map(srgb)).collect(),
            Show::Grey(_) if list[0].len() == 1 => {
                // As it is if it runs from 0 to 1, else from its lowest to its highest.
                let (lo, hi) = list[0][0].iter().filter(|x| x.is_finite()).fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
                let (lo, wide) = if lo >= -0.001 && hi <= 1.001 { (0.0, 1.0) } else { (lo, (hi - lo).max(1e-6)) };
                list[0][0].iter().map(|x| [(((x - lo) / wide).clamp(0.0, 1.0) * 255.0) as u8; 3]).collect()
            }
            Show::Grey(_) => (0..n * n).map(|i| tone(i).map(srgb)).collect(),
            Show::Surface(_) => {
                let h = &list[1][0];
                (0..n * n).map(|i| {
                    let (x, y) = (i % n, i / n);
                    let dx = h[y * n + (x + 1) % n] - h[y * n + (x + n - 1) % n];
                    let dy = h[(y + 1) % n * n + x] - h[(y + n - 1) % n * n + x];
                    let (sx, sy) = (dx * n as f32 * 0.5, dy * n as f32 * 0.5);
                    let len = (sx * sx + sy * sy + 1.0).sqrt();
                    let light = ((0.45 * sx + 0.55 * sy + 0.7) / len).max(0.0) * 1.15 + 0.2; // from above left
                    tone(i).map(|c| srgb(c * light))
                }).collect()
            }
            Show::Place(_) => (0..n * n).map(|i| {
                let (x, y) = (list[0][0][i] * 8.0, list[1][0][i] * 8.0);
                let line = |t: f32| { let d = (t - t.round()).abs(); d < 0.07 };
                if line(x) || line(y) { [40; 3] } else if (x.floor() + y.floor()).rem_euclid(2.0) < 1.0 { [205; 3] } else { [170; 3] }
            }).collect(),
        };
        let solid = if let Show::Surface(_) = show { Some(list[2][0].iter().map(|a| (a.clamp(0.0, 1.0) * 255.0).round() as u8).collect::<Vec<u8>>()).filter(|a| a.iter().any(|a| *a < 255)) } else { None };
        let weight = |i: usize| solid.as_ref().map_or(255, |a| a[i] as u64);
        let sum = pixels.iter().enumerate().fold([0u64; 3], |s, (i, p)| [0, 1, 2].map(|k| s[k] + p[k] as u64 * weight(i)));
        let all = (0..pixels.len()).map(weight).sum::<u64>().max(1);
        Picture { id: *id, side: n, average: sum.map(|s| (s / all) as u8), pixels, solid }
    }).collect())
}

// ------------------------------------------------------------------- examples

/// Boards to start from: name, what it is, how it is made.
pub fn starters() -> Vec<(&'static str, &'static str, Board)> {
    struct Make(Board);
    impl Make {
        fn new() -> Make { Make(Board::empty()) }
        fn add(&mut self, kind: &'static str, values: &[(&str, Value)]) -> u32 { let id = self.0.add(kind, [0.0, 0.0]); for (k, v) in values { self.0.block_mut(id).unwrap().set(k, v.clone()) } id }
        fn texture(&mut self, name: &str, values: Value) -> u32 { self.0.add_texture(name, values.as_object().unwrap(), [0.0, 0.0]) }
        fn wire(&mut self, from: (u32, &str), to: (u32, &str)) { self.0.connect(from, to).unwrap_or_else(|e| panic!("{from:?} to {to:?}: {e}")) }
        fn done(mut self) -> Board { self.0.tidy(); self.0 }
    }
    const END: u32 = 1;
    let mut all = vec![];

    let mut m = Make::new();
    let (stone, moss) = (m.texture("cobblestone", json!({})), m.texture("moss", json!({})));
    let amount = m.add("slider", &[("name", json!("Moss")), ("value", json!(0.45))]);
    let clouds = m.add("noise", &[("across", json!(4))]);
    let edges = m.add("edges", &[("width", json!(0.012))]);
    let sum = m.add("math", &[("how", json!("add"))]);
    let mask = m.add("cover", &[("soft", json!(0.2))]);
    let layer = m.add("layer", &[]);
    m.wire((stone, "height"), (edges, "height")); m.wire((clouds, "value"), (sum, "a")); m.wire((edges, "hollows"), (sum, "b"));
    m.wire((sum, "value"), (mask, "x")); m.wire((amount, "value"), (mask, "amount"));
    m.wire((stone, "surface"), (layer, "under")); m.wire((moss, "surface"), (layer, "over")); m.wire((mask, "value"), (layer, "mask"));
    m.wire((layer, "surface"), (END, "surface"));
    all.push(("Moss on stones", "Two library textures, one growing on the other", m.done()));

    let mut m = Make::new();
    let (floor, moss) = (m.texture("cobblestone", json!({})), m.texture("moss", json!({})));
    let paint = m.add("paint", &[("strokes", json!("85 70 100: 120 130, 260 230, 430 270, 640 200, 850 260, 1080 180; 60 60 100: 300 780, 420 690, 590 720, 640 830; 40 50 100: 820 620, 900 700"))]);
    let layer = m.add("layer", &[]);
    m.wire((floor, "surface"), (layer, "under")); m.wire((moss, "surface"), (layer, "over")); m.wire((paint, "value"), (layer, "mask")); m.wire((layer, "surface"), (END, "surface"));
    all.push(("Painted by hand", "Moss that you paint on with a brush", m.done()));

    let mut m = Make::new();
    let (wall, hole, crack) = (m.texture("concrete", json!({"stains": 0.7, "cracks": 0})), m.texture("bullet_hole", json!({})), m.texture("crack", json!({"form": "forked", "open": 0.6})));
    let split = m.add("stick", &[("places", json!("400 610 800 12")), ("kinds", json!(1))]);
    let shots = m.add("stick", &[("places", json!("230 230 340 0; 440 350 270 80; 640 240 350 200; 830 390 250 310; 730 740 300 140; 190 830 240 40"))]);
    m.wire((wall, "surface"), (split, "under")); m.wire((crack, "surface"), (split, "sticker")); m.wire((split, "surface"), (shots, "under")); m.wire((hole, "surface"), (shots, "sticker")); m.wire((shots, "surface"), (END, "surface"));
    all.push(("Bullet holes", "A wall with a crack and bullet holes, stuck on where you click", m.done()));

    let mut m = Make::new();
    let tiles = m.add("tiles", &[("shape", json!("bricks")), ("across", json!(5)), ("down", json!(12)), ("joint", json!(0.009)), ("round", json!(0.01))]);
    let bend = m.add("bend", &[("across", json!(30)), ("amount", json!(0.0012))]);
    let color = m.add("tint", &[("name", json!("Bricks")), ("color", json!("#8a4a38"))]);
    let random = m.add("random", &[]);
    let shade = m.add("shade", &[("strength", json!(0.35)), ("warm", json!(0.3))]);
    let joint = m.add("blend", &[("a", json!("#a39c8e"))]);
    let grain = m.add("noise", &[("across", json!(60)), ("detail", json!(4)), ("gain", json!(0.7))]);
    let brick = m.add("surface", &[("rough", json!(0.85)), ("depth", json!(0.25))]);
    let bumps = m.add("bumps", &[("depth", json!(0.05))]);
    let dirt = m.add("dirt", &[("amount", json!(0.3))]);
    m.wire((bend, "place"), (tiles, "place")); m.wire((tiles, "pieces"), (random, "pieces")); m.wire((random, "value"), (shade, "light")); m.wire((color, "color"), (shade, "color"));
    m.wire((shade, "color"), (joint, "b")); m.wire((tiles, "face"), (joint, "t")); m.wire((joint, "color"), (brick, "color")); m.wire((tiles, "round"), (brick, "height"));
    m.wire((brick, "surface"), (bumps, "surface")); m.wire((grain, "value"), (bumps, "height")); m.wire((bumps, "surface"), (dirt, "surface")); m.wire((dirt, "surface"), (END, "surface"));
    all.push(("Your own bricks", "A brick wall made from nothing but patterns and colors", m.done()));

    let mut m = Make::new();
    let clouds = m.add("noise", &[("across", json!(5)), ("detail", json!(6))]);
    let peel = m.add("cover", &[("amount", json!(0.35)), ("soft", json!(0.02))]);
    let (rust, paint) = (m.texture("rusty_iron", json!({})), m.add("surface", &[("color", json!("#4f7f86")), ("rough", json!(0.45)), ("depth", json!(0.06))]));
    let grain = m.add("noise", &[("across", json!(40)), ("detail", json!(3))]);
    let layer = m.add("layer", &[("follow", json!(0.4))]);
    let drip = m.add("drip", &[("length", json!(0.3))]);
    let stain = m.add("layer", &[("follow", json!(1.0))]);
    let brown = m.add("surface", &[("color", json!("#6b3a1e")), ("rough", json!(0.85))]);
    let weak = m.add("math", &[("how", json!("multiply")), ("b", json!(0.45))]);
    m.wire((clouds, "value"), (peel, "x")); m.wire((paint, "surface"), (layer, "under")); m.wire((rust, "surface"), (layer, "over")); m.wire((peel, "value"), (layer, "mask")); m.wire((grain, "value"), (paint, "height"));
    m.wire((peel, "value"), (drip, "x")); m.wire((drip, "value"), (weak, "a")); m.wire((layer, "surface"), (stain, "under")); m.wire((brown, "surface"), (stain, "over")); m.wire((weak, "value"), (stain, "mask")); m.wire((stain, "surface"), (END, "surface"));
    all.push(("Peeling paint", "Paint that comes off rusty iron, with rust running down", m.done()));

    let mut m = Make::new();
    let ground = m.texture("forest_floor", json!({}));
    let clouds = m.add("noise", &[("across", json!(3))]);
    let place = m.add("levels", &[("lo", json!(0.25)), ("hi", json!(0.65))]);
    let leaves = m.add("scatter", &[("shape", json!("maple")), ("across", json!(9)), ("length", json!(0.11)), ("width", json!(0.9)), ("color", json!("#b0642a")), ("vary", json!(0.6))]);
    let wet = m.add("wet", &[("amount", json!(0.2))]);
    m.wire((clouds, "value"), (place, "x")); m.wire((place, "value"), (leaves, "where")); m.wire((ground, "surface"), (wet, "surface")); m.wire((wet, "surface"), (leaves, "surface")); m.wire((leaves, "surface"), (END, "surface"));
    all.push(("Autumn after rain", "Leaves scattered over a wet forest floor", m.done()));

    let mut m = Make::new();
    let cells = m.add("cells", &[("across", json!(6))]);
    let bend = m.add("bend", &[("across", json!(9)), ("amount", json!(0.012))]);
    let gap = m.add("levels", &[("lo", json!(0.02)), ("hi", json!(0.22))]);
    let hot = m.add("invert", &[]);
    let glow = m.add("ramp", &[("c1", json!("#000000")), ("c2", json!("#3a0600")), ("c3", json!("#d8420a")), ("c4", json!("#ffd070")), ("p2", json!(0.3)), ("p3", json!(0.75))]);
    let clouds = m.add("noise", &[("across", json!(14)), ("gain", json!(0.65))]);
    let rock = m.add("shade", &[("color", json!("#2a2522")), ("strength", json!(0.6))]);
    let height = m.add("math", &[("how", json!("multiply"))]);
    let lava = m.add("surface", &[("rough", json!(0.8)), ("depth", json!(0.6))]);
    m.wire((bend, "place"), (cells, "place")); m.wire((cells, "edge"), (gap, "x")); m.wire((gap, "value"), (hot, "x")); m.wire((hot, "value"), (glow, "t")); m.wire((clouds, "value"), (rock, "light"));
    m.wire((rock, "color"), (lava, "color")); m.wire((gap, "value"), (height, "a")); m.wire((clouds, "value"), (height, "b")); m.wire((height, "value"), (lava, "height")); m.wire((glow, "color"), (lava, "glow")); m.wire((lava, "surface"), (END, "surface"));
    all.push(("Glowing lava", "Black crust with light coming out of the gaps", m.done()));

    let mut m = Make::new();
    let picture = m.add("picture", &[]);
    let edges = m.add("surface", &[("rough", json!(0.75)), ("depth", json!(0.25))]);
    m.wire((picture, "color"), (edges, "color")); m.wire((picture, "color"), (edges, "height")); m.wire((edges, "surface"), (END, "surface"));
    all.push(("From your picture", "A photo of your own, with height made from its bright and dark parts", m.done()));
    all
}
