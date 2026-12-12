# Procedural 3D organisms from the specimen plate grammar

> **Now (2026-12-06):** Open: plan only, no code. Feeds **G5** (`DESIGN 37`
> close-up 3D vegetation, reefs and articulated fauna) and **U2** (optional 3D
> specimen turntable in the field guide and companion window). See the
> [roadmap](../roadmap.md) for order and open decisions.

## The idea in one line

Every lineage already has one deterministic visual specification — its body
plan (`sim::bodies::FRAMES`, `data/bodies.toml`, `rules/bodies.luau`), trait
marks (`sim::bodies::MARKS`), and descriptive words (`sim_lore::look::Look`,
`data/habitus.toml`) — which today drives the field guide text and the 2D
engraved specimen plates (`crates/sim-lore/src/plate.rs`). This plan lifts the
**same** procedural frame-and-mark grammar into 3D so that:

1. **One source of truth:** the name, the field guide prose, the 2D engraved
   plate, a 3D turntable specimen, and the 3D close-up stands and fauna on the
   planet all read the exact same resolved blueprint and agree on silhouette,
   proportions, colours, and uncanny marks.
2. **Same procedural method:** `plate.rs` composes 2D SDFs (`capsule`,
   `ellipse`, `smin`), tapered strokes, and named anatomical anchors (`head`,
   `tail`, `back`, `hands`, `tips`, `stem`, `ground`) so any mark attaches to
   any frame. In 3D, a hybrid **3D SDF + swept-part** builder produces clean,
   watertight meshes with the exact same `Anatomy3D` anchors — keeping Earth
   out of the loop so feathered plants, multi-eyed bells, and hexapod striders
   build automatically.
3. **Pure, deterministic, headless:** mesh generation lives in `crates/sim-lore`
   (or a zero-Bevy sibling crate `crates/sim-mesh`) using `sim_core::rng::Rng`
   and `DetMath`, never touching simulation RNG streams and runnable headless
   for tests, golden checks, and companion-app export.

## What exists today

| Piece | Where | Role |
|---|---|---|
| Body frames & marks | `crates/sim/src/bodies.rs` | 29 named `FRAMES` (6 microbe, 9 producer, 14 animal) with bounded numeric parameters, ~35 `MARKS`, genus-seeded weighted rendezvous selection (`bodies::choose`). |
| World-specific plans | `crates/sim/data/bodies.toml`, `rules/bodies.luau` | Authored Earth-like plans plus per-world strange plans and uncanny marks (`many_eyes`, `extra_head`, `maw`, `mouths`, `lure`, `tendrils`). |
| 2D engraved plates | `crates/sim-lore/src/plate.rs` | Pure SDF + stroke `Sketch` with `Anatomy` anchors; renders paper, off-register watercolour wash, and cross-hatched ink. |
| Producer look & stands | `crates/sim-lore/src/look.rs`, `stand.rs`, `data/habitus.toml` | Deterministic adjectives → height, crown shape, openness, clumping, colour, gloss, and canopy/ground/climber/crust layer. |
| Current in-world stand-ins | `app/src/render/fauna.rs`, `noisetex.rs` | Baked plate-style glyph sprites for animals and baked canopy/bloom tiles for vegetation (`DESIGN 30`). |

## Architecture

```
sim::bodies::choose + sim_lore::look::Look + lineage hue/pigment
                         │
                         ▼
               BodyBlueprint (one resolved struct)
              ┌──────────┴──────────┐
              ▼                     ▼
     plate.rs (2D)          mesh3d (3D, headless)
   Sketch + Canvas        Sketch3D + Anatomy3D
   → RGBA8 plate          → MeshData (LOD0/1/2 + anim weights)
                              ├──► specimen.wgsl (engraved 3D turntable)
                              └──► instanced brdf.wgsl (in-world G5 stands/fauna)
```

### 1. Shared `BodyBlueprint` (no drift between 2D and 3D)

Factor parameter resolution out of `plate.rs`'s `Ctx` into a shared
`BodyBlueprint` struct in `crates/sim-lore`:

- chosen `frame: &'static str` and resolved numeric parameters (sampled once
  from the genus hash RNG);
- active `marks: Vec<&'static str>` (from plan + lineage traits);
- `Look` / `Habitus` parameters and resolved primary/secondary linear colours;
- `body_size` (log10 kg), `habitat`, and `genus_seed` / `species_seed`.

Both `plate::render` and `mesh3d::build` take `&BodyBlueprint`. A unit test
verifies that every entry in `sim::bodies::FRAMES` and `sim::bodies::MARKS` is
handled by both builders (no silent fallbacks or hand-synced lists).

