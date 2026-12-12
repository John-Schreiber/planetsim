# Marks spec: lasting traces of events, craters first

Layer 1, step 5 of the [replan](replan-human-scale.md#layer-1-human-scale-first):
the persistent record. Written 2026-12-12 on branch `marks-spec`, build-free
and unattended; every choice made without the owner is in §8 with how to
reverse it. It builds on [growth §8, "Marks"](growth-directions.md#marks-a-little-state-so-changes-stick),
[band 0 §2.4 and §3.4](band0-spec.md#34-marks-l1-step-5),
[band 1 §2.4 and §3.6](band1-spec.md#24-marks-m),
[data schemas §2.6](data-schemas.md#26-markstoml) and the
[impacts plan](deprecated/impacts-plan.md) (steps 1 and 5).

The tables are drafts in `crates/sim/data/marks.toml` and
`materials.toml`, read by no code yet, and are pulled into this page, never
copied.

**In short.**
- A mark is a small record of one event whose *shape* the sim's leaves are
  too coarse to keep: a crater, a lava flow, a scarp, a burn, a landslide,
  an abandoned channel, the player's earthworks. Tens to hundreds of
  bytes each, a few thousand per Earth-sized world.
- It rides with the crust: anchored to the crust particle nearest its
  centre, at a fixed position in that particle's plate frame. It ends
  when that particle is subducted or swallowed in a collision.
- It ages by the sim's own rates: relief lost to erosion and burial,
  plant cover, diffusion of its profile. When it fades out, or overflows
  its kind's budget, it folds into a coarse leaf record that a stateless
  landform function draws.
- It is drawn by one set of feature functions from band 0 to the globe,
  with the bands' octave fade and filtered evaluation, so nothing pops.
  Only its maker writes sim fields (a big crater digs the elevation);
  the mark itself never does.
- Craters come first. The impacts process samples every crater down to
  1 km and makes each one a mark; craters at least two leaves across are
  also dug into the sim. `CRATER_RATIO` goes: the viewer reads the
  crater the sim made.
- Kinds are rows. A mod adds a kind without Rust if it composes the
  existing shapes, fade models, fold channels, feature functions and
  materials (§4.3).

## 1. What a mark is

### 1.1 A mark, a landform and a field

| | Stored? | Varies below a leaf? | Made by | Example |
|---|---|---|---|---|
| **Sim field** | yes, per leaf | no (smooth `sample` between leaves) | sim processes | elevation, erosion rate, ice, producer cover |
| **Stateless landform** | no | yes | a pure function of fields, the rock column, marks and the seed | channels, talus, dunes, karst, the stationary burn mosaic, small craters below the mark floor |
| **Mark** | yes, per event | yes, its shape is the point | an event (sim or rules) or a player action | a 4 km crater on a 10 km leaf, a lava flow's lobes, a 3 m fault scarp |

A mark exists when three things hold:
1. **One event made it,** at a time and a place, so it has a birth time and
   a shape the seed can't reproduce. Processes with a steady regime are
   stationary mosaics (band 0 §4.4), not marks: natural fires, bar
   migration, canopy gaps.
2. **It is smaller than a leaf, or sharper than a leaf can hold.** A crater
   two leaves across is in the elevation field too; the mark then keeps
   only what the leaves can't (§2.4).
3. **It outlives the event by far.** A fresh crater lasts millions of
   years, a burn decades. Things that last only while the cause holds
   are events (band 0 §2.7), drawn while they last and gone after.

A mark is **not**:
- **a field.** It never writes fields while it lives (§2.5), and fields
  never store a mark's shape.
- **a camera artefact.** The viewer never makes, keeps or removes marks.
  They are sim state, made in the sim tick, saved and identical on every
  machine (growth §8).
- **a rock layer.** A lava flow's rock goes into the particles' columns
  (written by the eruption, layer 0e); the mark keeps the outline. When
  the mark fades, the rock stays.

### 1.2 The record

A sketch for the build session. Field names are the spec; the layout is
the builder's.

```rust
pub struct Mark {
    pub id: u64,                // ascending, never reused (as particle ids)
    pub kind: KindHandle,       // interned `ns:id`; saved by name
    pub host: Option<u64>,      // crust particle id ("plate" anchor); None: "planet"
    pub at: Key,                // level-28 key of the centre, in the host's plate frame
    pub heading: f32,           // rad: the shape's local frame, from north
    pub extent_m: f32,          // bounding radius, ejecta and rays included
    pub birth_yr: f64,          // sim time of the event, inside its tick
    pub lost_m: f64,            // relief lost since birth: erosion + burial
    pub kt_m2: f64,             // diffusion κt since birth ("soften")
    pub cover_yr: f64,          // ∫ producer cover dt since birth ("cover" fade)
    pub end: Option<(f64, End)>,// when and why it ends (faded, folded, overprinted, subducted)
    pub params: Range<u32>,     // into a shared f32 arena, the kind's params in row order
    pub shape: Range<u32>,      // into a shared [f32; 2] arena: offsets in m, east–north
}

pub enum End { Faded, Overflow, Overprinted, Subducted, Collided, Removed }
```

- **Shape** is stored at the resolution of the kind's `band` (its
  `detail_m`: ~1 km for craters, ~100 m for lava, ~10 m for scarps), as a
  disc, up to 8 lobes, or up to 32 vertices. Rules that pass finer
  outlines are simplified on the way in (Douglas–Peucker at `detail_m`).
  Edges finer than that are stateless (band 0 §3.4).
- **Params** are fixed at birth (a crater's `diameter` and `depth`, a
  burn's pre-fire `order` and `stand_height`). What changes after birth
  is in the four accumulators only.
- **Shape detail that isn't stored** (a crater's terrace count, its
  central peak's offset, ray directions, an outlet's azimuth) is drawn
  from `hash(seed, mark id, purpose)`: stateless and the same on every
  visit.

### 1.3 Riding with the crust

Marks on solid ground ride with their plate (replan, "Plates as
particles"; band 0 decision 4). The anchor:

- **Host particle.** At birth the mark takes the surface crust particle
  nearest its centre (from the bins; ties by id). The plate is always
  read from the host (`particles.plate[host]`), never stored, so a rift
  that hands the host to a new plate takes the mark along.
- **Plate-frame position.** Particles keep `rest`, their position in
  their plate's frame, constant for life (port plan §4.2, gap G8). The
  mark keeps `at = Key::at(R_plate⁻¹ · centre, 28)`: an integer key,
  ~4 cm on Earth, exact under any rotation history. Its world position
  at time t is `R_plate(t) · at.centre()`, the same transform the host
  gets, so the mark and the rock under it never slide apart. Presentation
  slerps `R_plate` between ticks, as it does for the crust.
- **The host is the mark's fate:**
  - subducting (`state = subducting`): the mark ends (`Subducted`) on that
    tick. The trench already hides the subducting side (the winner alone
    shows), and the end is eased out (§2.3);
  - removed in a collision: the mark ends (`Collided`) and folds into its
    kind's channel on the winner's leaves (a statistical trace in the
    suture);
  - the host never dies otherwise, so a mark on old continental crust
    can last as long as its fade allows.
- **Shape across a boundary.** The whole shape rides rigidly with the
  host. A crater cut by a later rift moves with its centre's side; the
  far rim then shows on the other plate's crust until the gap is new
  ocean floor. Rare and accepted (open question 3).
- **`anchor = "planet"`** marks are fixed in the planet frame, for marks
  of water or ice that don't move with rock. No core kind uses it; it is
  there for mods.

### 1.4 Lifetime: fade, soften, fresh, overprint, fold

A mark's look and life come from five rules, each a Rust vocabulary
entry that a row selects (§4.1):

- **Fade** (when it goes):
  - `erosion`: strength = 1 − `lost_m` / relief, where relief is a param
    (`depth`, `thickness`, `offset`). `lost_m` adds the leaf's erosion
    *and* deposition rates at the mark's centre, sampled each `marks`
    solve: a crater goes when its rim is worn down or its bowl filled,
    whichever way the ground goes. So a crater lasts long on a dry
    shield, briefly on a delta, and on the ocean floor until pelagic
    mud fills it.
  - `cover`: strength = 0.5^(`cover_yr` / half-life). `cover_yr` integrates
    the leaf's producer cover (0–1), so a burn recovers at its half-life
    under full cover and more slowly where cover is thin.
  - `time`: a plain half-life on age.
  - Below 1/64 strength the mark ends (`Faded`). Its drawn relief is then
    under 2 % of its birth relief, already lost in the ground's own
    detail, so the end is invisible.
- **Soften** (how its profile ages): with `soften = "diffusion"` the
  profile is the birth profile diffused by `kt_m2`, κ from the top
  material's `d` and detail.toml's `[scarp]` climate factor (band 1
  decision 13), with `kappa_floor_m2_yr` as the least. A crater's rim
  rounds and its bowl shallows into a dish before erosion removes it,
  which is the observed sequence (Soderblom 1970; Fassett and Thomson
  2014). Analytic: a Gaussian-blurred profile, no simulation per mark.
- **Fresh** (how its young look goes): bright ejecta and rays, glass
  sheen, steam. A half-life between airless and 1 bar, a look age only
  (impacts plan step 5's `impacts.ejecta_fade_yr`, now a column of the
  crater row; decision 6).
- **Overprint**: a kind with `overprint = "erase"` removes older marks
  whose centre its new footprint covers (`Overprinted`, folded). Others
  overlap and draw youngest on top. This bounds how many marks overlap
  any point, and it is what saturated crater fields really do.
- **Fold** (what stays): when a mark ends by fading, overflow, overprint
  or collision, `strength × footprint area` is added to its kind's fold
  channel on the leaves under its footprint. Fold channels are stored
  leaf fields, declared in Rust because Rust writes them and Rust landform
  functions read them:

  | Channel | Field | Unit | Read by (stateless) | Decays |
  |---|---|---|---|---|
  | craters | `core:record_craters` | m²/m² (crater area share) | `crater_field` at bands 1–3 | by erosion, as the marks would have |
  | volcanic | `core:record_volcanic` | m²/m² | the volcanic field look (cones, flow fronts) at bands 2–3 | by erosion |
  | glacial | `core:record_glacial` | m²/m² | scoured and hummocky ground | by erosion |
  | scars | `core:record_scars` | m²/m² | generic roughness and old scarps | by erosion |
  | none | — | — | — | — |

  These are the "cratered terrain, density x" record growth §8 asks for,
  and the start of S6's landform record. Subducted marks don't fold:
  their crust is gone.

### 1.5 Budgets, memory and the planet-size cap

- **Per kind, at the reference radius.** Each kind has a `budget`, and the
  total is checked against `total_budget` (4,096). With `area_scaled`,
  every budget scales with (R / R_ref)², R_ref the default of
  `core:planet.radius` (Earth's), so the table fixes the *density* of
  marks. A Mars-sized world holds ~28 % as many; a world at today's
  20,000 km knob maximum ~9.9×.
- **Overflow** folds the least visible mark of the kind (remaining relief
  × footprint area; ties: oldest, then lowest id), ended and eased out
  (§2.3). The fold channel keeps it as a statistic. On an Earth-like world
  only the most degraded craters fold (§3.1); on an airless one the
  budget fills and the craters you see as records are the largest and
  freshest, with the rest drawn by `crater_field`.
- **Memory** (CPU, sim state):

  | Item | Size |
  |---|---|
  | record, fixed part | ~100 B |
  | params | ≤ 8 × 4 B |
  | shape | 0 (disc) to 256 B (32 vertices) |
  | a world at the reference radius, full | ≤ 4,096 × ~390 B ≈ 1.6 MB; ~0.6 MB typical (mostly discs) |
  | at a 20,000 km radius, full | ~40,000 marks, ≤ 16 MB |
  | index (§1.6) | ~16 B per mark |
  | GPU, per view | `tile_cap` (8) × ~200 context tiles × ~64 B ≈ 100 KB |

- **The planet-size cap** ([growth §8](growth-directions.md#the-scale-ladder-planned-from-human-scale-outward)):
  marks add memory linear in area, which is small even at the knob's
  maximum, and nothing per frame that grows with R: a view draws at most
  `tile_cap` marks per context tile, whatever the planet. The cap test
  adds one bench pose: an airless world at the cap, hovering over a
  saturated crater field with `tile_cap` marks in every context tile
  (§6, M6).

### 1.6 The index

Marks move every tick with their plates, but never relative to them. So
the index lives in plate frames:
- per plate, marks bucketed by the level-6 ancestor of `at` (~150 km
  buckets on Earth), with marks larger than a bucket in a per-plate
  "large" list;
- a query (a context tile: a centre and a radius, at presentation time)
  rotates its centre into each plate's frame (a dozen plates, a dozen
  rotations) and reads the buckets it touches;
- rebuilt only when a mark is added or ends, or a rift changes a host's
  plate. Never per tick.

The `marks` process also bins mark centres into leaves at its cadence,
for the refinement signal `mark_count` (`refinement.toml`: a leaf holding
a mark of band 3 or finer keeps its detail while the mark lives). That
signal is sim state read by sim state, so stored refinement stays
camera-free.

## 2. Drawing at every distance, and what feeds back

### 2.1 One evaluation from band 0 to the globe

A mark is drawn by its kind's feature functions (`look.features`), Rust
functions with WGSL twins (band 0 §4.6), in the same way at every
distance:

- **Each feature is a sum of parts with wavelengths.** A crater's bowl
  has λ ≈ D, its rim crest and terraces λ ≈ D/10–D/50, its ejecta
  hummocks and blocks down to metres. Each part is weighted by the
  bands' octave fade (`bands.toml [blend] octave_fade`: full above 8
  vertex spacings, none below 4), so as the camera recedes a part leaves
  the mesh and continues in the baked normal (band 1 §4.2).
- **Every feature has a filtered evaluation** (band 1 §4.3): given a
  texel's width it returns the area mean (mean height change, the cover
  share of breccia and melt, the mean albedo shift of rays). Every bake,
  band 0's 65×65 tiles and the globe's alike, calls the same function
  with its own texel size, so a ray seen from orbit has the brightness of
  the rays you walk across, averaged.
- **Culling is by contribution, not distance.** A bake texel skips a mark
  whose filtered contribution there is below `cull_contrast` (1/512),
  which is under an 8-bit step. So marks appear as they become visible,
  never at a range.
- **Gathered per context tile** (band 1 §4.5): the tile context lists the
  marks whose extent overlaps it, from the index (§1.6), with their
  tile-relative centre, params and present fade state, at most
  `tile_cap` (highest visibility first; a mark is in or out for a whole
  context tile, decided by sim state, never by the camera).
- **Materials by slot.** A feature names slots (`melt`, `ejecta`, `flow`,
  `char`), and the row fills them from `materials.toml`. The bake writes
  them into the tile's material weights like any material, so patterns,
  wetness and the twin's picking work unchanged.

### 2.2 What each band shows

Craters as the example; other kinds follow the same rules with their own
features.

| Band | View | What the crater shows | From |
|---|---|---|---|
| 0 human | to ~100 m | blocks on the rim and the blanket, breccia and melt textures, cooling joints in the melt, the crater lake's shore | material patterns (`boulders`, `grain`, `cooling_polygons`); rock instances with size from the crater's diameter and distance from the rim (band 1 §4.4); the water function |
| 1 stand | to ~1 km | the rim crest, wall gullies and terraces, slump blocks, ejecta hummocks, the boulder field; a 1 km crater fills the view | `crater_bowl` and `ejecta_blanket` parts at 6–100 m |
| 2–3 slope, valley | to ~100 km | the bowl or flat floor, central peak, peak ring, terraces, the blanket, rays and secondary chains | the full profile; rays and freshness as bake tint |
| 4–6 landscape to planet | beyond | dug craters as relief in the elevation; mark-only craters as the filtered tint of fresh ejecta and rays, and a filtered normal while D is over a few texels | the elevation field; the same features, filtered, in the globe bake |

### 2.3 In time: birth, ageing and death without a pop

The replan's pacing rules carry marks (rule 4: discrete changes eased
with a timestamp; rule 5: presentation one tick behind):

- **Birth.** A mark carries its event's time inside the tick. At that
  presentation time the viewer plays the event (for an impact: the
  impacts plan's flash, curtain and dust, steps 1–4), and the mark's
  relief and fresh look ease in over the viewer's blend time. Above the
  pace where the event can't be shown (the same hold rule as the band 0
  mosaic, `bands.toml [mosaic]`), only the ease plays.
- **Ageing.** Age is presentation time minus birth, continuous. The
  accumulators (`lost_m`, `kt_m2`, `cover_yr`) are interpolated between
  ticks like stocks, so fading and softening are smooth at any pace.
- **Death.** A faded mark ends below 1/64 strength (invisible). Every
  other end (overflow, overprint, subduction, collision) is a timestamped
  discrete change, eased out over the blend time, while the fold channel
  rises by the same amount at the same time. Overflow picks the least
  visible mark, so what eases out is already faint; overprint happens
  under a fresh crater that covers it anyway.
- **Refinement.** A mark keeps its leaves refined (`mark_count`); the
  refine and coarsen are themselves eased (rule 4).

### 2.4 Dug craters: draw only what the leaves can't hold

A crater at least `dig_leaves` (2) leaf edges across is also dug into the
sim's elevation (§3.3). Drawing its full profile on top would double it.
So a dug crater stores `dug_scale`, the leaf edge where it landed, and
its features draw **the profile minus its own low-pass at `dug_scale`**:
the rim's crest, the terraces, the peak's sharpness, the blanket's
texture. The leaves carry the bowl. Both age by the same erosion, so they
stay matched. If the leaves later refine, the field's remap conserves the
bowl's volume, and the residual changes by less than the leaf mesh's own
interpolation error (decision 9).

### 2.5 What feeds back into the sim

The rule: **the event's maker writes fields at birth; the mark writes
nothing while it lives;** its end writes only its fold channel.

| Kind | Written at birth, by the event's maker | While it lives | When it ends |
|---|---|---|---|
| crater, dug | elevation (bowl and blanket, through `space.disc`; isostasy scatters it onto the particles, port plan §3.10); rock columns: a breccia layer and, in complex craters, melt (0e); ocean water (comets); impact dust; life killed near and far (all as `impacts.rs` today) | — | `core:record_craters` |
| crater, mark only | dust and the local kill (small, same code path) | — | `core:record_craters` |
| lava | the flow's rock layer on the particles, by the eruption process (0e) | — | `core:record_volcanic` |
| burn | `core:soil_organic` (Luau, band 0 decision 20) | — | `core:record_scars` |
| earthwork | elevation, by the player's action | — | — |
| all others | — | — | their fold channel |

**Crater lakes.** A dug crater is a closed depression in the elevation, so
the sim's routing fills it like any basin: the lake is sim water, with
its own evaporation and outflow. A mark-only crater's lake is drawn: the
water function fills its bowl to a level from the leaf's water balance
(precipitation minus evaporation, and the outlet the rim's lowest point
gives), as band 0 §3.7 fills lakes below the leaf. It doesn't feed back:
on a ≥ 1 km leaf, a sub-leaf lake's water is inside the leaf's own
balance (decision 10).

**Albedo.** No mark writes the climate's albedo. Fresh ejecta and rays are
drawn, not simulated: a fresh 20 km crater's blanket covers ~3 % of a
climate cell (cube level 5, ~310 km), brightened by ~0.1, for ~10⁵ yr: a
change of the cell's albedo under 0.005 (decision 11). Rock albedo from the ground (0e) already sees dug craters' exposed
rock.

**Reading marks.** Rules may read them (`w.marks:near`), so later work can
use them without fields: a crater's hydrothermal system as a place for
life to start ([genesis](deprecated/genesis.md)), a crater lake as a
habitat, a scarp as a hazard. Those readers write their own fields
through the gate, as any rule does.

## 3. Craters

### 3.1 Size and frequency

The impacts process (`impacts.rs`) draws a Poisson number of impactors per
tick, with a truncated power law in size, cumulative N(> L) ∝ L^−b. Its
knobs are the one source (`knobs/planet.toml`, `knobs/surface.toml`):

| Knob | Default | Meaning |
|---|---|---|
| `core:planet.impact_rate` | 0.1 /Myr | impactors ≥ `impact_min_size` per Myr, planet-wide |
| `core:planet.impact_min_size` | 5 km | the rate's reference size |
| `core:planet.impact_max_size` | 300 km | the largest |
| `core:planet.impact_size_exponent` | 2 | b |
| `core:surface.crater_ratio` | 15 | final crater diameter / impactor diameter |
| `core:planet.shielding_km_per_bar` | 0.05 km/bar | bodies smaller than this × pressure airburst |

(This table names the knobs for reading; the values are their defaults
today, and the knob files win.)

**The change: sample down to the mark floor.** Today the draw starts at
`impact_min_size` (5 km, so 75 km craters and up). Marks need craters down
to `min_diameter_m` (1 km, impactors ~67 m). The sampler draws over
[min(L_floor, L_min), L_max], with the count rate extrapolated by the same
power law, so `impact_rate` keeps its meaning (the rate at `impact_min_size`)
and the large impacts are as frequent as before. On Earth the floor sits
just above the air's cutoff (bodies under ~50 m airburst at 1 bar), so
Earth's small-crater record is the airburst gap, as observed.

Planet-wide rates of craters ≥ D, N(≥ D) = rate × (D / (ratio × L_min))^−b,
at the defaults:

| Crater ≥ | Per Myr, planet | On land (29 %) | One on land every |
|---|---|---|---|
| 1 km | 560 | 160 | ~6 kyr |
| 10 km | 5.6 | 1.6 | ~600 kyr |
| 20 km | 1.4 | 0.4 | ~2.5 Myr |
| 100 km | 0.056 | 0.016 | ~60 Myr |

Earth's estimate for D ≥ 20 km is ~3 per Myr planet-wide (~5 × 10⁻¹⁵ km⁻²
yr⁻¹; Grieve and Shoemaker 1994), so the defaults are within about a
factor of two. At a base tick of 10⁴–10⁵ yr that is 6–60 craters per tick
planet-wide, most in the ocean where small ones make no seafloor crater
(§3.6).

**How many live.** With b = 2, a simple crater's depth ≈ 0.15 D, and land
losing relief at rate E, a crater lives depth / E, and the steady count on
land is ≈ 0.2 N₀ / E for simple craters plus ≈ 0.036 N₀ / E for complex
ones (N₀ = 160 per Myr, E in km/Myr):

| Land relief loss E | A 1 km crater lasts | Craters ≥ 1 km alive on land |
|---|---|---|
| 0.2 mm/yr (wet mountains) | ~0.75 Myr | ~190 |
| 0.05 mm/yr (a continental mean; Milliman and Syvitski 1992) | ~3 Myr | ~770 |
| 0.012 mm/yr (outcrops; Portenga and Bierman 2011) | ~12 Myr | ~3,200 |

Real Earth's land mixes these, so ~1,000–2,000 alive: inside the crater
budget (2,000), with the slow-shield case folding its most degraded
craters. Earth's confirmed record (~200) is what is still recognisable
after vegetation, burial and survey gaps; most of these 1,000–2,000 would
be the faint dishes the fade draws. The Hadean, with a flux 100–1,000×
today's (Bottke and Norman 2017), saturates the budget at once:
overprinting and folding then give the lunar look, and that is correct.

### 3.2 `CRATER_RATIO`: one source

`app/src/input/interact.rs` keeps `CRATER_RATIO = 15.0`, a copy of the
knob's default, to size the strike animation (and `RADIUS_KM = 6371.0`, a
copy of Earth's radius, to scale effects; both wrong on any other world).
With marks:
- **The viewer sizes an impact from the crater the sim made,** not from a
  ratio. A player's strike is sent as today; the sim makes the impact and
  the crater mark on the next tick, and the `core:impact` event (with the
  mark id) carries its time, place, crater diameter, angle and heading
  back. The bolide's fall (0.9 s, `FALL_S`) covers the round trip, and the
  curtain, rays and dust start at the event's timestamp, as the sim's own
  random impacts do (impacts plan step 5's last bullet). Both constants
  go; the effect reads the planet radius from the frame's knob snapshot.
- **The sim's dig reads the same row:** `apply_crater`'s ejecta reach (3
  radii) and thickness law move to `[crater]` (`ejecta_radii`), so the dug
  blanket and the drawn blanket agree.

### 3.3 Morphology by size

Every crater keeps `diameter` and `depth` (fixed at birth; depth is the
relief its fade uses), the impactor size, the impact angle and heading,
the water depth it fell through, and `dug_scale`. The class follows from
the diameter and gravity; nothing else is stored.

The transition diameter D_sc scales inversely with surface gravity (Pike
1980): D_sc = `simple_complex_m` × g_ref / g, with g_ref the gravity at the
planet knobs' defaults (derived in Rust, never typed). Earth ~3 km, Mars
~8 km, the Moon ~18 km.

| Class | Diameter | Profile (`crater_bowl`) | Floor | Earth examples |
|---|---|---|---|---|
| simple | < D_sc | parabolic bowl, depth `simple_depth` × D (0.15), raised rim `rim_height` × D, overturned flap | breccia lens (`ejecta` slot); a lake where wet | Meteor Crater (1.2 km), Lonar (1.8 km), Pingualuit (3.4 km) |
| transitional | 1–2 × D_sc | bowl with a flat floor and wall slumps; depth blends log-linearly into the Pike law | breccia, first melt | — |
| complex | 2 × D_sc to `peak_ring_ratio` × D_sc | flat floor, central peak (height ~0.1 D, seeded offset), terraced walls (count from D, seeded); depth from the knobs' Pike law | melt sheet (`melt` slot) with cooling joints | Ries (24 km), Gosses Bluff (22 km, eroded) |
| peak ring | `peak_ring_ratio` to `multi_ring_ratio` × D_sc | a ring of peaks at ~0.5 D instead of a central peak | thick melt sheet | Chicxulub (~180 km) |
| multi-ring | > `multi_ring_ratio` × D_sc | basin with two or more outer scarps (~1.4 D and ~2 D) | melt sea | Sudbury (~250 km, deformed); lunar Orientale |

On Earth, with leaves of ~1–20 km, craters are dug from ~2.5–40 km up,
so peak rings (from 8 × 3 km = 24 km) are dug almost everywhere and
multi-ring basins always: the classes with the most relief have leaves to
hold it, and the mark adds their sharpness (§2.4).

**Oblique impacts.** The angle is drawn from dP = sin 2θ dθ (Shoemaker
1962; most likely 45°). Below `oblique_below_deg` (12°, ~4 % of impacts)
the crater is elongated along the heading and the ejecta has a butterfly
gap uprange (Gault and Wedekind 1978). Above it the crater is round, but
the ejecta and rays stay asymmetric, thinner uprange, below ~45°.

### 3.4 Ejecta, rays and melt

- **Continuous blanket** (`ejecta_blanket`): to `ejecta_radii` (3) crater
  radii from the centre, thickness ∝ (r / R)^−3 (McGetchin et al. 1973),
  matched to the excavated volume as `apply_crater` does today. Hummocky
  near the rim, with blocks whose size falls with distance; material slot
  `ejecta` (breccia, coloured by the target rock, `tint = "source"`).
- **Rays and secondaries** (`rays`): bright streaks to `rays_radii` (15),
  directions and widths seeded from the mark id, with chains of small
  secondary pits along them. They are albedo and a little relief, and
  they go with the `fresh` half-life: ~10⁵ yr with air and water, ~10⁹ yr
  airless. The rays are seeded, so they never change on a revisit.
- **Melt** (`melt` slot, `impact_melt`): a sheet on the floor of complex
  craters, thicker with size, glassy and jointed. In simple craters,
  melt is only lumps in the breccia lens.
- **Freshness.** Young craters look raw: pale broken rock, no soil,
  no cover; the `fresh` age drives a darkening toward the surrounding
  ground, and the ground's own cover (life, snow) grows over the blanket
  by the leaf's cover, as for any ground.

```toml
{{#include ../crates/sim/data/materials.toml:marks_materials}}
```

### 3.5 Degradation

A crater ages in three ways at once, all from the sim's rates:
1. **Softening** (`soften = "diffusion"`): the rim rounds, walls lower
   toward repose and the bowl fills with its own debris. Driven by
   κt, κ from the top material's `d` and the climate (the `[scarp]`
   rule), at least `kappa_floor_m2_yr` (lunar 5.5 m²/Myr, from impact
   gardening; Fassett and Thomson 2014).
2. **Wearing and filling** (`fade = erosion`): `lost_m` from the leaf's
   erosion and deposition rates. The drawn relief scales by the
   remaining strength.
3. **Breaching**: a wet crater's lake overflows at the rim's lowest point
   (seeded azimuth) once softening has lowered the rim; the outlet gully
   is part of `crater_bowl` and deepens with κt. It is drawn, not routed,
   for mark-only craters; dug craters breach in the sim's own routing.

On a desert shield a 1 km crater is a crisp bowl for millions of years;
in the wet tropics it is a soft, breached, lake-filled ring within one
Myr; on the Moon it stays sharp for hundreds of Myr, softening only by
gardening, until a younger crater erases it.

### 3.6 On the ocean floor and on land

- **Deep water stops small impactors.** No seafloor crater forms when the
  water is deeper than `seafloor_depth_ratio` (2) × the impactor (Eltanin:
  a 1–4 km body into ~5 km of water left none). Such an impact still
  makes its event (water, dust, kill, and later a tsunami event, layer 3)
  but no mark. On Earth's 4 km ocean that spares the floor every impactor
  under ~2 km (craters under ~30 km).
- **Marine craters.** With water deeper than `marine_depth_ratio` (0.1) ×
  the impactor but shallower than the seafloor limit, the crater forms
  with a low rim, resurge gullies cut by the returning water, and no rays
  (Lockne, Chesapeake Bay, Mjølnir). The water depth is a param, so the
  look follows it.
- **On the ocean floor** a crater fades mostly by burial: pelagic mud at
  ~1–10 m/Myr fills a 30 km crater's ~0.5 km bowl in 50–500 Myr, longer
  than most ocean floor lives, so subduction usually ends it first.
- **On land** it fades by erosion, fast or slow with the climate and the
  rock (§3.5).
- **Under ice** it is drawn on the bedrock and hidden by the ice the
  detail stack draws over it; it reappears as the ice retreats, as on
  the Canadian Shield.

### 3.7 Riding the plates, and subduction

Every crater on rock is anchored to its host particle (§1.3). So:
- an old crater on a continent drifts with it for hundreds of Myr,
  through rifts and collisions that don't touch its host;
- an ocean-floor crater rides toward a trench, and ends on the tick its
  host starts to subduct (eased out, folded nowhere: the crust is gone);
- a crater whose host is swallowed in a collision folds into the
  winner's `record_craters`, a statistical trace in the suture;
- the dug part (elevation, columns) is carried by the particles already,
  since isostasy scatters elevation changes onto them (port plan §3.2).

### 3.8 Below the floor: cratered terrain

Craters under `min_diameter_m`, and the statistics of folded ones, are a
stateless landform, `crater_field` (new Rust vocabulary, bands 1–3), like
the stationary mosaic:
- **Density** from the production rate (the same power law below the
  floor, with the air's cutoff) × the ground's exposure age (from the
  rock column, band 0 §2.3), minus what erosion and softening have
  removed, capped at `equilibrium_share` (5 %) of geometric saturation
  (Gault 1970), plus `core:record_craters`.
- **Positions and sizes** hashed per placement cell from the seed (band 1
  §4.4), so they are stable on every visit and don't depend on tiles.
- **Look** from the same `crater_bowl` and `ejecta_blanket` functions at
  small sizes, softened to the age the density implies.

On Earth it draws almost nothing. On an airless world it draws most of
what you see, and the marks are its largest, youngest members.

### 3.9 Earth's numbers this section rests on

All are rows or knobs, with their sources in the TOML comments:

```toml
{{#include ../crates/sim/data/marks.toml:crater}}
```

## 4. Marks as data

### 4.1 `marks.toml`

The schema:

```toml
{{#include ../crates/sim/data/marks.toml:schema}}
```

Settings:

```toml
{{#include ../crates/sim/data/marks.toml:settings}}
```

The core kinds besides craters (§3.9 has the crater row):

```toml
{{#include ../crates/sim/data/marks.toml:kinds}}
```

### 4.2 Rust, TOML and Luau

The owner's rule: Rust for what runs per sample, per vertex or per pixel,
and for the vocabularies; TOML for tables and coefficients; Luau for
per-event decisions; and a mod adds a kind without recompiling if it only
composes existing Rust building blocks.

| Part | Rust | Data (TOML) | Luau | A mod can add without Rust |
|---|---|---|---|---|
| Store and anchor | the record, arenas, host particles, plate-frame keys, the index, saving | — | — | — |
| Fading and folding | the `marks` process (cadence in `schedule.toml`): accumulators, fade and soften models, overflow, overprint, folding into record fields | per kind: `fade`, `soften`, `fresh`, `overprint`, `fold_into`, `budget`; `[settings]` | — | a kind with any combination of the existing models |
| Craters | sampling (with the floor), the dig rule, morphology classes, the crater features | the impact knobs; `[crater]`; the `crater` row | which impacts are logged or scored | a crater-like kind (a maar, a collapse pit) from `crater_bowl` and `ejecta_blanket`, made by rules |
| Other kinds' events | detection (eruptions, fires, ruptures, slope failures, channel switches, storms, ice retreat, sea-level falls; most layer 3) | `events.toml` rows | `core:marks.from_event`: which events become marks, with what shape and params | a new kind made from any event, theirs or core's |
| Drawing | feature functions with filtered evaluation and twins, slots, the tile gather, culling | `look` per kind; materials and patterns | — | a look from existing features and materials |
| Cratered terrain | `crater_field` | `equilibrium_share`; fold fields | — | — |
| Players' marks | the brush (`earthwork`), actions' events | `earthwork` row | the draft and energy rules (layer 3) | — |

### 4.3 The building blocks

What a mod's kind can be made of, all Rust vocabularies the checker lists
(so a mod author sees what exists, and anything else is "needs Rust"):

- **Shapes:** `disc`, `lobes`, `polyline`, `polygon`.
- **Anchors:** `plate`, `planet`.
- **Fade models:** `erosion` (by a relief param), `cover` (half-life),
  `time` (half-life).
- **Soften models:** `none`, `diffusion`.
- **Fresh:** a half-life pair, airless and at 1 bar.
- **Overprint:** `none`, `erase`.
- **Fold channels:** `craters`, `volcanic`, `glacial`, `scars`, `none`.
- **Overflow orders:** `least_visible`.
- **Feature functions** (each with filtered evaluation, a param list it
  reads and its material slots):

  | Feature | Reads params | Slots | Used by |
  |---|---|---|---|
  | `crater_bowl` | `diameter`, `depth`, `angle`, `heading`, `water_depth`, `dug_scale` | `melt`, `ejecta` | crater |
  | `ejecta_blanket` | `diameter`, `angle`, `heading`, `water_depth` | `ejecta` | crater |
  | `rays` | `diameter`, `angle`, `heading` | — | crater |
  | `flow_lobes`, `tumuli`, `pressure_ridges` | `thickness`, `silica`, `vent_x`, `vent_y`, `tephra_radius` | `flow`, `tephra` | lava |
  | `snags`, `rills` | `severity`, `heading`, `order`, `stand_height`, `stand_density` | `char`, `ash` | burn |
  | `moraine_ridge`, `trimline` | `ice_surface`, `moraine_height` | `till` | ice_max |
  | `slide_scar`, `hummocky_deposit` | `drop`, `runout`, `heading` | — | landslide |
  | `fault_scarp` | `offset`, `dip` | — | scarp |
  | `beach_ridge` | `height`, `ridge` | `ridge` | strandline |
  | `brush_edge` | `change` | — | earthwork |
  | `windthrow`, `pit_mound` | `heading`, `order`, `stand_height`, `stand_density` | — | blowdown |
  | `abandoned_channel`, `oxbows` | `depth`, `width` | `fill` | avulsion |
  | `fill` | — (strength only) | `fill` | generic: lays a material over the footprint, edge filtered |
  | `edge` | `height` (optional) | `edge` | generic: a band or step along the outline |

  This table is the spec for the features' declarations in Rust. Once they
  exist, the checker prints it (`checker vocab marks --markdown`), this page
  includes that output, and the table goes (as data-schemas §1.7 does for
  the table loaders).
- **Materials:** any row of `materials.toml`, core or a mod's own.
- **Makers:** Rust makes `crater` (impacts) and `earthwork` (the brush);
  any kind can be made by rules.

### 4.4 A mod's own kind

The example mod adds a kind from these blocks alone, and a rule that
makes it:

```toml
{{#include ../mods/example/data/marks.toml:example}}
```

```lua
{{#include ../mods/example/rules/spores.luau:marks}}
```

### 4.5 What the checker checks

- every kind's `band` is a band, its `shape`, `anchor`, `fade`, `soften`,
  `overprint`, `fold_into` and `look.features` are vocabulary entries;
- every param a feature reads is in the row's `params`, with a matching
  unit; every slot a feature uses is filled with a material id that
  exists; a `fade` relief names a param in metres;
- budgets sum to at most `total_budget` (after patches), and no budget
  scales to 0 at the smallest allowed radius;
- `[crater]`'s `*_from` keys are knobs;
- `made_by = "sim"` only for kinds Rust makes (`crater`, `earthwork`);
- a rule's `w.marks:add` names a kind visible to the mod, with a shape of
  the kind's type (checked at run time, a deterministic rule error).

## 5. Events, determinism and saves

### 5.1 Which events make marks

| Kind | Event | Emitted by | Exists? | Made by |
|---|---|---|---|---|
| crater | `core:impact` | the impacts process (Rust), every tick | yes (`World::impacts`); the event row with data-schemas' `events.toml` | Rust, in the impacts process, on the same tick |
| earthwork | `core:action.terrain` | the player's brush (`app/src/input/interact.rs`, sim tools) | the brush yes; the event no | Rust, with the edit |
| lava | `core:eruption` | the eruption detector (Rust, growth §3 events) | registered name only; detector layer 3 | `core:marks.from_event` |
| burn | `core:fire.burned` | the fire process; the player's fire action | yes (today's fire); event row new | `core:marks.from_event`: only the player's fires and fires that change a leaf's numbers (band 0 decision 13) |
| scarp | `core:rupture` | an earthquake detector on plate stress (layer 3) | no | `core:marks.from_event` |
| landslide | `core:slope_failure` | a slope-failure detector on slope, rain and shaking (layer 3) | no | `core:marks.from_event` |
| ice_max | `core:ice.retreat` | the cryosphere process when a leaf's ice falls well below a maximum it held (0c's ice field) | no | `core:marks.from_event` |
| strandline | `core:sea_level.fall` | isostasy's sea-level solve after a stillstand (layer 3) | no | `core:marks.from_event` |
| avulsion | `core:channel.switched` | routing, when a trunk channel moves (band 1 §3.6) | no | `core:marks.from_event` |
| blowdown | `core:storm` | the weather or events layer (layer 3) | no | `core:marks.from_event` |

**Until layer 3,** the missing events are placeholders. A debug command
(`mark add <kind> ...` in the console and the headless checker) and the
scene presets (band 0 and band 1 `scenes.toml`) make marks directly, so
the drawing is built and benched before the detectors exist. A mark made
this way is the same record, saved and faded the same way.

### 5.2 Order within a tick

1. Rust processes run in schedule order. The impacts process draws its
   impacts, digs the large ones and makes crater marks in draw order,
   assigning ids from the counter. Overprint runs as each is made.
2. The `marks` process (`schedule.toml`'s `[process.marks]`, cadence 8)
   updates accumulators for the elapsed ticks (rate × elapsed, so the
   cadence adds no beat), ends faded and subducted marks, enforces
   budgets, folds, and bins centres for `mark_count`. Marks are visited in
   id order; folding adds to leaf fields sequentially in that order (no
   parallel float reductions).
3. Luau hooks run on the tick's events; their `w.marks:add` calls are
   queued and applied at the end of the tick in namespace load order,
   then registration order, then call order (data-schemas §4.1), taking
   ids in that order. Overprint and budget checks run as each is applied.
4. The `core:mark.born` and `core:mark.ended` events (new rows) are
   emitted for the next tick's hooks.

The subduction check runs when tectonics changes a particle's state:
ending a mark whose host is subducting is part of step 2 on that tick.

### 5.3 Randomness

- **Keyed draws only.** The impacts process moves from the world's
  sequential stream to keyed draws, `keyed(IMPACTS, tick)`, as tectonics'
  `Tectonics::keyed` does (port plan §4.1): count, sizes, positions, comet
  or not, angle, heading and the time inside the tick. The sizes of the
  new small impacts then don't shift any other process's draws. World
  histories change once, which the owner allows (old saves and seeds need
  not repeat); no side stream is kept to preserve the old ones.
- **Shape detail** that isn't stored comes from SplitMix64 of `(seed, mark
  id, purpose)`, with purposes as named constants (terraces, peak offset,
  rays, outlet). No stream at all, so drawing order never matters.
- **Rules** use `w.random()` only (seeded by world, hook and tick).
- Mark ids are a counter in the world, never reused, saved.

### 5.4 Save format

The marks are a section of the snapshot (the first format change of layer
1, after 0c's `FORMAT` 24):
- `next_mark_id`;
- per mark: `kind` by name (`ns:id`), `id`, `host` particle id, `at` key,
  `heading`, `extent_m`, `birth_yr`, the four accumulators, `end` if
  ending, params **by name** (`{ diameter = 1200.0, ... }`; row ids by
  name), the shape vertices;
- not saved: the index, leaf binning, anything seeded (rebuilt after
  load, as "rebuild derived" in port plan §3.15);
- the fold channels are leaf fields, saved with the `FieldSet`;
- **a kind from a mod that isn't loaded** is kept as an opaque named blob
  with a warning (data-schemas §1.8): not drawn, not faded, not counted
  against budgets. With the mod back, it resumes; its accumulators have
  missed the time in between, which the warning says.

Replays need nothing more: marks are a pure function of the seed, the mod
set and the player's inputs.

### 5.5 Changes to the Luau surface

Proposed for data-schemas §4.2's `Marks` type:

```lua
export type Shape =
      { disc: { lat: number, lon: number, radius: number } }
    | { lobes: { lat: number, lon: number, lobes: { { east: number, north: number, radius: number } } } }
    | { polyline: { points: { { lat: number, lon: number } }, width: number } }
    | { polygon: { points: { { lat: number, lon: number } } } }

export type Marks = {
    add: (self: Marks, kind: Id, shape: Shape, params: { [string]: number | string }) -> (),
    near: (self: Marks, at: Leaves, kind: Id?) -> { { id: number, kind: Id, age_yr: number, strength: number, params: { [string]: any } } },
    remove: (self: Marks, id: number) -> (),   -- only marks of the caller's own kinds
}
```

- `add` takes a typed shape (the old `{ [string]: any }` is too loose to
  check); positions in degrees, sizes in metres. Rust anchors and
  simplifies it.
- `near` returns `id` and `strength`, so rules can tell a fresh crater
  from a ghost.
- `remove` ends a mark of the caller's own namespace (eased, folded), for
  mods whose marks end on their own events.
- New event rows `core:mark.born` and `core:mark.ended` (payload: `id`,
  `kind`, `end` reason), so rules can react to marks without polling.

## 6. Build order

For the build session, after 0c (particles with plate-frame `rest`, G8)
and with layer 1's tile context:

| Step | What | Check |
|---|---|---|
| M1 | Load `marks.toml` (kinds interned, vocabularies checked); the checker rules of §4.5 | the checker on core and the example mod |
| M2 | The store: record, arenas, host anchoring, the index, the `marks` process (fade, soften, overflow, overprint, fold), fold fields, save and load, the debug command | a mark rides its host exactly over 1 Gyr of plate motion; ends on subduction; budget overflow order; save round trip bit for bit; two runs equal |
| M3 | Craters: keyed impact draws, the floor, the dig rule, morphology, `apply_crater` reading `[crater]`; the viewer reads craters from `core:impact` (`CRATER_RATIO` and `RADIUS_KM` go) | crater volume conserved (as today); counts per Myr against §3.1 on the baseline seeds; the fixture's statistics drift stated |
| M4 | Drawing: `crater_bowl`, `ejecta_blanket`, `rays` with filtered evaluation and twins; tile gather and culling; the globe bake | twin test (1 mm, exact ids) on a crater preset; a fly-in from orbit to band 0 recorded without a pop |
| M5 | The Luau surface (§5.5), `core:marks.from_event` with the burn rule; lava, scarp and the rest from the debug command and presets | the example mod's `spore_scar` made, drawn and faded |
| M6 | `crater_field`; the bench poses (a crater preset at band 0, the saturated airless world at the cap) | frame budget; the cap test |

## 7. What this changes elsewhere

**In the tables** (drafted on this branch):

| Table | Change |
|---|---|
| `marks.toml` | columns `anchor`, `soften`, `fresh`, `overprint`; `look.materials` as named slots; `[settings]` `area_scaled`, `reference_radius`, `overflow`, `tile_cap`, `cull_contrast`, `kappa_floor_m2_yr`; the `[crater]` section; crater params reworked (`age_at_birth` dropped: birth time is in every record); `blowdown` and `avulsion` drafted (band 1 §7 proposed them); `fade = erosion` now counts burial too |
| `materials.toml` | `impact_melt`, `breccia` |
| example mod | `data/marks.toml` (`spore_scar`), a knob, a hook in `rules/spores.luau` |

**Proposed, not drafted:**
- `events.toml` (core's, when it exists): `core:impact` with payload
  (mark id, diameter, angle, heading), `core:mark.born`, `core:mark.ended`,
  and the placeholder kinds of §5.1.
- `fields.toml` / Rust declarations: `core:record_craters`,
  `core:record_volcanic`, `core:record_glacial`, `core:record_scars`
  (Rust fields, intensive, saved).
- `schedule.toml`: the port plan drops `[process.marks]` in 0c (an
  unregistered process fails); M2 brings it back.
- data-schemas §4.2: the `Marks` type of §5.5.
- impacts knobs: `impact_min_size` keeps its meaning (the rate's
  reference); its doc string ("smallest impactor counted") becomes "the
  size the rate counts from".

**Hand-kept copies found** (CLAUDE.md, one source of truth):
- `CRATER_RATIO` and `RADIUS_KM` in `app/src/input/interact.rs` (§3.2;
  M3 removes both).
- `apply_crater`'s literal 3 radii and 0.375 blanket factor in
  `impacts.rs`, which `[crater] ejecta_radii` replaces (M3).
- band 0 §2.4's table of kinds and their parameters, and data-schemas
  §2.6's list of kinds, repeat `marks.toml`. Data-schemas §2.6 now points
  here; band 0 §2.4 should include the kinds anchor of `marks.toml` when
  next edited. *Done (checked 2026-12-12, layer 1 plan): band 0 §2.4
  includes it.*

## 8. Decisions for review

Each was made unattended from Earth and the design notes. *Reverse* says
how to undo it.

1. **Marks anchor to a host particle and a plate-frame key,** with the
   plate read from the host. Subduction of the host ends the mark;
   collision folds it. *Reverse:* anchor to a plate id and a plate-frame
   position only (rifts then split marks by their stored plate, and
   subduction needs a separate check).
2. **Every crater ≥ 1 km is a mark** (`min_diameter_m`), and the impacts
   process samples down to it. Smaller craters and folded ones are the
   stateless `crater_field`. *Reverse:* raise the floor (fewer marks,
   more statistics) or lower it (budget fills on airless worlds sooner).
3. **Craters ≥ 2 leaf edges are dug into the sim as well;** smaller ones
   are marks only. *Reverse:* dig every crater (sub-leaf digs are lost
   in the leaf mean anyway) or none below a fixed size
   (`impact_min_size` as today).
4. **Budgets are densities** (scaled by area to Earth's radius), 4,096
   in all, 2,000 craters. *Reverse:* `area_scaled = false` for a fixed
   count.
5. **Overflow folds the least visible mark,** not the oldest. *Reverse:*
   `overflow = "oldest"` (a new vocabulary entry; may remove a sharp old
   crater on a desert while a faint young one stays).
6. **Ejecta and ray brightness fade by a `fresh` half-life on the crater
   row** (10⁵ yr at 1 bar, 10⁹ yr airless, log-interpolated by pressure),
   replacing the impacts plan's knob `impacts.ejecta_fade_yr`. One value,
   in the mark's row, read by the sim and the viewer. *Reverse:* make it
   a knob and have the row name it.
7. **Relief fade counts erosion and burial together** (`lost_m`).
   *Reverse:* erosion only; then craters in basins never fade except by
   overflow.
8. **Profiles soften by diffusion** (craters, scarps, moraines, slides,
   strandlines, earthworks), using band 1's scarp rule and a lunar floor
   of 5.5 m²/Myr. *Reverse:* `soften = "none"`: profiles keep their
   birth shape and only shrink.
9. **Dug craters draw only their residual** above the leaf's low-pass
   at the dig scale. *Reverse:* draw the full profile and subtract the
   leaf's sampled bowl at view time (needs the bowl's shape per leaf).
10. **Sub-leaf crater lakes are drawn, not simulated;** dug craters'
    lakes are sim water. *Reverse:* a per-mark water stock (state per
    mark, and a hydrology tie-in).
11. **No mark writes albedo or any field while it lives;** only the
    event's maker writes, at birth, and the fold at the end. *Reverse:*
    a look-to-field binding (fresh ejecta area into the leaf's albedo).
12. **No seafloor crater under water deeper than 2 impactor diameters;
    marine craters between 0.1 and 2.** *Reverse:* tune the two ratios;
    0 and ∞ give the old behaviour (every crater on the floor).
13. **Impacts move to keyed draws** (`keyed(IMPACTS, tick)`); worlds
    change once. *Reverse:* keep the sequential stream (every other
    process's draws then shift with the small impacts).
14. **The viewer's strike animation waits for the sim's crater** (the
    bolide's fall covers the delay), and `CRATER_RATIO` and `RADIUS_KM`
    go. *Reverse:* read the ratio from the frame's knob snapshot (the
    impacts plan's other option), still one source.
15. **Material slots are named** (`materials = { melt = "impact_melt" }`),
    not positional lists. *Reverse:* positional lists with each
    feature's slot order documented.
16. **Two new materials, `impact_melt` and `breccia`,** both coloured by
    the target rock (`tint = "source"`). *Reverse:* use `fresh_basalt`
    and `talus`.
17. **`blowdown` and `avulsion` are drafted as rows** (band 1 decision
    22 proposed them). They are made only by rules from layer 3 events,
    or the debug command until then. *Reverse:* remove the rows.
18. **Fold channels are four Rust leaf fields** (`core:record_*`), the
    start of the landform record. *Reverse:* one field per kind (more
    fields, mods could add channels) or a single generic "scarred"
    field.
19. **A kind can't make a field write;** feedback is always the event
    maker's (Rust, or a rule through the gate). This keeps mark kinds
    pure data. *Reverse:* a `feeds` column naming a field and amount,
    applied by Rust at birth.
20. **`tile_cap` 8 marks per context tile, chosen by visibility from sim
    state.** *Reverse:* no cap (cost unbounded on saturated worlds).
21. **The example mod gets a mark kind and a hook,** as the reference for
    mod authors. *Reverse:* move it into the spec as a sketch.
22. **Earthworks stay a Rust-made kind** (the brush), not a rule.
    *Reverse:* emit `core:action.terrain` and make the mark in Luau.

## 9. Open questions

1. **The crater budget on slow-eroding worlds.** An Earth whose land
   erodes at outcrop rates keeps ~3,200 craters ≥ 1 km, over the 2,000
   budget; the overflow folds the faintest, which is invisible in
   practice. Is a planet-wide count the right unit, or should the budget
   be per area of land? Default: per planet, area-scaled.
2. **Ocean impacts without a crater.** They still kill, loft dust and
   bring water. A tsunami event (layer 3) could leave a mark on coasts
   (a sheet of washed-in sand, `core:tsunami_deposit`). Not drafted.
3. **Marks across a rift.** A crater whose centre's plate rifts away from
   its far rim moves rigidly with its centre. Splitting the shape between
   two hosts is possible (one sub-mark per side) but not designed.
4. **Big volcanic provinces and ice sheets as marks.** A flood basalt
   (10⁵–10⁶ km²) is far bigger than a lava mark and belongs in the rock
   columns and the landform record; whether layer 3's eruption detector
   should make many lava marks over it, or only the last flows, is
   open. Default: only flows of the last ~1 Myr, by budget.
5. **Life on marks.** Crater lakes and hydrothermal crater floors as
   habitats (genesis), burn scars as succession, blowdowns as gaps: layer
   4 reads them through `w.marks:near`. Whether orders should have a
   "mark affinity" in their statistics is for layer 4.
6. **The player's view of history.** A "marks" map mode (every mark by
   kind and age) is cheap from the index; the growth §5 map modes list
   should take it.
7. **Sound and night.** Fresh melt glowing at night (impacts plan step 2's
   blackbody ramp) is a `fresh`-driven glow channel; whether marks get a
   glow output in the bake (as look bindings have) is for the night pass
   of the bench (band 0 §7).
