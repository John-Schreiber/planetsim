# Fractal level of detail, with landforms from rock and tectonics

> **Now (2026-12-05):** Open: plan only. It is DESIGN 31's route; its open decisions are L1–L2 in the roadmap. See the [roadmap](../roadmap.md) for order and open decisions.

Status: plan only, no code (2026-12-02). Owner decisions are at the end.
It joins three earlier plans into one path from the globe down to the focus
patch:

- `docs/rendering-and-lod.md`: option 3 (GPU fields and CDLOD tiles), tier 2
  (a generated geological map) and the focus patch;
- `docs/deprecated/rock-to-ground.md` (branch `rock`): the material table in
  `rocks.toml` and regolith;
- `docs/deprecated/tectonic-landforms.md`: strain regimes, generated faults and karst.

The plan doesn't change the work queue.

## The goal

When you zoom in, real detail should appear, not just a softer image. The
detail has to fit the place:
- ridge-and-valley folds where crust was shortened;
- mesas and cuestas on dry, flat-lying strata;
- tilted fault blocks where the crust is stretching;
- cones along arcs;
- dolines on wet limestone;
- rounded hills on shale and tors on granite.

Where the conditions are absent, so is the landform. When the camera crosses
into the focus patch, the patch continues the landscape you were already
looking at; nothing pops.

## Where we are

| Piece | Today | Limit |
|---|---|---|
| Globe geometry | A static refined icosphere of 1.5M vertices (`refine.rs`, `RENDER_VERTEX_BUDGET`), roughly 20 km apart at level 6, displaced by per-cell keyframes on the GPU (`globe_vertex.wesl`) | Its density doesn't follow the camera. Below 20 km the ground is flat facets. |
| Fine detail | `globe.wgsl` `fbm` / `coast_fbm`: octaves fade in by pixel footprint. Bump-mapped ridges, fractal coasts, snow and rock on slopes. | Shading only: no silhouettes and no shadows. The same noise everywhere, scaled by height. It doesn't know rock or tectonics. Fixed to the globe, not to the plate. |
| Focus patch | `patchview.rs`: below 0.015 radii (~95 km) and after a 1.5 s dwell, a 256² × 200 m patch is cut (`Patch::from_world`) and spun up. It is drawn as its own unlit mesh in a hole in the globe (`focus`). | Its starting relief is its own two-octave noise (`landscape.rs` `from_world`), so it pops in. It has three settings (`setting_at`). |
| Noise | Rust `sim::noise::Noise` is gradient noise. WGSL `noise.wgsl` is pcg3 value noise. | The two sides can't compute the same height. |
| Camera, picking | Read the coarse cell heights on the CPU | Would disagree with any detail drawn as geometry |

## The design in one paragraph

Height at any point is **coarse height + Σ bands**. The coarse height is
today's keyframe-blended cell elevation. Each band is a fractal octave range
whose *character* comes from a small per-cell **landform record**. That
record holds:
- weights for each landform (folds, fault blocks, mesas, volcanic, karst,
  generic);
- a strike direction in the plate's rest frame;
- the surface rock;
- a roughness scale.

All of it is derived from sim state and blended between cells and keyframes
like every other field. One function, `detail::height(dir, record, seed,
footprint)`, is written once in WGSL for the GPU and once in Rust (the twin)
for the camera, picking and the patch seed. A parity test keeps the two
together. Octaves coarser than the vertex spacing become real displacement
on CDLOD tiles. Finer octaves are normal-only shading down to the pixel. The
patch starts from the same function, so its first frame matches what was on
screen, and then the simulation takes over.

```
sim state ──► landform record per cell (derived, blended by keyframe)
                      │
      ┌───────────────┼──────────────────────────────┐
      ▼               ▼                              ▼
 GPU: CDLOD tile   GPU: fragment normal         Rust twin: camera ground,
 displacement      octaves (sub-vertex)         picking, patch seed, tests
 (octaves ≥ vertex spacing)                     (same function, f32)
```

## Rules the detail must keep

These come from the earlier docs and the memory notes. Every phase is tested
against them.

1. **It never feeds back.** Nothing in `crates/sim` outside the patch reads
   the detail, and plates never read the landform record
   (`tests/predictable_plates.rs`). Where you look never changes the planet.
