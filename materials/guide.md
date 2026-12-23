# Writing a material

Best first step: read the code of two materials from the library that resemble what you want. Change a copy of one if it comes close.

A material is a short text that says what every pixel of a square tile looks like. It has no loops over pixels: names like `h` below stand for a whole picture at once.

- `u` runs 0 to 1 from left to right, `v` 0 to 1 from top to bottom.
- All sizes are fractions of the tile: 0.01 is 1 % of its width. Heights too: most materials rise 0.002 to 0.04.
- The tile must repeat. Every pattern function wraps by itself. Write your own shapes with `wrap(u - x)` for distances, and whole numbers of repeats: `sin(TAU * 8 * u)`.
- Every random pattern has a tag in quotes. Different tags give different patterns, the same tag gives the same one. The user's seed changes all of them.

```
about "Glazed bathroom tiles with a slightly uneven surface."
group "Tiles"
color color = #7fb0ad "Glaze colour."
color grout = #b9b4aa "Joint colour."
count across = 6 in 1..20 "Tiles across."
dial dirt = 0.3 "Grime in the joints."
look "Dark blue": color=#1f3a5c, dirt=0.1

// Shape first: distance to the border of the tile, minus half the joint.
t = tiles(across)
d = t.d - 0.0035
glazed = smooth(-0.0004, 0.0004, d)
round_edge = smooth(0, 0.006, d)
wavy = noise("wavy", 5, octaves = 3)
tilt = (per(t.id, "tx", -1, 1) * t.x + per(t.id, "ty", -1, 1) * t.y) * 0.012
h = glazed * (0.0030 * round_edge + tilt + 0.00025 * wavy + 0.002)

// Colour follows the shape: every tile has its own shade, dirt gathers low.
sand = noise("sand", 160, octaves = 3, gain = 0.8)
col = tint(color, per(t.id, "shade", 0.88, 1.08) * (1 + 0.05 * wavy), per(t.id, "warm", -0.03, 0.03))
col = mix(grout * (0.9 + 0.2 * sand), col, glazed)
grime = cover(noise("grime", 4, octaves = 6) + 0.8 * (1 - round_edge), 0.6 * dirt, 0.4)
col = mix(col, #3c352b, 0.6 * grime)

out color = col
out height = h + (1 - glazed) * 0.0004 * sand
out rough = mix(0.9, 0.10 + 0.04 * wavy, glazed) + 0.35 * grime
```

## The head

```
about "One sentence."                      group "Walls"
dial wear = 0.3 "What it does."            // always 0..1
count rows = 8 in 2..24 step 2 "..."       // whole numbers; a step of 2 keeps shifted rows tiling
color color = #8a5a33 "..."                // hex; becomes linear light in the code
choice weave = plain | twill "..."         // compare with: weave == "twill"
picture image "..."                        // a file on the computer; read it with photo(image)
look "Name": wear=0.9, color=#445566       // a ready-made set of controls
```

## The code

- `name = value`, also `a, b = f(...)`, `+= -= *= /=`. A name can be changed later. Comments start with `//`.
- `+ - * / %` (`%` never gives a negative result), `a ^ b` for powers, `< > <= >= == != && || !` (also `and or not`) give 1 or 0. An open bracket lets a statement run on in the next line.
- `test ? a : b` chooses for every pixel. `if test { } else { }` and `for i in 0..n { }` need values that are the same for the whole tile, such as controls.
- `fn f(a, b = 0.5) = a * b` or `fn f(a) { ... return x, y }`. The results are then `.x .y .id .d .w .h`, or unpack them.
- Numbers and colours mix freely: `color * 0.5`, `color * field`. Parts of a colour: `.r .g .b`.
- Known values: `u v PI TAU`, and `pixel`, the size of one pixel.

The maps: `out color` (needed), `out height`, `out rough` (0 mirror, 1 matte), `out metal` (0 or 1), `out glow` (colour of light it gives off), `out alpha` (0 = hole), `out normal` (rarely needed: it is worked out from the height). Occlusion is worked out too.

