# Rendering and level of detail: alternatives, including voxels

> **Now (2026-12-05):** Done (analysis). It feeds fractal LOD, rock to ground and the tier 1 record (DESIGN 13a). See the [roadmap](roadmap.md) for order and open decisions.

Status: analysis only, no code yet (2026-12-01). It sits alongside
`docs/mesh-and-tectonics.md`, which covers the simulation mesh. This document
covers what the player sees, and which data structures would make the
simulation more flexible.

## Where we are

- **One render mesh, built on the CPU.** `refine.rs` splits each triangle of
  the simulation icosphere `m`×`m` within a 170k-vertex budget. At level 6
  (41k cells, ~120 km), `m` = 2, so render vertices are ~60 km apart. The
  prep and smoother threads rebuild every vertex array each display frame
  (`prep.rs`, `smooth.rs`).
- **All detail below 60 km comes from the shader.** `globe.wgsl` adds
  fractal coastlines, bump-mapped ridges, snow, rock and mottled vegetation.
  The number of noise octaves follows the pixel footprint.
- **The camera reaches 0.004 radii (~25 km).** At that height the whole view
  spans a few render triangles. The ground is flat facets with painted bumps
  and no real valleys or silhouettes. This is the main "no sense of place"
  problem: when you zoom in, nothing new appears; the image only gets
  softer.
- **Life shows only as colour.** The Life layer tints each ecoregion (level 4,
  ~500 km) by its dominant lineage. Terrain view shows a vegetation tint.
  Lineages have form, pigment, habitat, energy and innovations, but none of
  that has a shape on screen.
- **Each column holds one value per field.** A cell has one elevation, one
  sediment amount and one crust thickness. Nothing records the order things
  were laid down in.

## The options

### 1. A voxel planet (global, volumetric)

Store the planet as 3D cells: a sparse voxel octree or a cube-sphere voxel
shell. Render with marching cubes or dual contouring, or ray-march it.

- **Gains:** overhangs, caves and arches; true 3D strata; destructible
  terrain (impact craters as real holes); one representation for rock,
  water and ice.
- **The scale is wrong.** A 1 km voxel shell only 20 km thick holds about
  10¹⁰ voxels. Even a sparse surface-only layer is about 5×10⁸. Our physics
  is 2.5D (stream-power erosion, isostasy, flexure, energy-balance climate),
  and at 10–100 km nothing a voxel can show matters: no planet has a cave
  or overhang at that size. Every module would have to be rewritten, and
  determinism across platforms gets harder.
- **Verdict: no**, not globally. What we actually want from voxels is
  layers in the ground (option 2) and real geometry up close (options 3 and 4).

### 2. Layered columns (stratigraphy): the "voxel" worth having

Each cell keeps a short stack of layers (say 8–16): thickness, material
(basalt, granite, sandstone, shale, carbonate, coal, evaporite, ice, soil),
age, and an optional fossil tag (the lineage that was living there when the
layer was laid down). Erosion removes layers from the top of the stack;
deposition adds new ones. Adjacent layers of the same material and similar
age merge, so the stack stays short.

- **Sim flexibility:** this is the data structure that "Planned: more feedback
  from life into geology" needs. That plan includes carbonate subduction returning CO2,
  uplifted organics using up O2, coal and oil basins, methane hydrates and reef
  platforms. Each of these is a layer with a material. Erodibility comes from
  the exposed layer, so hard caps make mesas and cuestas emerge naturally.
  Soil depth becomes a real quantity for land life.
- **Sense of place and time:** a **cutaway view**. Drag a line across the
  globe to see a cross-section, coloured by material and age, with fossil
  markers and the plates' crust and slabs underneath. The planet's history
  becomes something you can see. The shader can also show strata bands on
  steep slopes: it looks up the layer stack by height, so cliffs show the
  actual rocks.
- **Cost:** moderate. Thickness is kept per cell, and sediment already moves
  with the crust in the plates' rest frames, so it becomes a fixed-size
  stack per cell instead. Snapshot size grows about 10–20× for these fields,
  which is fine at level 6. Bump `snapshot::FORMAT`. It must be serial or
  deterministic per cell, like the rest of the sim.
- **Verdict: yes.** Of everything here, this gains the sim the most, and it
  is the work already planned for sediment composition. Do it as that work.

### 3. Fields on the GPU, with quadtree tiles on a cube sphere

