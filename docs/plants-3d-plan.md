# Plants in 3D: a plan for procedural primary producers

Status: **plan, for the owner's review** (2026-12-20). Nothing here is built.
This is roadmap step 10: a small first version, three body forms (tuft,
branching stalk, cushion) shaped by each lineage's frame and marks, with
mats drawn as ground cover. The owner judges them up close before more
forms are added. It comes after the cleanup pass and before rock hardness,
G2 and L1-4 (roadmap step 6), so it is judged on ground that is still
plain.

It builds on two earlier documents and does not repeat them:
[life roles spec](life-roles-spec.md) (figures from building blocks,
placement from biomass, budgets) and the older
[3D organisms plan](deprecated/procedural-3d-organisms.md) (one mesh per
lineage, vertex motion, LODs). This plan picks the smallest slice of both
that puts real plants on the ground.

## What exists, and what this adds

Exists:

- **Lineages, frames and marks.** `crates/sim/data/bodies.toml` gives each
  producer a drawing frame (`branching`, `palm`, `conifer`, `rosette`,
  `grass`, `kelp`, `cushion`, `column`, `fern`) with parameter bounds in
  `sim::bodies::FRAMES`, and marks from traits (`thorns`, `needles`,
  `flowers`, `cones`, `fruit`, `bark`, `spines`, `litter`, …). The 2D
  specimen plates (`sim-lore/src/plate.rs`) draw them.
- **Habitus.** `sim-lore/src/stand.rs` turns a lineage's traits and its
  `Look` words into a habitus (height in metres, crown shape and size,
  openness, spacing, clumping, blade, twist, colour, layer) through
  `crates/sim/data/habitus.toml`. **The app does not use it today.**
- **Figures and budgets as data.** `crates/sim/data/roles.toml` already
  has `[[figure]]` rows built from blocks (stalk, crown, blob, blade, tuft,
  sheet) and `[[budget]]` rows per band (band 0: 3.5 ms GPU for all life,
  60 % for plants; `lod_tris = [1500, 300]`). It is loaded and checked
  (`sim-detail` `RolesTable`, the checker), but **nothing draws it yet**.
- **Plant cover on the globe.** `globe.wgsl` reads the cell's cover and
  wood (`in.life.x`, `in.life.y`) and tints the ground with a **fixed
  palette** (straw on dry ground, green on wet, blue-green forest), plus
  baked crown tiles (`CANOPY_PERIOD` ≈ 6 km, `CANOPY_FINE` ≈ 850 m,
  `noisetex.rs`). The colour does not come from the lineages.
- **The camera** reaches 1.7 m (`EYE_HEIGHT_M`); the frame bench has
  `land-eye`, `land-hover`, `forest-lowest` and `fly-in-eye` views.
- **Instancing:** only the animal glyphs (`render/fauna.rs`, one mesh of
  sprites rebuilt per frame). Nothing is placed on the ground in 3D, and
  there is no boulder placement yet (L1-4 is later).

This plan adds: a mesh generator for three forms, a ground placement
module (the part of L1-4's boulder placement plants need, built so the
boulders reuse it), an instanced plant renderer, and the hand-over to the
cover texture.

## 1. What you see at each distance

Sizes are real: a 0.3 m tuft is 0.3 m, a 15 m stalk is 15 m (habitus
heights, no exaggeration). At 4K with the default field of view, one pixel
is about 3 mm at 10 m, 3 cm at 100 m, 30 cm at 1 km and 3 m at 10 km.

| View | What you see | Drawn as |
|---|---|---|
| Eye, 1.7 m | Single tufts, cushions and stalks around you, each its own shape; mats as tinted ground between them | LOD0 meshes to ~30 m, LOD1 beyond |
| Hover, ~100 m | Stands: groups and gaps, single shrubs and trees, tufts as a fine texture of shapes | LOD1 meshes; tufts and cushions thin out by 150 m |
| 1 km | Trees and tall stalks as separate crowns; low plants only as cover colour | LOD1 for stalks taller than ~3 m, to ~1 km; cover texture under them |
| 10 km | Forest as texture and colour | Cover texture and crown tiles (as today) |
| Orbit | Colour of the cover | As today |

**Hand-over without popping or morphing.** A plant never changes shape
with distance. It is either drawn with its mesh (LOD0 and LOD1 are the
same silhouette, LOD1 has fewer segments) or not drawn. Plants leave the
view by **thinning**: each plant has a fixed hash rank, and over the last
20 % of its range (`instance_fade` in `bands.toml`) plants drop out in
rank order with a short dissolve, never all at once. As they thin, the
cover texture under them takes their colour, so the tone of a patch stays
the same at every distance (life roles §3.6). Ranges are per form and
per height, and are knobs (decision D3).