## Functions

`?` marks what may be left out. Name values to skip others: `noise("a", 8, gain = 0.7)`.

{{functions}}

## Ready-made patterns

Those that lay out pieces return .x and .y (place from the centre of the piece), .id (whole number, one per piece), .d (distance inside its border, 0 at the border), .w and .h (its size), all in tile widths.

{{patterns}}

## Scattered pieces

For anything made of many separate things lying about: grass, leaves, straw, twigs, petals, fur, chips. The block runs once for every piece.

```
scatter leaves (30, each = 2) {      // 30 x 30 groups, evenly spread, of 2 pieces
  keep = rnd() < 0.8 * at(mask)      // at(field) reads a field where the piece stands
  shape = "leaf"                     // blade clover petal disc leaf stick strand chip; real leaves with
                                     // stem, veins, holes and curl (crease 0.2 to 0.8): oak maple dry
  angle = rnd(0, TAU)
  length = rnd(0.03, 0.05)
  width = length * 0.3               // half the width
  bend = gauss(0.2)                  // curve to the side
  rise = 0.3                         // angle at which it leaves the ground, in radians
  droop = 0.4                        // how far it bends down along its length, in radians
  z = at(h) + rnd(0, 0.01)           // height of its foot: higher pieces lie on top
  crease = 0.2                       // fold along the middle; on sticks and strands: roundness
  color = tint(#8a5a2c, rnd(0.7, 1.2), gauss(0.08))
  tip = 0.3                          // the last 30 % has another colour
  tip_color = #4a2f18
  rough = 0.7
}
p = draw(leaves)
out color = mix(ground, p.color, p.cover)
out height = mix(h, max(h, p.height), p.cover)
out normal = mix(normals(h), p.normal, p.cover)   // keeps thin pieces crisp
```

Inside the block `x` and `y` are the place of the piece (change them to move it), `i` counts the pieces of a group. A second `scatter leaves (...)` adds to the same pile. All together may be up to 1 million pieces. One statement per line.

## Whole surfaces

A material of the library can be one part of yours, with all its maps. This is the quickest way to something new that looks real:

```
dial moss = 0.45 "How much has grown."
stone = material("cobblestone", moss = 0, wet = 0.1)      // its controls by name
green = material("moss", seed = 3)
where = cover(noise("where", 4) - worn(stone.height, 0.012), moss)
wall = blend(stone, green, where, follow = 0.8)            // follow 1 keeps the shape below, 0 replaces it
out surface = change(wall, color = wall.color * (1 + 0.1 * noise("large", 2)))
```

`out surface` sets every map at once; an `out color` or `out rough` after it replaces that one. A surface has `.color .rough .metal .height`, and `.glow .alpha .normal` where it has them. `repeat(stone, 2)` makes it smaller, `at(stone, u + 0.5, v)` moves it, and `surface(color = ..., rough = ..., height = ...)` makes one from your own parts. Each one costs as much time as the material itself, so two or three are plenty.

`stick(under, sticker, x, y, size, turn)` puts something once onto one place, such as a sticker of the library: `wall = stick(wall, material("bullet_hole", seed = 4), 0.3, 0.6, size = 0.2, turn = 70)`. Do not repeat the same one often, and mind that everything that stands out repeats with the tile. In a game it is usually better to save the sticker as its own texture and to put it on in the engine.

The window has a page where people build the same with boxes and wires. It writes this code, and keeps the boxes in a comment on the last line.

## Stickers

A sticker is something see-through that a game puts on top of a wall or a floor: blood, a bullet hole, a crack, a puddle. Engines call it a decal. It is a material like any other, with these differences:

```
group "Stickers"
on "concrete"                       // the material of the library it is shown on in pictures
edge = smooth(0.49, 0.42, max(abs(u - 0.5), abs(v - 0.5)))
...
out alpha = cover * edge            // 1 solid, 0 nothing; it must reach 0 before the border, or go on at the opposite one (a road line)
```