2. **It is a pure function** of (rest-frame position, landform record, seed,
   footprint). The same place at the same time always looks the same, and a
   reload looks identical.
3. **Zero mean per cell.** Over a cell's area, the bands average to zero
   within a tolerance, so hypsometry, sea level and coasts at globe scale are
   unchanged. A fault block raises one side and lowers the other. A mesa
   field carves canyons down from the cell height and doesn't build mesas up
   from it.
4. **Fixed to the plate's rest frame.** Noise is sampled at
   `Plate::rotation⁻¹ · dir`, so mountains move with their continent and
   don't slide underneath it (motion feel). Across a plate boundary the two
   frames are blended by the cells' weights, a visible seam that is in the
   right place.
5. **Continuous in zoom and time.** Octaves fade in by footprint, never
   switch on all at once. CDLOD tiles morph between levels. Landform weights
   move only with the keyframe blend (minimum-jerk). There are no discrete
   swaps and no pulses (`viewer-motion-feel`).
6. **Rivers stay in valleys.** Generated relief is damped toward the global
   river reaches (`sim::render::rivers`) and carves a valley profile along
   them. A river never climbs a generated ridge.
7. **Slopes respect the rock.** A band's local slope is capped at the
   surface rock's Sc (from `rocks.toml`). Shale can't stand in cliffs;
   granite and basalt can.
8. **One source of truth for each fact.** Rock comes from the same outcrop
   function the patch and the cross-section use (tier 2). Strike and regime
   come from the same strain record that tectonic-landforms A2 will own.
   Until those exist, the proxies (below) are named as proxies and replaced,
   not doubled.

## The bands

Sizes assume an Earth-sized planet at level 6 (cells ~110 km). The camera
reaches 0.004 radii (~25 km up), where a pixel at 4K is ~5–10 m near the
centre of view.