### 2. Hybrid 3D Geometry Builder (`Sketch3D` + `Anatomy3D`)

Pure voxel/SDF meshing blurs thin structures (grass blades, fern leaflets,
insect legs, antennae, fins, feathers), while pure swept tubes look rigid on
organic torsos and bells. A small **hybrid builder** covers all 29 frames with
four deterministic primitives:

1. **Smooth-blended 3D SDFs (`smin` of capsules, ellipsoids, cones, domes):**
   meshed via fast **Surface Nets** on a compact local grid (`20³`–`40³`,
   LOD-scaled) with analytic SDF gradient normals. Used for organic cores:
   `chain`, `quadruped` torso/head, `biped` torso, `cephalopod` mantle, `bell`
   dome, `cushion` mounds, `colony` spheres, `cells`.
2. **Swept generalized tubes (tapered, curved, optional ribbing/segmentation):**
   used for `branching` trunks/limbs, `palm` trunks, `column` ribbed stems,
   `worm`, `serpent`, `stalk`, `arthropod` legs/antennae, `tentacles`, `tails`,
   and `lure` stalks.
3. **Lathed / spiral revolution shells:**
   used for `shell` (logarithmic helicospiral with ribs), `vase` (porous tube),
   `diatoms` (ribbed frustules), `coccoliths` (interlocking chalk plates), and
   `conifer` stacked tiers.
4. **Curved 3D ribbons / blades / fans:**
   used for `palm` & `fern` fronds, `grass` blades, `kelp` blades, `rosette`
   leaves, `fish`/`ray` fins, `feathers`, and `wings`.

Every frame populates the same 3D anatomical anchors as `plate.rs`'s `Sketch`:

```rust
pub struct Anatomy3D {
    pub bounds: ([f32; 3], [f32; 3]),
    pub head: Option<([f32; 3], f32)>,          // centre, radius
    pub tail: Option<([f32; 3], [f32; 3])>,     // tip, outward dir
    pub back: Vec<([f32; 3], [f32; 3], f32)>,   // midline pos, up normal, half-width
    pub hands: Vec<([f32; 3], [f32; 3])>,       // pos, limb dir
    pub tips: Vec<([f32; 3], [f32; 3])>,        // branch/leaf/arm/tentacle ends
    pub stem: Vec<([f32; 3], f32)>,             // producer stem spine, base first
    pub ground_y: f32,
}
```

Marks attach strictly to `Anatomy3D` (never hardcoding frame names):
- `eyes`, `big_eyes`, `stalk_eyes`, `many_eyes`: spheres/stalks on `head` or
  scattered on SDF surface normals;
- `spines`, `armour`, `backbone`, `feathers`, `fur`: instanced/merged ridges,
  overlapping plates, or tufted cards along `back` and `tail`;
- `flowers`, `fruit`, `spores`, `glow`, `lure`: clusters or emissive bulbs at
  `tips` / `back` flanks;
- `maw`, `extra_head`, `mouths`, `claw`, `hands`, `thumbs`, `stinger`,
  `tentacles`: attached at `head`, `hands`, `tail`, or lateral `back` points.

### 3. Vertex Attributes & Lightweight Procedural Motion

Each generated `MeshData` packs everything needed for both shading modes and
zero-skinning GPU motion:

- `positions: Vec<[f32; 3]>`, `normals: Vec<[f32; 3]>`, `indices: Vec<u32>`;
- `colors: Vec<[f32; 4]>`: RGB = lineage primary/secondary/accent vertex colour
  (plus baked cavity AO from SDF/surface occlusion), A = material tag
  (matte skin/bark, glossy carapace/leaf, translucent membrane, emissive glow);
- `anim: Vec<[f32; 4]>`: `(phase_along_body, sway_flexibility, limb_side, part_id)`
  so a tiny vertex-shader term drives wind sway on producers, undulating swim
  on `fish`/`ray`/`kelp`/`bell`, and subtle gait/breathing on walkers without
  CPU skeleton updates.

### 4. Two Rendering Modes from One Mesh

1. **Engraved-plate 3D turntable (`specimen.wgsl`, field guide & companion):**
   - Renders the 3D specimen on laid paper inside the field guide (or companion
     web view) with the exact ink-and-wash character of `plate.rs`:
     - View-space silhouette & crease ink lines (`|n·v|` rim + normal-derivative
       ink weighting, heavier on the shadow side);
     - Triplanar/screen-aligned engraved hatching that transitions to
       cross-hatching in deep shade;
     - Thin watercolour wash from vertex RGB with slight edge pooling and
       subtle off-register shift.
   - Gives the owner an immediate, fast way to inspect and tune all 29 frames
     and marks from every angle before in-world instancing.