- The shape stands in the middle and fills most of the picture. It does not have to tile.
- The colour goes on where alpha is 0, for otherwise the shape gets a dark or light rim: `out color` needs no mask.
- The height is added to what lies below: a dent goes below 0, a leaf above it.
- Another seed must give another one, so that ten bullet holes are not ten times the same.

## Large floors and walls

One tile shows as a grid when it repeats thirty times. With `tiles: 4` (`--tiles 4`, up to 9) `make_texture` writes several different ones whose borders are the same, so they fit in any order: pick one at random for each square of the floor. This works with every material that has chance in it, without a change to its code. For stickers it writes that many different ones.

## What makes it look real

1. Start with the shape: large forms, then medium, then fine grain. Derive colour and roughness from it, so that they agree: hollows darker, dirtier and more matte, raised edges lighter and more worn. `worn(h)` is 1 on edges and -1 in hollows.
2. Nothing is one flat colour. Give each piece its own shade with `per(id, ...)`, add large soft patches (noise 2 to 5 across), and fine grain (100 to 200 across). Keep each change small: 5 to 25 %.
3. Roughness sells it. Let it vary by 0.1 to 0.4: wet and polished parts low, dust and dirt high.
4. Real colours are duller than you think. Bricks are #8a4a38 rather than #ff4020, grass #5c7a2e rather than #20c020. Stay between #1c1c1c and #e8e6e1.
5. Metal is 1 for bare metal and 0 for paint, rust and dirt on it. Its colour is what it reflects: iron #8f8b87, aluminium #cfd0d2, gold #ffd27d, copper #d9907a.
6. Break up straight lines with a small `warp` (amount 0.0005 to 0.003), and round every edge.
7. Place wear, moss, rust and dirt with `cover(noise + shape, amount)`, so that it starts in the plausible places.
8. No single spot may stand out, or it shows as a grid when the tile repeats. Several fitting tiles help, see above.
9. Light never shines through anything here. Paint honey, wax, resin, ice or dirty water by depth instead: `mix(thin_color, deep_color, 1 - exp(-depth / 0.01))` with a lighter, stronger colour where it is thin; make its height level (a blurred copy of what lies below, never lower than it) and its roughness 0.03 to 0.15. A little `out glow` of the same colour, 5 %, makes it seem lit from inside.
10. To darken a colour, multiply it: `color * 0.6` keeps its hue, `mix(color, #000000, ...)` does the same, mixing with brown or grey does not.
11. Measured on 24 photos of ground and rock: their fine grain is two to three times stronger than most people paint it, their hue hardly strays, and their colour goes with the height only by a third. So add stains, dust and grain that have nothing to do with the shape, and give stones another grain than the soil between them. `preview_texture` compares ground and rock with these photos.
12. For a stylised look, leave out the fine grain, use few flat shades with soft light edges, strong colours, and roughness around 0.8.

## When it does not look right

- Look inside: `preview_texture` with `show: ["h", "grime", "t.edge"]` (command line: `texmaker preview FILE --show h,grime,t.edge`) draws up to six of those names as grey pictures with their lowest and highest value. Use it whenever a mask or a shape is not where you expect it.
- Thin lines and glints from a high power: write `clamp(x) ^ 20`, not `x ^ 20`. A value slightly above 1 grows huge and leaves white dots.
- Look closely: `close_up: [0.3, 0.7, 0.1]` (`--close 0.3,0.7,0.1`) moves the close-up to that place, a tenth of the tile wide.
- Compare instead of guessing: `variants` puts up to six versions side by side (`--seed 1,2,3` or `--look "A,B"`). Look at three seeds before you call it done.
- To copy a real surface, write the material with a control for every colour, size and amount, then let `match_photo` (`texmaker match FILE PHOTO`) find the values.