## 2. What each form reads, and where the mapping lives

Per spot, a plant reads:

| Input | From | Used for |
|---|---|---|
| Which orders grow here, and their shares | the region's land producers (top `orders_per_spot` by biomass) | which forms and colours appear |
| Frame and frame parameters | `bodies.toml` plan of the order's dominant lineage | which form; branch depth and angle, blade count |
| Marks | `bodies.toml` marks from traits | small parts: flowers, thorns, needles, cones |
| Habitus | `stand.rs` + `habitus.toml` | height, crown, openness, spacing, clumping, blade, twist, colour |
| Cover and wood | the same cell values the globe shader uses (`life.x`, `life.y`) | density |
| Ground | slope, rock, snow, water from the ground the shader draws | no plants on bare rock, ice, water or steep ground |
| Wind | the region's wind | sway direction and strength |

**One source of truth.** The mapping from frame to form, and from marks
to parts, lives in `roles.toml`'s `[[figure]]` rows, which already exist
for this: three figure rows (tuft, branching stalk, cushion) with a match
on the frame name (`frame_any = ["grass", "rosette", "fern"]` and so on)
and parts gated by marks. Frame names come from `sim::bodies::FRAMES`; a
test fails if a figure names a frame that does not exist, or if a land
producer frame has no figure. Luau may override a figure per order
(`core:looks.order_born`, life roles §2.1). No frame or colour list is
written in Rust or WGSL.

First mapping (a recommendation; it is data, so easy to change):

| Form | Frames | Built from |
|---|---|---|
| Tuft | `grass`, `rosette`, `fern` | a fan of `blade`s from one base; count, curl and droop from frame parameters and habitus `blade`, `twist` |
| Branching stalk | `branching`, `conifer`, `palm`, `column` | `stalk` with branches to a frame depth, `crown` clusters at the tips; crown shape and openness from habitus |
| Cushion | `cushion` | a squashed `blob` with lumps, `tuft` or `spot` surface parts from marks |
| Mat | single-celled or `crust`-layer producers | no mesh: tints the ground (a `sheet`) |

`kelp` and sea producers wait; land first.

**Below the order.** The sim keeps orders; individual plants are drawn,
not simulated. First version: each order gets four variants (four seeds
through the same figure), and each plant varies in scale, yaw, lean and
tint. Species drawn from statistics (life roles §1.4) replace the four
variants later without changing placement.

If the order adapter of life roles §1.3 (`LifeSource`) is not in the code
yet, step 2 builds only the part needed: per region, the land producer
orders with biomass share and dominant lineage.

## 3. How shapes are made, and what they cost

- **One mesh per order variant and LOD**, generated once on a worker the
  first time it is needed, and cached (least recently used out). At most
  `mesh_build_per_frame` (default 2) builds per frame; a plant whose mesh
  is not ready is simply not drawn yet, and fades in.
- **The generator is plain Rust with no Bevy,** in `sim-lore` next to
  `plate.rs` and `stand.rs`, so it is unit-tested (deterministic, finite
  normals, triangle caps) and the specimen plates can use it later.
- **Instancing:** one draw per (mesh, LOD), with a small instance record
  (position, yaw, scale, lean, tint, hash; 48 B as in band 1 §5.2). Solid
  geometry, no alpha-tested cards: thin blades are a few triangles each,
  so there is no overdraw from transparent quads.
- **Triangle caps** (from `roles.toml` `lod_tris`): branching stalk
  LOD0 1500, LOD1 300; tuft 120 and 30; cushion 200 and 50.
- **Instance caps:** at most 5000 at band 0 (`bands.toml` `organisms`),
  and a first cap of 8000 in all for this version. Over the cap, ranges
  shrink (thinning starts nearer); the density inside the range does not.