2. **In-world physical instancing (`G5` / `DESIGN 37`, on CDLOD tiles):**
   - Same lineage meshes at LOD budgets (`LOD0` ~200–400 tris close up, `LOD1`
     ~60–120 tris mid-range, cross-fading smoothly into baked canopy tiles and
     `fauna.rs` glyphs at distance — zero pops).
   - Shaded with `brdf.wgsl` (sun transmittance, multiple-scattering skylight,
     ground bounce, haze, emissive `glow` organs at night) so organisms sit
     physically in the landscape rather than looking pasted on.
   - Placement is deterministic per tile/patch cell from `Stand` density and
     `Fauna` density, snapped to `Globe::surface_height_m_at` (including live
     focus-patch delta from `G2` Phase 6).

## Performance & Memory Budget

- **Generation cost:** background worker thread (same `async_job` pattern as
  `patchview`/`prep`), cached by `(genus_id, species_id, lod)`. Target
  `< 5 ms` per lineage mesh at `LOD0` (`< 1 ms` at `LOD1`); a typical world has
  ~20–80 visible lineages, so total mesh memory is a few MB.
- **GPU budget (`DESIGN 37`):** RTX 3070 renders 3.6 M flat triangles in
  `0.55–0.77 ms`. Instanced close-up stands, reefs, and fauna target
  `<= 400k` visible triangles and `<= 0.5 ms` GPU opaque time at 4K, priced
  under `scripts/bench-frame.ps1`.
- **Determinism:** pure hash-seeded (`DetMath` / `Rng`), never mutating
  simulation state or `snapshot::FORMAT`.

## Phases

| Phase | Scope | Depends on |
|---|---|---|
| **P0. Shared Blueprint & `Sketch3D` Core** | Factor `BodyBlueprint` out of `plate.rs`; add `crates/sim-lore/src/mesh3d/` (`Sketch3D`, `Anatomy3D`, Surface Nets SDF mesher, swept tube, lathed shell, ribbon frond, vertex AO); unit tests for determinism, finite manifold normals, and zero-NaN bounds. | — |
| **P1. Vertical Slice + Engraved 3D Turntable** | Implement 6 representative frames (`branching`, `conifer`, `quadruped`, `fish`, `bell`, `vase`) + core marks (`eyes`, `stalk_eyes`, `spines`, `armour`, `feathers`, `glow`, `flowers`); add `specimen.wgsl` engraved-plate shader and optional 3D turntable preview in the field guide (and optional glTF/JSON endpoint in `crates/companion`). | P0 |
| **P2. Full Frame & Mark Coverage** | Implement all remaining 23 `FRAMES` and all `MARKS` (including all uncanny marks from `rules/bodies.luau`), enforced by a one-source test covering 100 % of `sim::bodies::FRAMES` and `MARKS`. | P1 |
| **P3. In-World Instancing on CDLOD Tiles (`G5`)** | LOD0/LOD1 generation, GPU-instanced close-up vegetation stands, reefs, and articulated fauna on CDLOD tiles with `brdf.wgsl` physical shading, vertex-shader wind/swim/gait motion, and smooth distance cross-fade into canopy tiles / `fauna.rs` glyphs. | P2, `G2` ✓, `G3` |
| **P4. Part-Graph Unification (`S5`)** | When Procedural Evolution Phase 3 ("bodies from parts") lands, drive both 2D `plate.rs` and 3D `mesh3d` from the same part-graph instead of fixed frame names. | P2, `S5` |

## Open decisions for the owner

- **3D1. Build order — turntable first or in-world first?**
  *Default:* Phase 1 engraved-plate 3D turntable first (fast visual iteration on
  all 29 frames & uncanny marks without waiting on `G3`), then Phase 3 in-world
  instancing under `G5`. *Reverse:* skip `specimen.wgsl` and go straight to
  in-world `brdf.wgsl` instancing once `G3` lands.
- **3D2. In-world shading style:** physical `brdf.wgsl` matching the planet
  (default, per the "Physical looks" rule) vs stylized ink-and-hatching
  in-world.
- **3D3. Companion second-screen 3D viewer:** expose generated meshes via
  `crates/companion` (lightweight JSON/glTF) so the companion Encyclopedia tab
  can spin 3D specimens alongside the 2D plate? *Default:* yes, in Phase 1/2.
- **3D4. Microbes in 3D:** turntable / microscope view only (never rendered at
  macro scale on the terrain). *Default:* yes.
