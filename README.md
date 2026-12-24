# Texture Maker

**Made by PCL Studios**

Makes seamless textures for games and 3D work: colour, normal, roughness, metal, height and
occlusion maps, ready for Blender, Roblox, Unity, Unreal and Godot. You use the window, or you let
an AI such as Claude do it: it gets the same tools, looks at its own result and improves it.

It is a small Windows program. No account is needed, nothing about you or your textures is sent
anywhere, and there is no AI model inside. Every texture is calculated, so the same settings always give the same result.

It is free and open source, and not related to the paid program of the same name.

![The window](docs/window.png)

## Start

1. Download the file that ends in `setup.exe` from the [releases page](https://github.com/fsiuhgshiqoih32/texture-maker/releases/latest)
   and open it. Windows may warn you, because the program is not signed: press **More info**, then **Run anyway**.
2. Afterwards you find Texture Maker in the Start menu.

It installs just for you and needs no administrator. To remove it, use **Installed apps** in the Windows settings;
your textures, materials and settings stay. If you would rather not install anything, take the zip instead: unpack it and
open `Texture Maker.exe`.

It needs Windows 10 or 11 and a graphics driver with OpenGL 3.3, which nearly every computer has.

**Updates.** When a new version is out, the window says so and gets it with one click. Your materials,
favorites and settings stay. For this it asks GitHub for the number of the newest version when it opens;
that is the only thing it does online, and you can turn it off under **Updates** at the bottom left.

## The window

- Pick one of 1491 ready-made textures on the left, or type a word such as `moss`, `gold` or `emerald`
  to find one. They come from 199 materials, and each material has its own controls.
- Drag to turn the object, scroll to zoom, drag with the right button to move the light. **Yours** shows
  the texture on your own 3D model: drop a GLB, glTF, OBJ, STL or FBX file on the window.
- **Surprise me** makes a random version. **Undo** goes back as far as you like.
- **Your picture**, or a picture dropped on the window, becomes a seamless texture.
- **Match a photo** finds the settings that look most like a photo of a real surface.
- **Tiles that fit together** saves several versions of a texture with the same edges. Laid in any
  order they make a large floor that does not look repeated, see below.
- **Stickers** are see-through things to put on top of other textures: bullet holes, blood, cracks.
  Right-click one and choose **Stick it on the texture**, or save it and use it as a decal in your game.
- The star on a texture makes it a **favorite**. **Save all** then writes all your favorites at once.
- **Blueprint** is the page to build a material by hand from boxes and wires, see below.
- **Code** shows the text behind the material. Change a number and watch.
- **Layout**: drag the strips between the parts to make each as large as you like. The Layout menu at
  the bottom left makes everything larger or smaller, swaps the sides and brings back the usual layout.

- **Save texture** writes the files, from 256 to 4096 pixels.

![All 1491 textures](docs/gallery.jpg)

One tile over and over, and six that fit together in any order:

![A wall made of one tile, and of six](docs/tiles.jpg)

## Build your own with boxes and wires

Open the **Blueprint** page on the right. Every box does one thing and shows a picture of it: a whole
texture of the library, a pattern such as bricks or clouds, a mask, a colour. Wires carry the result
to the next box, and the last one is the finished texture.

![Moss on stones, made of boxes](docs/blueprint.png)

- Click a texture on the left to add it as a box. Right-click it to lay it over what you have, such as
  moss over stones or snow over a roof.
- **Paint it on by hand**, in the same menu, lets you say with a brush where the moss or the snow goes.
  A sticker goes where you click; drag it to move it, and turn the wheel to change its size.

![Bullet holes put on a wall](docs/stickers.png)

- Drag from a dot to another dot to connect them. Let go over an empty place to choose a new box that
  fits. Right-click the empty place, or press **Add a box**, for all of them.
- Drag across a value to change it, double-click it to type a number. Right-click it and choose
  **Make it a setting** to get a slider for it on the Settings page.
- Drag the edge of a box to make it wider, or its corner to make its picture larger. The button with
  the two squares takes the 3D preview out of its place: then move it and make it any size.
- The wheel zooms, dragging the empty place moves the view, Shift and drag selects several boxes.

  Del removes, Ctrl+D copies, Ctrl+Z goes back.
- **Start with** has examples to take apart. **Add to library** keeps yours, and it can then be a box in
  the next one.

## Let an AI make textures

Press **Use with Claude or another AI** in the window and copy the text for your app. For Claude
Desktop you can also open the file `texture-maker.mcpb` instead. Then ask for what you need:

> Make me a mossy temple wall for Roblox, 1024 pixels.

The AI gets these tools (it is an [MCP](https://modelcontextprotocol.io) server):

| Tool | What it does |
|---|---|
| `list_materials`, `read_material` | the library, as text or as one picture, and the code of every material |
| `preview_texture` | a picture of the result, also like in a game and next to a finished texture; measured facts and advice, for ground and rock compared with real photos; up to six versions side by side; a look inside single steps of the code |
| `preview_set`, `make_set` | textures that belong together, such as everything for an old village, in the same light and saved in one go |
| `match_photo` | hundreds of tries in a few seconds to come close to a reference photo |
| `guide`, `save_material` | how to write a new material, and a way to keep it in your library |
| `make_texture` | the finished files |

What it previews appears in the window, where you can go on by hand.

Ask for a whole place, and it picks textures that go together and looks at all of them in the same light:

> Everything for an old village: house walls, thatched roofs, a path, a barn, a garden wall and a field.

![A set for an old village](docs/village.jpg)

It can also write materials that are not in the library:

![Written by an AI that had only read the guide](docs/written_by_ai.jpg)

The extension for Claude Desktop does not update itself: after an update, open the new `texture-maker.mcpb` once.

## Your own materials

A material is a short text file:

```
about "Painted metal with worn edges."
color color = #3f6f8f "Paint."
dial wear = 0.4 "How much paint is gone."

dents = noise("dents", 4, octaves = 6)
bare = cover(noise("chips", 9, octaves = 6) + 0.4 * dents, 0.5 * wear)

out color = mix(color * (1 + 0.1 * dents), #8f8b87, bare)
out metal = bare
out rough = mix(0.45, 0.3, bare) + 0.05 * dents
out height = 0.004 * dents - 0.001 * bare
```

Put it into `Documents/Texture Maker/materials` as `name.material`, or drop it on the window. The
window shows changes to the file at once. `texmaker guide` prints the whole language.

## What gets saved

One folder per texture, with `color`, `normal`, `roughness`, `metallic`, `ao` and a 16-bit `height`
map, `glow` where there is any, a preview, a recipe that makes the texture again, and a `.glb` file:
a square with the finished material on it, which Blender and most engines can open. With several tiles, the others are
beside the first as `name_2_color.png` and so on. The colour map of a sticker is see-through.

| Made for | Normal map | Extra file |
|---|---|---|
| Blender, Roblox | OpenGL | |
| Unity | OpenGL | `mask`: metal, occlusion, empty, smoothness (URP and HDRP) |
| Unreal | DirectX | `orm`: occlusion, roughness, metal |
| Godot | OpenGL | `orm` |

**Stickers in your game.** Engines call them decals:

| | |
|---|---|
| Unreal | A material with the domain *Deferred Decal* and the blend mode *Translucent*. The alpha of the colour map goes to *Opacity*. Drag the material into the level. |
| Unity | A *Decal Projector* with a decal material (in URP, add the *Decal* feature to the renderer first) |
| Godot | A *Decal* node: colour, normal and `orm` map have a place each |
| Roblox | A *Decal* on the face of a part, with the colour map |
| Blender | The `.glb` is a see-through square: put it just above the wall |

## Without the window

```
texmaker list
texmaker preview rusted_metal -s rust=0.6 -s color=#b8a13a
texmaker make rusted_metal --look "Shipwreck" --engine roblox --name wreck
texmaker make cobblestone --tiles 4 --size 2048
texmaker match brick wall.jpg
texmaker set village.json
texmaker update
texmaker help
```

## Build it yourself

With [Rust](https://rustup.rs) installed: `cargo build --release`. Tests: `cargo test`. What changed in
each version is in `CHANGES.md`; `tools/release.py` publishes a new one.

## Licence

MIT. The textures you make are yours, without conditions. The libraries inside are listed in
`THIRD-PARTY-LICENSES.txt`.