| Band | Wavelength | What it carries | Drawn as |
|---|---|---|---|
| 0 | ≥ 110 km | Cell elevation (sim) | Tile displacement (today's blend) |
| 1 Province | 110 → 8 km | Fold ridge trains, fault blocks and rift shoulders, volcanic edifices, transform valleys, valleys along global rivers | Displacement |
| 2 Landscape | 8 km → 300 m | Rock-controlled erosion texture: ridged spurs and gullies (stronger on hard rock), mesa caps and benches, cuestas and hogbacks over dipping beds, scarps, doline fields | Displacement where the tile is dense enough, otherwise normals |
| 3 Texture | 300 m → pixel | Talus fans, joint blocks, bedding grooves, karren, dune ripples (later) | Normals and colour only, never geometry |

Bands 1 and 2 are what the focus patch replaces with simulation inside its
square. Band 3 stays on top of the patch too.

**Fractal LOD.** For a point at footprint φ (metres per pixel), the octaves
with wavelength > k_v · vertex spacing displace the tile, those between that
and ~2φ shade the normal, and finer ones are dropped. Each octave fades over
one octave at both limits, as `fbm` already does, so no octave ever switches
on all at once. Tile vertex spacing follows camera distance (CDLOD), so the
displaced range grows smoothly as you zoom.

## The landform record (per cell)

Derived on the sim thread at each keyframe, as `prep::pack_cells` already
does. It goes in its own storage buffer beside `cell_data`, five slots
deep, blended with the same `slots` and `weights`. No per-vertex attributes:
the handover measured those as costly.

| Word | Content |
|---|---|
| 0 | Gate weights, unorm8×4: folds, fault blocks, mesa/strata, volcanic |
| 1 | Gate weights, unorm8×4: karst, transform, generic roughness scale, spare |
| 2 | Strike, unit vector in the rest frame (snorm16×2 on the tangent plane, rebuilt to 3D in the shader). Strike is axial (v and −v are the same line), so the sign is fixed per plate before packing, or blending two cells can cancel it to zero |
| 3 | Surface rock id (u8), second rock id (u8), rock mix (unorm8), plate id (u8) |
| 4 | Drainage: downhill direction toward the cell's receiver (snorm8×2 on the tangent plane), log discharge (unorm8), incision/concavity (unorm8; see "Directional detail and cavity") |

Plate rotations go in a small buffer (one mat3 per plate, updated each
keyframe). Rock ids index a material buffer built once from `rocks.toml`:
Sc, a hardness/ridged factor, terrace step, colour and roughness.

### Gates: when each landform appears

Each gate is a smooth 0–1 weight. It is never a hard switch, so cell borders
don't show. Today's proxies come first; the source that replaces them is
named where there is one.

| Landform | Gate (proxy now → later source) | Shape |
|---|---|---|
| Fold ridges (ridge and valley) | Continental and (converging boundary within ~2 cells, or `tectonic_m` > 40 km), × sedimentary cover → A2 shortening in the strain record | Anisotropic ridged noise stretched along strike, ~3:1 to 8:1. Hard layers make ridges (outcrop function). Wavelength 5–15 km. Plunging fold noses where the gate fades. |
| Fault blocks, rifts | Continental cell at a `Spreading` boundary or with thinning crust → A2/A3 extension and the B1 fault generator | Tilted blocks: sawtooth across strike, at the spacing for the regime. Polarity per domain. Rift shoulders up and axis down (zero mean). Scarps tapered at fault tips. |
| Mesas, buttes, benches | `Setting::Platform`, × aridity (low runoff), × height above base level → tier 1 layer stack | Terracing: height quantised at the strata contacts (`STRATA` thicknesses), with risers as steep as the cap's Sc and treads graded. Canyons cut down from the cell height along drainage noise. |
| Cuestas, hogbacks | Platform with a regional dip (the patch already applies 0.003) → tier 1 per-layer dip | Asymmetric ridges: a gentle dip slope and a steep scarp, across the dip direction |
| Volcanic | Near a plume, or on the overriding plate 100–250 km behind a subduction or arc boundary → tier 1 magmatism record | Cones at ~40–70 km along the arc (a jittered grid in the rest frame), calderas on the largest, shields at plumes, stepped flood-basalt plateaus |
| Karst | Platform limestone at the surface (outcrop function), × runoff × temperature → C1 carbonate stock and karst fraction | Doline fields (cellular noise pits, zero mean), towers and cockpits in humid tropics. Surface drainage noise damped. |
| Transform valleys | (none until A1) → A1 `Boundary::Transform` | A linear trough along strike, with offset ridges |
| Generic | Always on, scaled by height and rock (today's rule) | Today's ridged `fbm`, but with ridgedness and amplitude from the rock |

**Rock in every gate.** The surface rock's material entry sets band 2's
amplitude (relief the rock can hold), its ridged-versus-rounded mix and
the slope cap. So the same fold gate gives sharp ridges in quartzite and
rolling hills in shale.

**Where the rock comes from.** First, the patch's `Geology::rock(x, y,
depth)` for the cell's setting, evaluated at the surface. That is tier 2's
outcrop map in its smallest form, and the twin calls it directly. The GPU
needs a small port of the three setting columns (or of their tier 2
successor), and the parity test covers it. After tier 1, the layer stack
replaces the settings and both sides read the stack.

## Rendering

**CDLOD tiles on a cube sphere** (option 3 of `rendering-and-lod.md`),
replacing the static refined mesh:
- Six faces, each a quadtree. One shared 33×33 grid mesh, instanced per tile
  with (face, offset, size, morph range).
- The vertex shader projects to the sphere, locates the three sim cells, and
  reads `cell_data` and the landform buffer.
- Cell lookup: a cube-map texture built once per mesh level. Each texel
  holds three cell ids and barycentric weights, with the warp `refine.rs`
  already computes. The lookup's texel size limits only the blend, not the
  detail.
- Selection by distance with hysteresis, plus frustum and horizon culling.
  Morph to the parent's grid over the outer 30 % of each level's range.
- **Precision.** Below ~1 km tiles, compute positions relative to the tile
  centre (camera-relative) to keep f32 error under a centimetre. Noise
  domains use the rest-frame position split into a tile-origin part and a
  local part, to avoid banding at high octaves.
- **Normals.** The vertex normal comes from the coarse gradient plus the
  displaced bands, by central differences of the same function (4 extra
  evaluations of the displaced octaves only). The fragment shader adds the
  normal-only octaves analytically (value noise with derivatives).
- **Coast.** The land/sea test uses the final displaced height, so the
  coastline in geometry and the fractal coast in shading are the same line.
  `coast_fbm` becomes band 2 detail near sea level.
- **The flat map** keeps today's static mesh (no detail is needed at map
  scale). The globe uniform's map blend stays on that path.

**Budget** (owner's screens: 4K at 60 Hz): ≤ 2.5 ms of GPU time for tile
vertices plus detail at the closest zoom. That is about 250–400 visible
tiles × 1089 vertices, at roughly 20 displaced octaves plus gates. Check
`slow_frames` in `out/viewer.jsonl` with a scripted zoom sweep before and
after each phase.

## Directional detail and cavity

Three additions taken from an outside guide to detail driven by the
simulation (owner, 2026-12-04). The rest of that guide was already here or
didn't fit: it assumed 1–10 km cells (ours are ~110 km), shaded with
screen-space `dpdx` normals (ours are analytic), and turned noise by a
per-pixel angle, which breaks on the sphere.

**1. Gullies and rills along the drainage.** `fbm_recipe`'s `erode` already
gives gullied slopes with smooth floors, but the gullies have no direction.
Band 2–3 adds rills that run downhill:
- Direction from word 4 (toward the receiver), strength from log discharge ×
  bedrock exposure (low regolith, from the ground words) × slope.
- **Built the sphere-safe way** (`sea-and-sky.md`, "A trap on the sphere"):
  the `crests` bank of fixed world-direction trains, weighted by how close
  each lies to the downhill direction, with no time term. It does **not**
  rotate the noise coordinates by a per-pixel angle (`rotate_2d(uv, θ)`):
  where the angle bends, neighbouring pixels land far apart in noise space
  and the pattern shears. Fold ridges along strike (phase 4) use the same
  bank.
- Fade by the length of the blended direction: across a divide two
  receivers point apart, the blend goes to ~0, and the rills fade out
  there instead of picking a random direction.
- Zero mean and rule 6: rills cut in and the band stays zero-mean per cell,
  so they never redirect a global river.

**2. Cavity shading.** An ambient-only darkening term from incision and
concavity (word 4, plus the local curvature of the displaced bands where
the tile has them). Gorges keep their shadow contrast against bright ridges
when seen from orbit. The sun term is untouched, so it can't double the
shadows the relief already casts. It is cheap and needs no tiles: a first
version can use today's per-vertex fields on the current mesh.

**3. Roughness from exposure and age.** Fresh bedrock, scarps and young
faults are less rough (sharper sun highlights). Deep regolith and old ground
are rough and matte. This goes in the material roughness of phase 5, scaled
by bedrock exposure and age, not as a separate rule. Rivers get a glint
only from `sim::render::rivers` reaches, never from a discharge threshold
on whole cells.

Not taken: switching the globe to Bevy's `Atmosphere` and physical-unit
lighting (sun in lux, `Exposure`). The globe and its atmosphere shell use
their own materials, not `StandardMaterial`, so a Bevy environment light
would not reach them. Moving to physical units would re-tune the bloom
threshold and every brightness, so it would be its own decision, not part
of this plan.

## The Rust twin

`crates/sim/src/detail.rs`, viewer-facing, never called by the sim's own
step:
- `fn landform_record(world, cell) -> LandformRecord`: the gates above.
  `prep` packs this record for the GPU, so both sides start from one
  derivation.
- `fn height(dir, records, weights, seed, footprint) -> f32`: the bands, in
  f32, with **a value noise matching `noise.wgsl` bit for bit** (pcg3, the
  same quintic). It is new beside `sim::noise::Noise`, which stays as it is
  for the sim.
- Callers:
  - camera ground clamp (one sample per frame);
  - `pick::surface_under` (a few samples per frame, refining the ray hit);
  - the patch seed (65k samples on the patch thread, ~50 ms);
  - headless tests and the `detail` example.

**Parity.** `examples/detail_parity.rs` runs the WGSL in a wgpu compute pass
over 10k points × a set of records, and compares with the twin. The pass
bar is |Δh| < 0.5 m and the gates must match. Run it by hand and in
`scripts/crossplatform.ps1`. It needs a GPU, so it isn't a `cargo ftest`
test.

## The focus patch takes over

- `Patch::from_world` seeds `h` from `detail::height` at the patch's
  footprint, bands 1–2 only, replacing its own two-octave noise. The first
  frame then matches the tiles.
- The patch geology follows the record:
  - `setting_at` widens to the gate set (Fold, Rift, Mesa, Volcanic, Karst);
  - strike and dip come from the record, so folds in the patch line up with
    folds on the tiles outside it.
- Fault gates add the B2 fault-uplift term from `tectonic-landforms.md`,
  driven by the same fault set the band 1 shape uses, so scarps grow where
  they were drawn.
- **Hand-over without a pop:**
  - the patch fades in over ~2 s from the tiles' height, which is identical
    at t = 0;
  - its edges blend into the tile detail over the outer ~8 % of the square,
    so the hole and skirts go away;
  - during spin-up the landscape visibly turns from generated to simulated,
    which is the "watch it carve itself" payoff.
- The patch exports its heights as a texture that the tile shader samples
  inside the focus square. That replaces the separate unlit mesh, so the
  patch gets the same lighting and band 3 detail as everything else.
  *This is planetsim-24's code: coordinate before touching it.*

## Phases

Each phase ships on its own and is checked headless first, then by frame
telemetry, then by the owner on screen.

**0. Shared noise and the twin's skeleton.**
- A Rust port of `noise.wgsl` (`detail::vnoise`, f32).
- The parity harness, with today's generic `fbm` as the first function under
  test.
- A baseline zoom-sweep recording.
- *Built 2026-12-05 (branch `lod-phase0`):* `crates/sim/src/detail.rs`
  and the app test `detail_parity`; see
  [LoD as an optimization](lod-optimization.md#phase-by-phase). The
  harness is an app test, not `examples/detail_parity.rs`: the app's
  tests can make a headless wgpu device, and the shader functions are
  cut from globe.wgsl itself. Parity is within the GPU's texture filter
  precision (~3e-3), not bit for bit.

**1. CDLOD tiles with today's look.**
- Tiles replace the static refined globe mesh. No new detail: band 0 only,
  and the fragment shader is unchanged.
- Check: the same image within noise at fixed views; `slow_frames` no worse;
  no visible morph pops in a zoom sweep.
- This also retires `refine.rs` for the globe; the map keeps it.

**2. Fractal LOD, generic.**
- Today's ridged `fbm` moves into the twin and the tile shader as displaced
  octaves above the vertex spacing, with normals below it.
- Rest-frame anchoring through plate rotations.
- Zero-mean correction, rivers in valleys, coast from the final height.
- Camera ground and picking use the twin.
- Tests:
  - zero mean per cell (sampled);
  - determinism hash;
  - the rest-frame test (rotate a plate, and the detail moves with it);
  - the predictable-plates test unchanged.
- **First visible payoff:** silhouettes and shadows on every mountain range.

**3. The landform record and the first rock-driven bands.**
- `landform_record` with the proxies, packed in its own buffer.
- The material buffer from `rocks.toml`. This needs `rock` phase 1 merged.
  Until then, the old 12-rock `Props` with an Sc and a hardness.
- Band 2 amplitude, ridgedness and slope cap per rock.
- A **Landform map layer** showing each cell's dominant gate and strike
  ticks, so the conditions are visible and checkable. It is drawn as
  engraved-plate line art (feel-and-look).

**4. Landforms, one at a time.** Each one adds:
- a gate;
- a shape in the twin and the WGSL;
- a headless hillshade test from the twin: `cargo ex detail -- <lat> <lon>
  <km>` writes a PNG of a window at a known world place, as `canyon` does.

The order runs from best supported by today's state to least:
1. mesas and benches;
2. fold ridges;
3. volcanic;
4. cuestas;
5. karst;
6. fault blocks (proxy first, then the B1 generator once tectonic-landforms
   A1–A2 land);
7. transform valleys (after A1);
8. drainage rills (word 4, the `crests` bank; see "Directional detail and
   cavity"). Test: on a hillshade of a known slope, rills run within 20° of
   the receiver direction, and none show across a divide.

**5. Rock on screen.**
- The outcrop rock id drives colour and roughness from the material table
  (rock-to-ground §4a, low sheen).
- Roughness also scales with bedrock exposure and age: fresh rock is less
  rough, old regolith matte ("Directional detail and cavity", item 3).
- The cavity term on ambient light (item 2), unless it already landed early.
- Strata bands on steep slopes from the column at that height.
- Band 3 normal patterns per material: joint blocks, bedding grooves, scree
  speckle, karren.

**6. Patch hand-over.**
- The seed comes from the twin, with the widened settings and fault uplift.
- The cross-fade and edge blend.
- The height texture replaces the separate patch mesh (with planetsim-24).
- **Patch as a change from its seed** (from
  [lod-optimization.md](lod-optimization.md)): the patch stores its erosion
  as a delta on the heights it was seeded from, and land and sea are
  decided on the final height against the live sea level, so the patch,
  tiles and sea never disagree as isostasy and sea level move.
- **Bigger patch (owner 2026-12-05, roadmap V3):** the patch size is a knob,
  default 102 km (512² × 200 m, up from 51 km). Spin-up is coarse to fine:
  seed from the twin at 256² × 400 m, spin up at today's cost, refine to
  512² × 200 m (`Patch::refine`) and run the last ~1 Myr at full detail.
  Because the seed already matches the tiles, the coarse stage only has to
  carve, not build relief. The cross-fade and edge blend are shares of the
  half width, so they scale with the knob. Costs and the other options are
  in [frame-4k](../frame-4k.md#bigger-focus-patch-documented-not-built-owner-2026-12-04).

**7. Later, from other plans:**
- tier 1 layer stacks replace the setting columns, behind the same outcrop
  call;
- the A2 strain record replaces the fold and fault proxies;
- glacial forms (cirques, U-valleys where ice cover has been long-lived);
- dunes once rock-to-ground phase 7 gives sand and wind.

## Tests and measurements

| Check | How |
|---|---|
| Determinism | Hash of the twin's heights over a fixed set of points and records |
| Zero mean | Mean of bands 1–2 over 4k points per cell, below 2 % of band amplitude, over 200 random cells |
| Slope cap | 99th-percentile slope per rock ≤ its Sc × 1.1 |
| Seams | Height and normal jumps across tile edges, cell edges and plate boundaries, below a bound, on a sampled grid |
| Gates | Scenario checks: a stopped collision shows folds; a dry platform shows mesas; an ocean shows none of them; a fresh rift shows blocks (after A2) |
| Parity | `detail_parity` (GPU): heights within 0.5 m, identical gates |
| Sim untouched | `tests/predictable_plates.rs` and the sim test suite unchanged; no snapshot format change until tier 1 |
| Motion | Scripted zoom sweep (25 km → globe and back) with frame-to-frame image difference: no spikes from octave or tile changes; `slow_frames` per phase in `out/viewer.jsonl` |
| Look | A fixed set of views per phase as PNGs in `out/`, and a play build for the owner |

## Risks

- **GPU cost at 4K.** Gates multiply the work per vertex. Each landform
  shape skips work when its gate weight is ~0, and only the top two gates
  per vertex are evaluated.
- **WGSL/Rust drift.** The parity harness is the only guard. Keep shapes
  small, branch-light and table-driven, so the port stays mechanical.
- **Plate-boundary seams.** Blending two rest frames can smear detail along
  a boundary. If it looks wrong, take the dominant plate's frame per vertex
  and accept a crisp seam. That reads as a fault, which is true.
- **Shared GPU path.** `GlobeUniform` is declared three times; new data goes
  in new buffers, not the uniform. `cell_data` layout and `patchview.rs` are
  shared with other sessions, so check before changing them.
- **Proxies mislead.** A fold proxy could draw folds the sim never made.
  Keep proxies conservative (low weight), name them in the Landform layer's
  legend, and delete each one when its real source lands.

## Owner decisions (2026-12-02)

- **The detail runs on the GPU, with a Rust twin** and a parity test, as
  described above. CPU-generated tile heightmaps are not used.
- **Proxies now.** Folds, mesas, volcanoes and karst appear from today's
  fields, labelled as proxies in the Landform layer. Each proxy is replaced
  when its real source lands (tectonic-landforms A2, tier 1).
- **Plan only.** Nothing is built until the owner says so.

## Still open

1. **Patch hand-over.** Should the cross-fade and the patch drawn inside the
   tiles replace today's pop and separate mesh (phase 6)? This touches
   planetsim-24's viewer code. *Decided 2026-12-05 (owner): yes, and the
   bigger patch is built with it (phase 6).*
2. **Merge order.** Phase 3 wants `rock` phase 1 (`rocks.toml`) on master.
   Merge it first, or use the old `Props` table and switch later?
3. **Cavity shading early?** It needs no tiles. Should a first version go on
   today's globe mesh now, or wait for phase 5?