**Cost targets at 4K** (owner's screens; RTX 3070 class):

| Measure | Target | How |
|---|---|---|
| GPU, plants pass, forest at eye height | ≤ 1.5 ms | frame bench, plants on vs off |
| GPU, plants pass, hover at 100 m | ≤ 1.0 ms | same |
| GPU, views from 10 km up | ≈ 0 ms (no instances) | same |
| CPU per frame (placement, culling, instance upload) | ≤ 0.5 ms | bench CPU timings |
| Mesh build, one order variant, LOD0 | ≤ 5 ms on a worker | unit bench in `sim-lore` |
| Memory | ≤ 16 MB GPU | count meshes and instance buffers |

**Measuring:** `scripts/bench-frame.ps1` on `land-eye`, `land-hover`,
`forest-lowest` and `fly-in-eye`, plus two new views, `forest-eye` and
`forest-hover`, on the green site. A setting turns plants off so each view
is run both ways (the bench's ablation), and the difference is the price.

## 4. Placement

- **Fixed to the ground.** Candidates come from a grid on the sphere's
  own cells at a level picked by the order's spacing (cell ≈ 4 × spacing,
  life roles §3.3), never from render tiles. Each candidate is keyed by
  (order, cell key, sub-cell index); the hash gives its jitter, rank,
  variant, scale and yaw. Integer hashing only, so the same spot gives the
  same plants on every visit and every machine.
- **Density from cover.** A candidate exists where its rank is below the
  local cover (the same interpolated `life.x` the shader uses) × the
  order's share × a clumping field. Where cover grows, new plants appear
  by rank and grow in over a margin; where it falls, they shrink out.
- **Clumping with a real size.** The clumping field is a hash field with a
  cell size of a set number of spacings (groves of a few dozen plants,
  meadows tens of metres across), scaled by habitus `clumping`. Not
  octave noise.
- **Exclusions:** steep slope, bare rock, snow, ice, standing water, the
  same thresholds the ground shader uses for those (read from the same
  data, not copied).
- **Sitting on the ground.** Each plant takes its height from the same
  height function the ground mesh is drawn with, in the vertex shader, so
  it sits on the drawn surface even while ground tiles morph. Bases go
  10 % of their size into the ground to hide small gaps.
- **Brought forward from L1-4's boulder placement:** only the candidate
  grid, the hash, the exclusions and the ground snap, as one small module
  (`scatter`) that boulders will use unchanged. Boulder sizes, rock
  sources and talus stay with L1-4.

## 5. Look

- **Colour** from the lineage: the habitus colour (colour word sets the
  hue, pigment the lightness), muted toward the litter tone the ground
  shader already uses (`PLANT_MUTE`). The era shows through which lineages
  exist and through the Sun and sky, which are physical already. Bark and
  stems take the habitus `contrast`. Weird colours stay weird: a red,
  spiry order is red and spiry.
- **Matching the cover.** The cover palette on the globe is fixed today,
  so a red forest would be green from 10 km. See decision D1.
- **Matte.** Roughness 0.85 or more for every plant; habitus `gloss` is
  capped near zero for this version (owner: almost no specular on plants).
  Light leaves get a small cheap back-light term, off by default.
- **Shading:** the same sun, sky and haze as the ground, so plants sit in
  the light rather than on top of it. Baked ambient occlusion in vertex
  colour (darker inside crowns and at the base).
- **Shadows:** no cast shadows in the first version. A soft darkening on
  the ground under each stand (from the cover and the order's crown size)
  keeps plants from floating. Real shadows are decision D5.
- **Wind:** a per-vertex flex weight (tips bend, bases do not) and one
  sway term in the vertex shader from the region's wind, with each plant's
  own phase from its hash, so there is no shared beat across the view.
  Slow and small; off with one knob.

## 6. Steps

Each step is small, ends with pictures for the owner, and is priced on
the frame bench before the next starts.

1. **One tuft on screen.** A single tuft figure from `roles.toml`, one
   mesh, instanced on a simple grid near the camera where `life.x` > 0,
   in the cover colour. *Picture:* `land-eye` and `forest-eye`.
   *Cost:* bench plants on vs off.
2. **Placement for real.** The `scatter` module: sphere-cell candidates,
   hash ranks, density from cover, clumping, exclusions, ground snap, and
   thinning at the range edge. The order adapter if it is missing.
   *Picture:* the same spot visited twice; a fly-in from 10 km to eye
   height with no pops. *Cost:* CPU ms per frame for placement.
3. **The three forms from lineages.** Tuft, branching stalk and cushion
   from frames and habitus, four variants per order, cached on a worker.
   *Picture:* three worlds (seeds 1–3) at eye height and 100 m, plus a
   contact sheet of every land order's forms side by side. *Cost:* mesh
   build ms, triangles in view.
4. **Colour, marks and matte shading.** Lineage colour, three marks first
   (flowers, thorns or spines, needles), ambient occlusion, ground
   darkening. *Picture:* a dry plain, a wet meadow, a forest edge, at
   noon and dusk. *Cost:* GPU ms.
5. **Range and hand-over.** LOD1, per-form ranges, thinning into the
   cover, and the cover colour matched (D1). *Picture:* the bench sweep's
   frames at 1.7 m, 100 m, 1 km and 10 km side by side; the patch tone
   must hold. *Cost:* the full target table above.
6. **Mats.** Crust and mat orders tint the ground cover with their own
   colour. *Picture:* a bare early-land world, before any stalks.
7. **Wind.** *Picture:* a short clip on a windy day; check for a shared
   pulse. *Cost:* GPU ms (should be near nothing).

Then the owner judges up close, and decides on more forms, impostors for
longer range, the sea, and real shadows.

**Keeping the judgement fair on plain ground.** The ground near the camera
is still plain until L1-4. Judge the plants, not the ground: silhouette,
size against the 1.7 m eye, density, grouping and colour. Every picture
set includes the same view with plants off, so the change is plain to
see. The ground under plants keeps today's cover tint, darkened under
stands, so plants don't sit on a bare grey plane. Shots go in
`docs/shots/` with the view name and seed.

## 7. Open decisions, each with a default

Every number below is a knob in `roles.toml` or `bands.toml`, not code.

- **D1. Colour at a distance.** The cover palette is fixed; plants take
  the lineage colour. *Default:* plants blend lineage colour with the
  cover palette by `lineage_tint = 0.6`, and in step 5 the cover takes the
  same blend per region (computed once from the orders drawn there), so
  near and far agree. Setting `lineage_tint = 0` keeps today's far look
  exactly.
- **D2. Orders per spot.** *Default:* the top 3 land producer orders by
  biomass in the region (`orders_per_spot = 3`), each by its share.
- **D3. Ranges.** *Default:* tufts and cushions to 150 m, stalks under
  3 m to 300 m, taller stalks to 1 km; thinning over the last 20 %.
- **D4. Variety below the order.** *Default:* four variants per order,
  plus per-plant scale (±20 %), yaw, lean (≤ 8°) and tint (±6 %). Species
  from statistics come with L1-6.
- **D5. Shadows.** *Default:* none cast in the first version; ground
  darkening and baked occlusion instead. Revisit after step 5's cost.
- **D6. Wind.** *Default:* on, sway ≤ 3 % of height at 10 m/s wind,
  per-plant phase. (2026-12-21: 3 % was too little to see; now a saturating
  bend, `sway_max` in `roles.toml` `[plants]`.)
- **D7. Where code lives.** *Default:* generator in `sim-lore`, placement
  (`scatter`) in `sim-detail`, drawing in `app/src/render/plants.rs`.
- **D8. Frame to form map.** *Default:* the table in §2, as `roles.toml`
  rows. Ferns as tufts is the least obvious choice; a fern could also be
  a short branching stalk.
- **D9. Gloss.** *Default:* habitus `gloss` capped at 0.1 for plants; a
  glossy order reads as slightly less matte, never shiny.
- **D10. Sea.** *Default:* land only; kelp and seabed meadows after the
  owner's first look.

## 8. Risks

- **Plants floating or buried** where the drawn ground morphs between
  tile levels. Mitigation: height in the vertex shader from the ground's
  own function, bases sunk 10 %; a test view on steep ground.
- **Popping at the range edge.** Mitigation: rank thinning with a dissolve,
  not a hard cut; checked on the fly-in sweep frame by frame.
- **Near and far colour disagree** (D1) until step 5.
- **GPU cost of many thin triangles at 4K** (small triangles shade poorly).
  Mitigation: few, wide blades; LOD1 early; the instance cap shrinks range
  first.
- **Sim changes swapping plants abruptly** when the dominant lineage
  changes. Mitigation: ease shares over seconds (life roles §4.5);
  placement keys don't depend on the lineage, only on the order.
- **Plants look pasted on plain ground.** Mitigation: ground darkening,
  sinking bases; judge silhouettes, and say so in each picture set.
- **Two copies of thresholds** (slope, snow, rock) between placement and
  the ground shader. Mitigation: both read the same data; a test fails if
  they differ.
- **Earth creep.** Three forms that look like grass, shrubs and moss
  could make every world look like Earth. Mitigation: frame parameters use
  their full bounds, marks and colours carry the strangeness; the contact
  sheet in step 3 checks that worlds differ.