Take render geometry off the simulation mesh. Each keyframe uploads the
per-cell fields (elevation, colour and height code, coast weights, glow,
later layer and life data) as GPU storage buffers: 41k cells × a few floats.
A **lookup cube map**, built once per mesh level, stores the three
simulation cells and barycentric weights for each texel. `refine.rs` already
computes the same table per vertex, domain warp included. The vertex shader
reads the cells through the lookup and displaces a **CDLOD quadtree of
tiles** on a cube sphere: tiles split near the camera and merge far away,
with morphing between levels so no pops are visible. DESIGN.md already
names this ("sphere tiles (quadtree on a cube sphere)").

- **Gains:**
  - **No vertex budget.** Geometry density follows the camera, from 60 km
    tiles at globe view down to tens of metres at the closest zoom. Below
    the data resolution, the shader's fractal ridges become real
    displacement, so mountains have real silhouettes and the sun casts
    shadows across valleys.
  - **Smoothing moves to the GPU** (open item 14). Upload two keyframes and
    blend them in the vertex shader with the minimum-jerk weight. The CPU
    smoother thread and the per-frame vertex rebuild go away, which removes
    a source of frame hitches (see the motion-feel notes).
  - **Layers are cheap.** Switching layers changes which buffer the shader
    reads, not the vertex arrays.
  - **A clean slot for the focus patch** (option 4): a patch is a
    higher-resolution texture that overrides the lookup inside its bounds.
- **Cost:** a custom Bevy material and vertex shader, a tile quadtree with
  frustum and horizon culling, and moving the work in `prep.rs` (colour,
  coast fix, glow) into shader code or a small compute pass. Normals come
  from the displaced height in the shader. Flow particles and the camera's
  ground height still read the CPU-side cells.
- **Verdict: yes, and it comes first:** options 4, 5 and 6 all build on it.

### 4. The focus patch, plus terrain amplification

This is already planned (DESIGN.md "Map"): a regional simulation (for example
512² at 5–10 km) under the camera. Erosion is forced from the global mesh at
the patch edges and seeded by upsampled elevation. It runs Braun–Willett at
patch resolution, so close-ups get real river networks, valleys, deltas and
coasts.

Below the patch, add **terrain amplification**: procedural detail shaped by
the simulation, not plain noise. Examples are erosion-aware noise (gullies
that follow the patch's flow directions), drainage-aligned ridges, and
strata terraces from the layer stack. It is labelled visual only, like
today's shader detail.

- **Rule:** the patch must never feed back into the global sim. If it did,
  where the camera looked would change the planet, and replays from seed
  plus action log would break. It is a pure function of global state,
  region and patch seed, so the same view always looks the same.
- **Optional, later:** the patch is the one place where local volumetric
  data is affordable (512² × 64 layers). That allows a **diorama mode**:
  a cut-out block of the region, with strata on its sides, the water table and
  caves in karst. Here voxels buy something a heightfield can't. It is
  a viewing mode, not the main map.
- **Verdict: yes**, after option 3.

### 5. Life as things, not tints

This is the direction the owner chose (life-centred play) and the biggest
gain in "sense of place" per unit of work. None of it depends on voxels.

- **Biome splatting (globe and mid zoom):** the shader mixes a few ground
  textures (forest, grass, scrub, mat, reef, kelp) by weights that come
  from lineage traits and density in each region: photosynthetic land life →
  canopy, pigment → colour (dark, purple or pale life stays that colour),
  water need → sparse or dense cover. Sea life tints shelves and blooms.
  It is a few more per-cell fields in option 3's buffers, interpolated to
  pixels, so the 500 km ecoregions don't show as hexagons.
- **Instanced flora and fauna (close zoom):** GPU-instanced impostors or
  low-poly meshes scattered by density. A deterministic hash of position
  and lineage chooses which lineage stands where. Shapes are generated from
  the lineage's `form` vector and innovations: height, branching, a shell or
  exoskeleton, colour from `pigment`. Herds or swarms are particles drifting
  along wind and terrain. Clicking one opens the lineage's bestiary entry.
  This also gives later player actions on life (Luau rules) something to
  target.
- **Life changes the land you can see:** reefs as coral patches, marsh and
  mangrove fringes (already in the coast plan), coal swamps as dark
  wetlands, desert crusts where life is thin.
- **Verdict: yes**, starting with the splatting. It can begin on today's
  renderer with a few more per-vertex fields, but it looks far better once
  fields are sampled per pixel (option 3).

### 6. Weather you can see

Clouds from the climate's humidity, rain and wind fields. As a first step,
a 2D cloud layer: a shell above the surface with a density texture advected
by the winds and drawn in the existing atmosphere pass. Ray-marched
volumetric clouds can come later. Storm tracks, monsoons and the
desert belts then show up on the globe and change visibly when the knobs
move.

- **Verdict: worth doing**, small to medium cost, independent of the rest.

### 7. Other approaches considered

- **Ray-marching the heightfield** in the fragment shader (no mesh at all).
  It gives perfect detail at any zoom, but it is costly at high resolution,
  works poorly with Bevy's PBR and shadows, and fights the atmosphere pass.
  CDLOD (option 3) gives most of the gain more simply.
- **A stylised hex or tile board** (a strategy-game look). It is very
  readable for targeted actions but works against the physical, continuous
  look. Better kept as an overlay for choosing targets than as the main
  view.
- **Adaptive simulation mesh** (variable density, moving particles): see
  `docs/mesh-and-tectonics.md`. That makes the sim more flexible, but players
  don't see it; options 3 and 4 give the visible detail much more cheaply.
- **Point-cloud or splat rendering of cells** (Gaussian splats): good for
  scanned scenes, wrong for a heightfield we fully control.

## Finer grain: rock types, and detail you can come back to

Two wishes: terrain shaped by local geology at finer scale than a cell, and
being able to zoom out, let time run, zoom back in and see *the same place,
changed*, without keeping fine data for the whole planet.

**Principle: store the cause, regenerate the effect.** Fine detail is a
deterministic function of the coarse state at time *t*, a small per-cell
geology record and the seed. Coordinates are fixed to the crust, not the
globe. Nothing fine is stored. Because the coarse state evolves, the
regenerated detail evolves with it.

### Tier 1 (sim state): a geology record per cell

It rides with `Crust`, so it moves with the plates, is saved, and is
deterministic. About 64–128 bytes per cell:

- **Layer stack** (option 2): material, thickness and age per layer.
- **Deformation:** fold strike (a direction in the rest frame) and
  cumulative shortening, added to from the convergence direction at
  collision and subduction boundaries; rift direction and stretching
  at spreading ones; flags for sutures and faults.
- **Magmatism:** a count and seed for granite plutons (arcs, collisions) and
  basalt floods (plumes), and an intrusion age.
- **Metamorphic grade:** the deepest burial the column has reached, so
  mountain roots surface as schist and gneiss once eroded down to.

This is where the simulation gains, at cell grain:

- **Erodibility** comes from the exposed rock as well as roots (shale soft,
  granite and quartzite hard). Hard caps and soft valleys then emerge in
  the global terrain.
- **Weathering** depends on rock type: fresh basalt draws down CO2 several
  times faster than granite, so flood basalts and uplifted arcs change the
  climate, as on Earth.
- **Soil fertility:** phosphorus comes from the rock (it feeds the planned
  nutrient cycles).
- **Resources** for later lore and actions: coal, evaporite, ore bodies.

Plates must still never read this record (`tests/predictable_plates.rs`).
Bump `snapshot::FORMAT`. Copying a larger `Crust` in each step's rest-frame
rebuild costs ~4 MB of copying at level 6, which is fine. Nearest-cell
resampling will sometimes duplicate or drop a stack, as it does other
crust fields today.

### Tier 2 (generated): a geological map below cell size

Generate `rock(x) = f(rest-frame position, the cell's geology record, the
current surface height, seed)`, interpolated between neighbouring cells:

- Fold the layer stack sinusoidally along the strike, with amplitude set by
  shortening. Then compare the current land surface with the folded layer
  depths to decide which layer outcrops. This gives banded outcrops like a
  real geological map: zigzag ridges where hard layers crop out, as in
  ridge-and-valley country.
- Plutons are noise blobs (granite domes), flood basalts are stepped
  plateaus, rifts get dikes along their direction, and carbonates get karst
  pits.
- Erodibility per point then shapes the amplified relief, so the
  procedural detail follows the rocks instead of generic noise. The shader
  colours cliffs and bare ground by rock, and a Geology layer shows the
  map.

**It changes over time without storage.** The outcrop pattern depends on
where the surface sits in the layer stack. As erosion lowers a region over
millions of years, bands migrate, domes are unroofed and old roots surface.
Come back after 50 Myr and the same folds are there, worn down to different
layers. **Fix the noise to the plate's rest frame** (`Plate::rotation`), so
detail moves with the continent rather than sliding under it (which matters
for motion feel).

### Tier 3 (simulated, regenerated): the focus patch, with history

The patch (option 4) has real local history: river channels, deltas. Keeping
it per region forever doesn't scale. Instead:

- **Landscapes forget.** A patch's start state is wiped out after one
  erosional response time τ (a few Myr at 5–10 km grain; measure it). So
  the patch for time *t* is defined as **a spin-up**: start from tier 2 at
  a canonical epoch (round *t* − τ down to a fixed interval) and run it
  forward with forcing interpolated from coarse keyframes.
- **Same answer whether cached or regenerated.** With the start canonical,
  continuing a cached patch and regenerating it from scratch give the same
  result, so a small LRU cache of recently visited patches is only an
  optimisation. Zoom back after any interval and you see a consistent,
  changed place.
- Spin-up needs coarse keyframes over the last τ. Keep a rolling window
  (`smooth.rs` already keeps keyframes, just a shorter window). Cost: a
  512² Braun–Willett step is milliseconds, and τ/dt is tens to a few
  hundred steps, so a spin-up is well under a second off the main thread.

### What is stored, overall

| Kept | Size (level 6, estimates) |
|---|---|
| Coarse sim state + geology record | ~5–10 MB per snapshot |
| Rolling coarse keyframes for patch spin-up | a few MB |
| Optional history for scrubbing back in time | quantised coarse keyframes, ~1 MB each before compression; sparse (e.g. every 10 Myr), with deterministic replay from snapshots to fill gaps |
| Fine detail | nothing: regenerated |

**Raising global grain** (level 7 = ~60 km, 4× cost) is still possible, but a
per-cell geology record plus generated detail gives much more visible
terrain for the cost. Spend global resolution only where the sim needs it,
which is the variable-mesh question in `docs/mesh-and-tectonics.md`.

## A simulated grand canyon: local geomorphology and metamorphism

Prototype: `crates/sim/examples/canyon.rs` (headless, its own grid, nothing
depends on it). `cargo run --release -p sim --example canyon -- [size] [myr]
[seed]` writes a perspective view and a rock cross-section every Myr.

**What a canyon like this needs:**
- a thick, flat-lying stack of strong and weak layers;
- uplift of the whole region without folding;
- a large river from somewhere wet, crossing a dry plateau;
- a long time (millions of years).

The global sim can supply all of these:

| Need | Global source |
|---|---|
| Layer stack (strong and weak rocks) | the geology record (tier 1): shelf-sea sediments laid down on a continent |
| Uplift without folding | `dynamic_topo`, delamination, isostatic rebound |
| An arid plateau | climate |
| A big river from elsewhere | drainage routing: discharge entering the patch edge |
| A basement of metamorphic rock and granite | the burial record (below) |

**Local model** (each step, 100 m grid):
- uplift;
- priority-flood routing, with the big river entering at the upstream edge;
- implicit stream power, with K set by the rock at the riverbed;
- **slope limits through the layers**: a slope needs Σ dz / Sc(rock) of
  horizontal room, so a strong cap stands as a cliff only as high as itself
  above a weak shale;
- **cliff retreat**, E = v(rock)·S: weak layers retreat faster than the
  strong ones above them and leave platforms;
- diffusion, faster on shales.

Rock is a 3D function in the rock's own frame (it rises with the uplift),
so canyon walls in the view are coloured by the actual layer at each pixel's
height.

**First result** (512² at 100 m, 6 Myr, 0.25 mm/yr uplift, ~475 m³/s
river, seed 1; 217 s on 16 threads):
- At 60% of the way downstream the canyon is 1.15 km deep and 4.8 km wide
  at half depth. The real Grand Canyon is ~1.6 km deep and ~16 km rim to rim.
- It has entrenched meanders and dendritic side canyons, and a schist inner
  gorge where it has cut through the unconformity near the outlet.
- Still to do:
  - Walls are too V-shaped: the cliff-and-slope stairs are weak, and side
    canyons widen too little. Cliffs need undercutting (weak rock below
    a strong ledge pulling the ledge back) and sapping.
  - No sediment: the river carries everything away, so there are no gravel
    bars or alluvial fans.
  - Time is too short at this uplift rate.
  - The view has moiré on the flat plateau, and streaks at the grid edge.
- **Too slow to run live.** The serial priority flood dominates. Options:
  GPU flow routing and erosion (interactive terrain-erosion work in graphics
  research does stream power on the GPU), a coarse-to-fine spin-up (most of
  the history at 400 m, the last Myr at 100 m), or precomputing in the
  background while the camera approaches. Also note: for a canyon, the
  "forgetting time" of tier 3 is the whole incision history (millions of
  years), not a short window. The spin-up must start before the uplift began,
  which the coarse keyframes or snapshots must cover.

**Metamorphism (tier 1, global, cheap).** Per column, track the burial path:
- **depth:** the layers above it plus tectonic thickening (`tectonic_m`);
- **temperature:** depth × geotherm, with the geotherm raised near arcs,
  rifts and plumes;
- **peak conditions:** the maximum pressure and temperature it has reached.

From the peak conditions, set the grade and transform each layer:

| Protolith | Grade: low → high |
|---|---|
| shale | slate → phyllite → schist → gneiss → migmatite |
| sandstone | quartzite |
| limestone | marble |
| basalt | greenschist → amphibolite |
| granite | gneiss |

Partial melting at high grade spawns granite plutons. Near intrusions,
contact metamorphism gives hornfels and marble rims.

Every change raises strength (lower K, higher Sc), which is why basement
gorges are narrow. Erosion and uplift exhume the rocks, so mountain roots
surface as schist. Deformation is stored **per layer**, not per column:
layers laid down after a folding event stay flat. That produces angular
unconformities, as under the strata in the prototype's cross-section.

## Plan: bringing the canyon into the game

The goal: zoom in on any river crossing a plateau and watch a local
landscape carve itself, forced by the global sim. Each phase ships on its
own.

**1. Move the model into the sim crate.** Create `crates/sim/src/patch/`:
- `grid.rs`: regular grid, neighbours, priority-flood routing;
- `geology.rs`: `Rock`, its properties, and a `Column` describing the
  layers;
- `landscape.rs`: the step function.

`examples/canyon.rs` becomes a thin driver. Add tests:
- determinism: the same inputs give the same hash of patch heights;
- a canyon regression: depth and width within a band after a short 128²
  run;
- serial-only float reductions, as in the rest of the sim.

Speed work here:
- a priority flood that uses a plain queue outside depressions (Barnes'
  priority-flood +ε);
- parallel receivers;
- rerouting only every few steps when nothing has changed much.

Target: 2–3× faster than 217 s per 6 Myr at 512².

**2. Inputs from the world.** Add `PatchInputs::from_world(&World, centre,
size, spacing)`. It projects a local tangent-plane grid and fills each node
by interpolating the global cells:
- elevation, plus uplift (`World::uplift`, `dynamic_topo`);
- one-shot player edits: `World::reshape` (branch `interact`) changes
  elevation and crust thickness at once, with no rate. A running patch
  must notice the jump and add the same offset, blended out over its own
  grid, so the player's edit shows up locally too;
- runoff from the climate's precipitation and evaporation;
- sea level;
- **river inflows**: global cells on the patch edge whose drainage goes
  inward bring in their `flow.discharge`;
- **outlets**: where rivers leave the patch, or at the sea.

Rock: until tier 1 exists, **derive** a column from fields that already
exist:
- continental platform → flat strata over basement;
- arc or collision belt (`tectonic_m`, boundary history) → folded
  metamorphic rock and granite;
- ocean crust → basalt.

The derivation is deterministic from cell values plus the seed, so the
patch ships without a snapshot format change.

**3. A patch thread in the app.**
- Start it when the camera drops below an altitude threshold and stays
  over one place (it builds on the camera-dependent time slowing from
  2f61368).
- First version: **spin up under the current forcing** for τ = 4–8 Myr,
  then advance with game time while you watch.
- **Coarse to fine**: most of the spin-up at 200 m on 256², the last
  stretch at 100 m on 512². Expect roughly 30 s or less of spin-up.
- Show progress, and let the canyon visibly grow during spin-up; that's a
  feature.
- Second version: replay forcing from a rolling history of coarse
  keyframes (canonical start epoch, tier 3), so returning to a place gives
  a consistent result.
- Telemetry: `patch_ms` and `patch_myr_s` in `out/viewer.jsonl`.

**4. Rendering the patch.**
- **Shape:** its own Bevy mesh tile laid over the globe, with skirts and
  an edge fade into the globe. Upload ~4 MB per update, at no more than
  2 Hz.
- **Colour:** a surface-rock texture, plus the patch's layer table (layer
  thickness, colour, dip, fold) in a small storage buffer. The shader
  colours walls by height exactly as the example's 3D view does, so cliffs
  show the real strata.
- **Shared code:** the GPU field path (item 14) landed in 45d3eb6. The
  per-cell record is 9 u32 words, documented on `prep::pack_cells`
  (`app/src/prep.rs`). Keyframes sit in 5 slots of one `ShaderBuffer`
  (`Globe::cells`), and the blend slots and weights are in `GlobeUniform`.
  The vertex shader is `app/assets/shaders/globe_vertex.wesl`. The patch
  tile can bind the same buffer and uniform for its edge blend, and adds
  its own material and layer-table buffer. Check with the owner of that
  path before changing it.

**5. Play and UI.**
- A "Geology" map layer.
- A drag-a-line cross-section tool (the example's `section`, in a panel).
- Notices such as "local landscape: 3.2 Myr simulated".
- Clicking a wall names the layer and its age (with the inspect panel
  being built elsewhere).

**6. Model depth, as separate work:**
- undercutting and sapping, for stepped walls;
- sediment transport (gravel bars, fans);
- tier 1's real layer stacks and metamorphism, replacing the derived
  columns;
- GPU routing and erosion if CPU speed stays the limit.

**What the rock-layer design (tier 1) must provide for the patch.** Settle
these while designing the layer stack, so the patch can drop its derived
columns without rework:
- **A point query.** Rock at (position in the rest frame, depth below the
  current surface), interpolated between neighbouring cells, and
  deterministic. The patch, the cross-section tool and the wall shader all
  call it.
- **A per-layer geometry, not just per column.** Thickness plus dip and
  strike, or fold parameters, for each layer, recorded when it was
  deformed. Layers laid down afterwards stay flat, which gives angular
  unconformities.
- **A material table of erosion properties.** For each material: K
  multiplier, steepest stable slope Sc, cliff retreat speed, diffusivity,
  weathering rate and colour. These are the patch's `Props`, kept as knobs
  (`rock.<material>.*`). The global sim uses K and weathering; the patch
  uses all of them.
- **Metamorphic grade per layer** (peak pressure and temperature), with the
  material changing once a threshold is passed (shale → slate → schist …).
  Strength follows the new material.
- **Intrusions as compact descriptors** (granite body seed, size and age;
  dike direction), so the patch and shader can generate them below cell
  size rather than storing them.
- **A small size.** About 8–16 layers per cell, merging similar neighbours,
  so it fits in snapshots and in a GPU layer-table buffer for the patch's
  wall shading.
- **One-shot edits** (impacts, `World::reshape`) remove or add layers at
  the top, so craters expose deeper rock.

**Order and size:**
- 1 and 2 are sim-only, testable headless, and low risk.
- 3 and 4 are the visible payoff and need coordination on the shared
  rendering path.
- 5 follows.
- 6 runs alongside, driven by what the in-game canyons look like.

## Recommendation and order

Ordered to fit the life-centred direction and the motion-feel constraint:

1. **Biome splat fields** on today's renderer: show life on the Terrain view
   by lineage traits. Small, visible right away.
2. **GPU fields + CDLOD tiles** (option 3), with keyframe blending on the
   GPU (retires most of `smooth.rs` and closes item 14). Check frame times and
   motion with `out/viewer.jsonl`, as for earlier viewer changes.
3. **Instanced lifeforms** at close zoom, generated from traits (option 5).
4. **Geology record per cell** (tier 1, including option 2's layer stack) as
   part of the sediment-composition work: rock-based erodibility and
   weathering first, then the cutaway view.
5. **Generated geological map** (tier 2) fixed to the rest frame, driving
   the amplified relief and rock colours.
6. **Focus patch** as a canonical spin-up (tier 3); the diorama mode only if
   the patch proves itself.
7. **Clouds** (option 6) whenever there is room. It doesn't depend on any of
   the above.

Global voxels: no. They'd cost a rewrite of the sim to show features that
don't exist at the scale it simulates. What we would want from voxels is
strata, which option 2 gives as a 2.5D layer stack, and close-up geometry,
which options 3 and 4 give.
