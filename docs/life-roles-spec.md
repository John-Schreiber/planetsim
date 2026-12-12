# Life roles spec: placeholder life by role, before procedural bodies

*Status: spec, build-free (2026-12-12, branch `life-roles-spec`). This is
layer 1's step 4 of [the replan](replan-human-scale.md#layer-1-human-scale-first)
("placeholder life instances by role"), which takes in procedural
vegetation B. Nothing here is built. The tables are DRAFT rows in
`crates/sim/data/roles.toml` that no code reads yet. Decisions for review
are in §9, open questions in §10, and the session's worklog is
`worklogs/2026-12-12-life-roles-spec.md`.*

Band 0 and band 1 need living things at body size before layer 4 makes
real bodies. This page says how layer 1 draws them: what the sim gives per
life region and order, how the species below the order are drawn on
demand, which simple shapes stand in for bodies, how they are placed,
moved and eased, how layer 4 replaces them without changing the
interfaces, and what it all costs.

**The owner's decisions this page builds on, not reopened here:**
- life is simulated to the order, with realms and trophic pyramids
  ([growth §1h](growth-directions.md#1-life-with-stakes));
- below the order, life is statistics drawn on demand;
- evolution is fully procedural and not railroaded to Earth: weird,
  unsettling life, with feathers apart from flight;
- names mix Latin and Greek roots with coined words, made by `sim-lore`
  (an LLM only offline);
- procedural vegetation B becomes these role placeholders.

The page has twelve parts:
0. words and ground rules;
1. what the sim gives, and what is drawn on demand;
2. placeholder looks: figures built from building blocks;
3. placement;
4. motion and change;
5. replacement by procedural bodies in layer 4;
6. budgets per band;
7. the Rust, TOML and Luau split, and mods;
8. requests on 0c, 0d, 0e and later layers;
9. decisions for review;
10. open questions;
11. hand-synced copies found.

## 0. Words and ground rules

| Word | Meaning |
|---|---|
| **order** | the unit of simulated life ([growth §1h](growth-directions.md#1-life-with-stakes)). Until layer 4's `Lineage` → `Order` refactor, an order is the taxonomy's order label over today's lineages (§1.3). |
| **region** | a life region: a node of the `CoarseView` at the cube level of the knob `life.regions_level` (`crates/sim/data/knobs/life.toml`; its doc string gives the count and size, its default is [port plan](port-plan-0c.md#39-evolution-and-life-regions) decision 2, which calls it `numerics.region_level`) |
| **role** | a `[[role]]` row in `roles.toml`: harvester, mover, shaper, or a mod's own ([growth §1f](growth-directions.md#1-life-with-stakes)). Roles say how an order looks and changes the ground; tiers say what it eats. |
| **figure** | a `[[figure]]` row: the placeholder look of an order in one role, as a list of building blocks whose parameters come from the order's traits and statistics (§2). |
| **building block** | a Rust shape generator with named parameters and anchors (§2.2): `stalk`, `crown`, `blob`, … |
| **species draw** | a representative species of an order in a region, made by a pure function of keys (§1.4). Drawn, never simulated. |
| **species cell** | a cell of `species_cell_m` where at most `species_per_cell` species of each order are drawn (`detail.toml` `[stand]`, included in §1.4; [band 1 §3.5](band1-spec.md#35-life-l1-placeholders-l4)). |
| **placement cell** | a cell on the grid keyed to an order's spacing, which holds its instance candidates ([band 1 §4.4](band1-spec.md#44-instances-placement-cells-thinning-and-cover)). |
| **instance** | one drawn individual (or one herd member, or one swarm cloud). |

**Ground rules**, from bands 0 and 1 and kept here:
- **Stateless and keyed.** Every species, instance, colour, pose and
  herd position is a pure function of integer keys, the world seed and
  presentation-time sim state. Coming back to a place shows the same
  life, changed only by the sim. No camera input except which tiles and
  LODs exist ([band 0 §4.2](band0-spec.md#42-what-is-a-pure-function-of-what)).
- **The sim never reads any of it.** Drawing life changes nothing in
  the world, and a run with life drawn is bit-identical to one without
  (the vegetation plan's `plates_draw_and_change_nothing` rule).
- **No Earth species.** Figures are named after shapes (`canopy`,
  `walker`, `drifter`), never taxa, and every look comes from traits,
  habitus words and body-form axes. Two worlds with different traits get
  different life from the same rows (§2.5).
- **One source.** Every constant is a row or a key in one TOML file, and
  this page includes those files rather than copying them.

## 1. What the sim gives, and what is drawn on demand

### 1.1 Per order, once: `OrderLook`

Computed when an order is born (or, before layer 4, when its first
lineage appears), cached, and rebuilt only when its traits change. The
viewer and the field guide read it.

| Item | Units | Layer 1 source | Layer 4 source | Declared in |
|---|---|---|---|---|
| id, name | — | the taxonomy's order node id (stable) and name | `Order` | Rust |
| traits | bitset | union of its lineages' traits, weighted by biomass above `min_role_weight` share | `Order` | Rust (`traits.toml` rows) |
| energy | photo, chemo, hetero | the dominant lineage's | `Order` | Rust vocabulary |
| realms | realm ids | placeholder: sea → `core:sunlit_sea` (plus `core:vents` for chemo at vents), land → `core:lowland`, from today's `Habitat` (decision 16) | `Order` (realms opened, `realms.toml`) | data |
| tier | tier id | `tiers.toml`'s `match`, on the order's traits | `Order` | data |
| role weights | 0–1 each | `roles.toml` `[[role]]` match, normalized; Luau `core:looks.role_weights` for edge cases | same | data + Luau |
| figure per role | figure id | best `[[figure]]` match per held role (§2.1) | same, or a procedural body (§5) | data + Luau |
| habitus | height, crown, crown size, openness, spacing, clumping, blade, twist, gloss, rough, contrast, colours, layer | `sim-lore`'s habitus of the order's dominant lineage (`habitus.toml`) | the order's look | data (`habitus.toml`) + Luau nudges |
| body-form axes | `form_a` .. `form_d`, −1.5..1.5 | the dominant lineage's | `Order` | Rust |
| derived | lifespan, group size, activity period, water dependence, mound building, clonal growth | Luau `core:looks.order_born`, from traits and size with Earth allometry ([band 1 §3.5](band1-spec.md#35-life-l1-placeholders-l4)) | same | Luau |
| tolerances | frost, salt, wind, shade, snow | Luau `core:looks.order_born`, from traits ([microclimate §10](microclimate-spec.md#10-what-µ-forces-on-0c-0d-0e-and-on-life-placement)) | stored order statistics with a spread (maybe) | Luau, later Rust |
| own inputs | `order:<key>` numbers | written by any mod's `core:looks.order_born` listener | same | Luau (a mod's) |

### 1.2 Per order and region: `OrderRegionStats`

Stored by the sim per region, published with each keyframe, and
interpolated by presentation time like any stock
([pace §2.3](pace-spec.md#23-interpolation-by-field-kind)).

| Item | Units | Layer 1 source (§1.3) | Layer 4 source |
|---|---|---|---|
| biomass | kg/m² | sum of its lineages' populations in the region, as biomass | the order's region biomass |
| richness | species, a real number | number of its lineages present in the region | the order's richness statistic |
| mean and spread of `log_mass` | log10 kg | biomass-weighted mean and SD over its lineages | the order's statistics |
| mean and spread of `pigment` | 0–1 | as above | as above |
| mean and spread of `thermal_c` (optimum) | °C | as above | as above |
| mean and spread of `water` (need) | 0–1 | as above | as above |

Spreads are floored at `spread_min` and take `spread_default` where the
source has nothing ([band 0 §3.3](band0-spec.md#33-life-order-statistics-and-roles-l1-placeholders-l4-for-real)'s
default knob). Both are in `[draw]` (§1.4).

### 1.3 Layer 1's source: orders from today's lineages

The life model after 0c still simulates lineages (species) per region
([port plan §3.9](port-plan-0c.md#39-evolution-and-life-regions)). Layer
1 doesn't wait for layer 4: an adapter, `LineageOrders`, groups each
region's lineages by their order node in the tree of life and computes
§1.1 and §1.2 from them. Means and spreads are then real (from the
member lineages), not defaults, and richness is the member count.

The adapter feeds **only the statistics**. Representative species are
drawn from those statistics by the same code layer 4 will use (§1.4), not
taken from today's lineages one by one (decision 2). So the code that
draws species is exercised for real in layer 1, and nothing downstream
changes when layer 4 replaces the adapter.

```rust
/// What the viewer, the field guide and the companion read about life.
/// Layer 1 implements it over today's lineages (`LineageOrders`); layer 4
/// over `Order`s. In `sim` (later `sim-life`), no Bevy.
pub trait LifeSource {
    /// The region view (cube level `numerics.region_level`).
    fn regions(&self) -> &CoarseView;
    /// Orders present in a region, by order id, with their statistics.
    fn orders_in(&self, region: RegionKey) -> &[(OrderId, OrderRegionStats)];
    /// The once-per-order record.
    fn order(&self, id: OrderId) -> &OrderLook;
}

pub struct OrderRegionStats {
    pub biomass_kg_m2: f32,
    pub richness: f32,        // real: species k exists by smoothstep(richness − k)
    pub mean: Axes,
    pub spread: Axes,
}

pub struct Axes { pub log_mass: f32, pub pigment: f32, pub thermal_c: f32, pub water: f32 }
```

### 1.4 Below the order: species and individuals, drawn on demand

Everything below the order is a pure function of keys. The constants:

```toml
{{#include ../crates/sim/data/roles.toml:draw}}
```

and band 1's stand section, which owns the species cell and its cap:

```toml
{{#include ../crates/sim/data/detail.toml:stand}}
```

**The species pool of an order in a region.** Species `k` = 0, 1, 2, …
exist up to `min(richness, pool_max)`; species `k` fades in or out by
`smoothstep(richness − k)` as richness moves, so a rising richness adds
species without reshuffling the others. Each has a key

```text
species key = hash(world seed, "species", order id, region key, k)       (SplitMix64, sim-core::rng)
```

and from it:
- **traits:** for each axis, `value = mean + spread · z`, with `z` the
  logistic quantile of a keyed uniform, scaled to unit variance and
  clipped at `truncate_sd` (decision 4). `z` is fixed per species, so as
  the region's mean and spread drift, the species drifts with them,
  smoothly;
- **abundance share:** a geometric series, `rank_k · (1 − rank_k)^k`,
  renormalized over the existing species. `k` is the species' rank
  (decision 5);
- **colour:** the order's habitus colours, shifted per species by
  `species_tint` × its pigment `z`, and darkened or lightened with its
  pigment value;
- **name:** made by `sim-lore`'s naming rules from the species key, so
  the field guide can name what the player picks. The same place gives
  the same name on every visit.

**Species per cell.** In each species cell (the tile level whose size is
nearest `species_cell_m`, so cells are Morton tiles and need no new
addressing), at most `species_per_cell` species of each order are drawn.
The weight of species `k` there is its abundance share × its suitability
at the cell centre (§3.1, the life responses with the species' own trait
values). The cell keeps the `species_per_cell` species with the smallest
keyed `−ln(u_k) / w_k` (weighted sampling without replacement,
Efraimidis and Spirakis 2006, with `u_k` from the cell key and `k`). So
common, well-suited species show in most cells, and rare ones in a few;
a species that suits the wet hollows shows there and not on the ridge.

**Individuals.** Each instance candidate (§3.3) takes one of its cell's
species: its second hash `u₂` picks from the cell's species weights,
tilted by each species' suitability at the candidate's own point. Then,
from the candidate key:
- **size:** the species' size × `exp(individual_cv · z)`, with `z` from
  the key, clipped as above;
- **colour:** the species' colours with `individual_tint` jitter;
- **pose:** yaw, a small lean, the motion phase.

**Density** comes from biomass, not from the draw: see §3.

```rust
/// In `sim-detail`. Pure: same inputs, same outputs, on every machine.
pub fn species_pool(seed: u64, look: &OrderLook, region: RegionKey, s: &OrderRegionStats, d: &Draw)
    -> ArrayVec<SpeciesDraw, POOL_MAX>;
pub fn cell_species(seed: u64, cell: TileKey, pool: &[SpeciesDraw], suit: impl Fn(&Axes) -> f32, cap: usize)
    -> ArrayVec<(u16 /* k */, f32 /* weight */), 4>;
pub fn individual(seed: u64, candidate: CandidateKey, sp: &SpeciesDraw, d: &Draw) -> Individual;

pub struct SpeciesDraw {
    pub key: u64, pub order: OrderId, pub region: RegionKey, pub k: u16,
    pub exists: f32,          // smoothstep(richness − k)
    pub share: f32,           // abundance share
    pub axes: Axes,           // its trait values
    pub colours: [LinearRgb; 3],
}
```

### 1.5 What changes when

| Change in the sim | What the viewer shows | How |
|---|---|---|
| biomass rises or falls (tendencies) | stands thicken or thin; herds grow or shrink | instance thresholds by rank, `grow_margin` ([band 1 §4.4](band1-spec.md#44-instances-placement-cells-thinning-and-cover)) |
| mean or spread drifts | species' sizes and colours drift | fixed `z` per species |
| richness rises or falls | a species fades in or out | `exists = smoothstep(richness − k)` |
| an order arrives in or leaves a region | its life grows in or shrinks away | `order_appear`, `order_vanish` eases (§4.5) |
| a cell's species set changes, or an order's figure changes | the old set shrinks as the new grows | `role_switch` ease (§4.5) |
| traits change (speciation, layer 4) | a new figure or parts | the order's look is rebuilt, eased as `role_switch` |

## 2. Placeholder looks: figures built from building blocks

### 2.1 From an order to its figures

1. The order's **role weights** come from `[[role]]` match terms
   (`roles.toml`), normalized. Every role with a weight of at least
   `min_role_weight` is drawn, and gets that share of the order's
   biomass. Most orders hold one role.
2. For each held role, the **figure** is the highest-scoring `[[figure]]`
   row of that role. A figure's `match` uses the role's terms plus
   `realm_any`, `habit_layer_any` (the habitus layer: canopy, ground,
   climber, crust), size bounds and input bounds. Ties go to file order.
3. **Luau may override** the figure per role in `core:looks.order_born`,
   for cases a table can't say.

The roles themselves, with the shaper row's new sessile-animal term
(decision 6):

```toml
{{#include ../crates/sim/data/roles.toml:roles}}
```

### 2.2 The building blocks (Rust)

Each block is a Rust generator that builds a mesh piece from its
parameters, exposes **anchors** for the parts that attach to it, and
writes per-vertex motion attributes (§4). Lengths are in metres; shares
are 0–1. The anchors are the
[3D organisms plan's](deprecated/procedural-3d-organisms.md#2-hybrid-3d-geometry-builder-sketch3d--anatomy3d)
`Anatomy3D` points, so layer 4's bodies attach to the same names (§5).

| Block | Parameters | Anchors it gives | Built as | Typical use |
|---|---|---|---|---|
| `stalk` | `length_m`, `radius_m`, `taper`, `bend`, `ribs`, `segments`, `droop` | base, tip, along | swept tapered tube | stems, columns, spines, spore towers, sea-lily stalks |
| `crown` | `radius_m`, `height_m`, `shape` (0 spire, 0.5 round, 1 umbrella), `openness`, `lumps` | top, surface, base | superellipsoid with cut-outs (openness) and noise lumps | canopies |
| `blob` | `radius_m`, `squash`, `stretch`, `lumps` | top, surface, head, tail, belly, sides, base | superellipsoid | heads, bodies, cushions, domes, bells, fruit |
| `blade` | `length_m`, `width_m`, `curl`, `twist`, `droop` | base, tip, along | ribbon | leaves, vanes, fins, kelp blades |
| `fan` | `radius_m`, `spread_deg`, `ribs`, `cup` | base, surface | ribbed sector | tail fans, fan crowns, fins |
| `filament` | `length_m`, `radius_m`, `curl` | base, tip | thin swept tube | tentacles, threads, tendrils, antennae |
| `segments` | `count`, `length_m`, `radius_m`, `taper`, `arch` | head, tail, back, belly, sides, along, surface | chain of blended ellipsoids | bodies of walkers, crawlers, swimmers |
| `limb` | `length_m`, `radius_m`, `joints`, `splay_deg` | base, tip | jointed tube | legs, arms |
| `wing` | `span_m`, `chord_m`, `vane` (0 membrane, 1 vane) | base, tip | membrane or vane fan | wings |
| `shell` | `radius_m`, `whorls`, `flare`, `ribs` | base, top, surface | lathed spiral | shells, vases |
| `tuft` | `length_m`, `density` | — | cards along the parent's surface | feathers, plumes, fur, bristles |
| `spot` | `radius_m` | — | small discs on the parent's surface | eyes, eyespots, glow organs |
| `sheet` | `material`, `cover` | — | no mesh: the ground bake's cover channel with a `materials.toml` surface | mats, crusts, films, carpets |

Every part also takes the generic keys `name`, `on`, `at`, `count`,
`arrange` (single, radial, along, pairs, cluster, scatter), `tilt_deg`,
`colour`, `skin`, `flex`, `season` and `when` (§2.7's schema).

**Skins** (Rust material classes): `matte`, `waxy`, `glossy`,
`translucent`, `chitin`, `emissive`. Every skin keeps roughness at 0.5
or above (the owner's low-sheen rule, whose one exception is fresh lava
glass, band 0 decision 10), so `glossy` is the low end of that range, not
a mirror; emissive skins glow only in the dark.

### 2.3 Inputs and values

A block parameter is a number or a mapping from one **input**:

```text
{ from = "<input>", ramp = [[x, y], …] }      piecewise linear, clamped
{ from = "<input>", scale = a, add = b }      a·x + b
  … times = "<input>"                         then multiplied by another input
  … jitter = j                                then × (1 + j·(2u − 1)), u per species
```

| Input | From | Meaning |
|---|---|---|
| `size_m` | species draw (`log_mass`, `size_from = "mass"`) or habitus height (`size_from = "habitus"`) | the individual's linear size |
| `log_mass`, `pigment` | species draw | trait values |
| `height_m`, `crown`, `crown_size`, `openness`, `spacing`, `clumping`, `blade`, `twist`, `gloss`, `rough`, `contrast` | the order's habitus, height scaled by the species' size | the words' look |
| `form_a` .. `form_d` | body-form axes | proportions |
| `group_size`, `lifespan_yr` | Luau, once per order | derived |
| `u` | the species key | a per-species uniform |
| `trait:<id>` | the order's traits | 1 if it carries the trait, else 0 |
| `order:<key>` | any `core:looks.order_born` listener | a mod's own number (§7) |

Inputs are a Rust vocabulary except `trait:` and `order:`, which take any
id. A figure that names an unknown input fails the checker.

**Colour.** `primary` is the habitus colour (the colour word's hue, the
pigment's lightness: owner decision 2026-12-02), `secondary` is
`colour2`, `accent` is the colour word's complement at the same
lightness, and `dark` is the pigment at its maximum. All shift per species
and per individual as §1.4 says.

### 2.4 The figures

Seventeen core figures cover the roles the brief names. Each is one row;
the table says what makes it read as itself and where weirdness comes in.

| Group | Figure | Role | Layer, placement, motion, far | Built from | Where the weirdness comes from |
|---|---|---|---|---|---|
| Plants | `canopy` | harvester | canopy, stand, sway, shell | `stalk` + `crown`; options: `blade` fans, `tuft` plumes, `blob` fruit, `spot` glow | crown shape, openness and lumps from words; black vanes where `blade` is high; feathered crowns with `core:plumage` |
| | `shrub` | harvester | ground, stand, sway, shell | radial `stalk`s + `blob` foliage; `filament` snares with `core:carnivorous_leaves` | stem count and splay from openness and crown; twist |
| | `herb` | harvester | floor, stand, flutter, shell | `blade` rosette; stalked `blob` head with flowers, spores or fruit | blade width from `blade`, curl from `twist` |
| | `carpet` | harvester | floor, cover, still, cover | `sheet` (cushion floor) + low `blob` domes | the order's colour on papillae |
| | `crust` | harvester | floor, cover, still, cover | `sheet` (`bio_crust`, new) | colour only |
| | `film` | harvester | floor, cover, still, cover | `sheet` (microbial mat) | colour only |
| | `sea_forest` | harvester | water column, stand, stream, cover | clustered flexible `stalk`s + `blade`s along them | translucent blades, density from openness |
| Movers | `walker` | mover | ground, herd, walk, group | `segments` body + `limb` pairs + `blob` head; options: eyes, plumage crest and tail `fan`, fur `tuft`, spines, head `filament`s, glow | segment and leg count from `core:exoskeleton`; taper, arch, splay and head length from the form axes; feathers without flight |
| | `crawler` | mover | ground, solitary, crawl, speck | long `segments` + head `filament`s | segment count from `form_a`; tentacled heads |
| | `swarm` | mover | ground, swarm, stream, speck | tiny `segments` + `limb`s | — (seen as a cloud) |
| | `flyer` | mover | air, swarm, fly, speck | `blob` body + one or two `wing` pairs (`form_b`) | membranes or vanes by `core:plumage`; four-winged flyers |
| | `swimmer` | mover | water column, swarm, swim, speck | `segments` + tail `fan` + side `blade`s | fin spread and arch from form axes |
| | `drifter` | mover | water column, swarm, swim, speck | translucent `blob` bell + `filament`s | bell shape and thread count from form axes; glow |
| Shapers | `microbial_mat` | shaper | floor, cover, still, cover | `sheet` + `blob` domes where the mat builds up | — |
| | `reef` | shaper | seabed, reef, still, cover | massive `blob` heads, branching `stalk`s, `filament` polyps | branching from openness, massiveness from `form_a` |
| | `rot_floor` | shaper | floor, cover, still, cover | `sheet` (cushion floor) + spore-tower `stalk`s with glowing tips | the weird forest's floor ([band 0 §1.4](band0-spec.md#14-a-weird-forest)) |
| | `sessile` | shaper | seabed, colony, sway, cover | `stalk` + radial `filament` arms, or a `shell` vase | stalk length from `form_a`, arm count from `form_b`, segmented with `core:hard_parts` |

Mounds of eusocial burrowers are not a figure: band 1's `mounds` feature
draws them, and Luau's `order_born` says which orders build them
([band 1 §2.5](band1-spec.md#25-life-order-statistics-o)).

### 2.5 Why weird life reads as weird

- **No figure is an Earth body plan.** `walker` is segments, limbs and a
  head with counts and proportions from traits and form axes: six-legged
  armoured grazers, two-legged feathered ones and long-headed tentacled
  ones all come from the same row, and nothing pulls them toward
  quadrupeds.
- **Traits add parts where they are, not where Earth put them.**
  `core:plumage` adds plumes to a canopy, a crest and tail fan to a
  walker, vanes to a flyer's wings; `core:bioluminescence` adds glow to
  whatever carries it; `core:tentacles` adds threads to heads, reef
  heads and stalks.
- **The words shape the stand.** Habitus words already make spire
  forests, fan crowns and black-vaned columns ([band 0 §1.4](band0-spec.md#14-a-weird-forest)).
- **Colour follows the colour word and pigment, not green.** A dim red
  sun makes dark canopies because the order's pigment is high, not
  because a figure says so.
- **The check** (band 0 open question 4): a contact sheet example (`cargo
  ex figures`, layer 1 build) draws every figure on three test worlds
  with different stars, traits and words, so the owner can see they
  don't converge (§10, question 2).

### 2.6 Meshes, LODs and impostors

- **One mesh per species and LOD,** built in Rust on a worker the first
  time the species is drawn, from its figure and its `SpeciesDraw`, and
  cached by (figure, species key, LOD) with least-recently-used eviction.
  At most `species_in_view` species are resident and
  `mesh_build_per_frame` are built per frame; a species waiting for its
  mesh draws as its impostor or cover meanwhile, then cross-fades in.
- **Individuals share their species' mesh.** Per-instance variation is
  scale, yaw, lean, tint and motion phase in the instance record (48 B,
  [band 1 §5.2](band1-spec.md#52-memory)).
- **LODs:** LOD0 and LOD1 at band 0, LOD2 at band 1, then octahedral
  impostors baked per species on the GPU (8×8 views of 64²), then the
  figure's `far` representation: the canopy shell, the bake's cover
  channel, a group glyph or specks. Triangle caps per LOD are the
  budget's `lod_tris` (§6). The generator lowers segment counts and drops
  parts below a size in pixels at each LOD, so silhouettes keep their
  main shape.
- **Far colour.** Every figure reports its mean colour and its cover per
  instance, which the shell, the impostors and band 2's canopy texture
  use, so the tone of a stand is the same at every distance (§3.6).

### 2.7 The schema and the rows

The schema of the new tables:

```toml
{{#include ../crates/sim/data/roles.toml:figure_schema}}
```

The harvester figures:

```toml
{{#include ../crates/sim/data/roles.toml:figures_plants}}
```

The mover figures:

```toml
{{#include ../crates/sim/data/roles.toml:figures_animals}}
```

The shaper figures:

```toml
{{#include ../crates/sim/data/roles.toml:figures_shapers}}
```

## 3. Placement

### 3.1 Biomass from the region down to a point

An order's biomass is known per region (§0). It is spread over the
ground by **suitability**, in two stages, so it sums back to the region:

1. **Region → leaf.** Each leaf's suitability `S_leaf` uses the leaf's
   own fields (temperature, soil moisture, regolith, slope) against the
   order's statistics, with the life responses below. The leaf gets
   `B_region × S_leaf / mean(S_leaf over the region's leaves)`. The mean
   is a run reduction over the region's leaves (Morton runs, port plan
   §2.3), recomputed when the region's keyframe changes. Exact.
2. **Leaf → point.** Inside a leaf, µ's climatological outputs
   ([microclimate §1.3](microclimate-spec.md#13-outputs)) make a point's
   suitability `S_point`. The point gets `B_leaf × S_point / S̄`, where
   `S̄` is the leaf's mean suitability from the aggregate µ
   ([microclimate §5.2](microclimate-spec.md#52-band-4-and-out-the-aggregate-µ)).
   Approximate, to the aggregate µ's accuracy (decision 11).

Suitability is the product of the **life responses**, read from
`microclimate.toml`, with each order's (or species') statistic or
tolerance. Only climatological outputs are read: the season setting and
the hour never move a plant.

```toml
{{#include ../crates/sim/data/microclimate.toml:life_response}}
```

A `gaussian` response compares the output with the statistic's mean and
spread; a `limit` response is 1 up to the order's limit and thins over
`limit_spreads` spreads beyond it, so treelines, frost-hollow edges,
salt fringes and bog edges are gradients ([band 1 §3.5](band1-spec.md#35-life-l1-placeholders-l4)).
For a species, the same responses use the species' own trait values
(§1.4), which is how species sort along a slope inside a cell.

### 3.2 Strata, in order

1. **Canopy and seabed figures** first, from the open stratum.
2. Their **cover** feeds µ's floor stratum
   ([microclimate §3.11](microclimate-spec.md#311-the-canopys-floor-climate)).
3. **Floor figures** (herbs, carpets, crusts, films, floors) next, from
   the floor stratum where cover is above zero, with the `shade`
   response.
4. **Movers, flyers and swimmers** last: they read the ground they
   forage on (their food's cover, water distance), not a stratum.

No order depends on one placed after it, so there is no cycle.

### 3.3 Stands: grids tied to spacing

Exactly band 1's rule ([§4.4](band1-spec.md#44-instances-placement-cells-thinning-and-cover)),
with the density made explicit:
- **Spacing.** An order's mean spacing `s` is the habitus `spacing` ×
  the crown width (the figure's footprint for its median species). `s`
  picks the placement level: the tile level whose size is at least
  4 `s`.
- **Candidates.** One stratified candidate per sub-cell of size ≈ `s`,
  jittered by the seed, with a hash rank `r` in [0, 1). The candidate key
  is (order, placement cell key, sub-cell index), never a render tile.
- **Density.** The figure's cover is `c = 1 − exp(−B_point /
  cover_half_kg_m2)` (a Beer-like saturation), times the role share. The
  expected count per sub-cell is `c × s² / footprint area`, capped at 1,
  × the clumping field. A candidate exists where `r` is below it; scale
  eases in over `grow_margin` above its rank, so a thickening stand grows
  rather than pops.
- **Species.** Each existing candidate takes a species from its species
  cell as §1.4 says. Where the weights move, a candidate near a species
  boundary shrinks and regrows as the other species, over the same
  margin.
- **Shell.** Stands with `s` below `shell_spacing_m` or height below
  `shell_height_m` are drawn at band 1 as the canopy shell, not
  instances (band 1).
- **Caps.** At most `species_per_cell` species of an order per species
  cell; all orders together within the band's `organisms` and the
  figure's budget class (§6).

Both bands read the same candidate list, so a stem seen from band 1 is
the same stem at band 0. Only the LOD changes.

### 3.4 Covers: carpets, crusts, films, mats and floors

Figures whose first part is a `sheet` write the ground bake's cover
channel (band 0 §4.5) with their material and the order's colour
(`tint = "order"`), at cover `c` from §3.3. Their other parts (domes,
spore towers) are clutter-sized instances placed as stands at their own
spacing, at band 0 only. A sheet has no instances to thin, so it needs no
far form: band 2's texture reads the same cover.

### 3.5 Movers, flyers and swimmers

Animals are counted, not spaced:
- **Individuals** per m² = the role's biomass at the point / the
  species' body mass (`10^log_mass`).
- **Groups** per m² = individuals / `group_size` (Luau, from
  `core:sociality`, `core:schooling`, `core:eusociality` and size).
  Solitary orders have a group size of 1.
- **Group placement** is a grid at the group spacing
  `1/√(groups per m²)`, keyed by (order, cell, **day epoch**), the
  `herds` mosaic process of `bands.toml`. Each day of the view the groups
  are elsewhere; within a day they are a stationary snapshot (§4.4).
  Suitability for a group adds water distance, weighted by the order's
  water dependence, so herds gather toward water holes as the grazed
  plain needs ([band 1 §1.6](band1-spec.md#16-a-grazed-plain-with-mounds-and-herds)).
- **Members** sit around the group centre in a keyed packing at
  `spacing_bodies` body lengths, mostly facing one way:

```toml
{{#include ../crates/sim/data/detail.toml:movers}}
```

- **Swarms** are GPU particle clouds around anchors: instances of the
  host order they feed on (the dominant harvester in the cell) or the
  ground. They are not individually pickable; the cloud is, through its
  anchor (decision 9).
- **Flyers** are flocks at a height from their size, circling an anchor
  over the ground they forage on; band 0 draws meshes, band 1 specks.
- **Swimmers and drifters** draw only where band 0 shows water: at the
  surface and through water shallower than ~2 m (band 0 decision 17).
  Deeper, they and reefs are a tint in the water colour.

### 3.6 Thinning that keeps cover constant

Band 1's rule, unchanged: past a band's view, instances fade by rank
(highest first, dithered), and the next representation takes up the
cover they drop (the canopy shell, band 2's canopy texture). Because
every figure reports its cover and mean colour (§2.6), a stand's tone is
the same at every distance. Movers fade to their group glyph, which has
the herd's footprint and mean colour; flyers and swarms to specks in the
bake with the same count per area.

### 3.7 Disturbance and recovery

Inside a burn or lava mark, or a phase of the fire mosaic, ground age `a`
pins the stand's stage: a figure's instances reach full size at `a ≈
establish_share × lifespan`, and its cover follows. Films, crusts and
herbs (short lives) come back first, then shrubs, then canopies: the
succession the vegetation plan's part E wanted, with no stored state
([band 0 §4.4](band0-spec.md#44-time-stationary-samples-of-fast-processes),
[marks spec](marks-spec.md)).

## 4. Motion and change

### 4.1 Two clocks

From the [pace spec §1](pace-spec.md#1-the-clocks): fast motion reads the
**view clock** (wall time) for its phase and **presentation time** for
its state. A canopy sways at the same speed at every pace; how hard it
sways comes from the wind at presentation time and µ's wind exposure.
Nothing in this section is sim state.

### 4.2 Per-vertex motion attributes

Every building block writes, per vertex, `anim = (phase along the part,
flex, side, part id)`, the 3D organisms plan's format. One vertex-shader
term per motion style moves the vertices; there are no skeletons and no
CPU updates. The constants:

```toml
{{#include ../crates/sim/data/roles.toml:motion}}
```

- **sway** (stands, sessile animals): a bend growing with phase²,
  amplitude from wind × `wind_exposure` × flex, frequency from height.
  Gusts are a travelling phase across the stand from the wind vector
  ([band 1 §1.5](band1-spec.md#15-a-stand-mosaic-in-a-humid-lowland)), so
  a canopy shows waves, not a beat.
- **flutter** (herbs, blades): small, fast, per blade.
- **stream** (sea forests, swarms): slow waves along the part, driven by
  wave energy in water and wind in air.
- **walk, crawl, swim, fly:** limbs swing by `side` and `part id`; a body
  wave runs along `phase`; wings sweep. Frequencies scale with body mass.

Each instance's phase offset comes from its key, so neighbours never
move in step.

### 4.3 Herds and flocks as stationary snapshots

A herd's place is a **stationary snapshot**: one draw per day epoch
(§3.5), as band 0 draws every fast process
([band 0 §4.4](band0-spec.md#44-time-stationary-samples-of-fast-processes)).
Within the snapshot, on the view clock, members graze and walk in place:
each wanders a keyed loop of at most `wander_bodies` body lengths at the
walking speed `√(froude · g · L)`, so the herd is alive without moving
across the map. Flocks circle their anchor on keyed orbits. At play pace,
the day epoch changes faster than it can be shown, so the `herds` mosaic
holds still above the hold pace (`bands.toml [mosaic] hold_factor`) and
cross-fades epochs over `blend_s`, as every mosaic does.

### 4.4 Activity and season

- **Activity period** (Luau: day, night, twilight, from
  `core:nocturnality`, eyes and endothermy): outside it, walkers rest
  (still, lying pose), flyers settle on the ground or their hosts, and
  glow comes on for night-active glowing orders. Read from the view
  clock's hour.
- **Season** is a view setting (band 0 decision 3). Parts marked
  `season = "growing"` shrink away in the winter view for orders with
  `core:deciduous`.

### 4.5 Life changes in the sim, eased

Discrete life changes come in the sim's change list with a timestamp and
play when presentation time passes it
([pace §3.5](pace-spec.md#35-the-classes)):

```toml
{{#include ../app/assets/pace.toml:life_eases}}
```

- **`order_appear`, `order_vanish`:** the ease scales the order's
  instance thresholds, so its organisms grow in or shrink away by rank,
  and its cover with them. The ease touches the threshold, not each
  instance (pace §3.4).
- **`role_switch`:** an order's figure changes, or a species cell's set
  changes: the old instances shrink by rank while the new grow, and the
  cover colour cross-fades.
- **Continuous change needs no ease.** Biomass, means, spreads and
  richness are tendencies, interpolated one tick behind; `grow_margin`
  and `exists = smoothstep(richness − k)` turn them into growth.

## 5. Replacing placeholders with procedural bodies (layer 4)

Layer 4 brings the `Order` model and procedural bodies
([3D organisms plan](deprecated/procedural-3d-organisms.md),
[procedural evolution](deprecated/procedural-evolution.md) phase 3). It
should replace what is drawn without changing how it is placed, moved,
budgeted or eased. The seams:

| Interface | Layer 1 | Layer 4 | Unchanged |
|---|---|---|---|
| `LifeSource` (§1.3) | `LineageOrders` adapter over lineages | `Order` implements it | the trait, `OrderLook`, `OrderRegionStats` |
| species draws (§1.4) | pure functions in `sim-detail` | the same functions | keys, so the same place shows the same species |
| `BodyProvider` | `FigureBodies`: builds from `[[figure]]` rows | `ProceduralBodies`: builds from the blueprint and part graph | the trait and `BodyMesh` |
| `BodyMesh` | positions, normals, colour + skin, `anim`, indices, `Anatomy3D` anchors, bounds, far colour and footprint | the same | the vertex format and the motion shader |
| placement, thinning, eases, budgets | §3, §4, §6 | the same | everything |

```rust
/// Builds one species' mesh at one LOD. In `sim-detail` (headless).
pub trait BodyProvider {
    /// Whether this provider can draw the order (a procedural provider
    /// may cover some frames first).
    fn covers(&self, look: &OrderLook, role: RoleHandle) -> bool;
    fn build(&self, look: &OrderLook, role: RoleHandle, sp: &SpeciesDraw, lod: Lod) -> BodyMesh;
}

pub struct BodyMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[i8; 4]>,
    pub colour: Vec<[u8; 4]>,     // linear RGB + skin class
    pub anim: Vec<[u8; 4]>,       // phase along the part, flex, side, part id
    pub indices: Vec<u32>,
    pub anchors: Anatomy3D,
    pub far_colour: LinearRgb,
    pub footprint_m2: f32,        // ground covered, for cover and density
}
```

**The switch-over, per order.** The viewer asks providers in order
(procedural first once it exists) and takes the first that `covers` the
order; the figure provider covers every order, so it stays the fallback
for anything the procedural one can't draw yet. Figures also stay as the
source of a mod's looks until mods can author part graphs.

**The swap test.** On the bench scenes, each covered order is drawn with
both providers, and per tile the cover and mean colour must agree within
a tolerance (proposed: 5 % cover, ΔE 5). So switching to real bodies
changes how life looks up close, not the tone of the landscape. The
footprint and far colour are the contract.

## 6. Budgets per band

Life's share of bands 0 and 1, as draft data. Instance totals stay in
`bands.toml` (the `organisms` column, included in
[band 0 §4.3](band0-spec.md#43-octave-and-instance-limits-per-band)); these rows
split them by class and own life's GPU time, memory and CPU time:

```toml
{{#include ../crates/sim/data/roles.toml:budget}}
```

- **Classes lend.** A class that uses less than its share lends the rest,
  plants first, so a lifeless shore gives its budget to the mats.
- **Over budget, move the range, not the life.** If a view needs more
  instances than its class has, the instance range of that class shrinks
  (its fade starts nearer) and the shell, impostors or cover take up the
  rest with the same cover. The levers after that are band 1's (§5.1
  there): a larger `shell_spacing_m`, a shorter `instance_fade`.
- **Bands 2 and up** draw life only through the ground bake (cover
  channel, canopy texture), priced in ground shading.
- **CPU:** species pools per region and cell species are cheap (tens of
  hashes); mesh builds are the cost, capped by `mesh_build_per_frame` on
  workers; impostor bakes run on the GPU, at most two per frame inside
  `gpu_ms`.
- **The band 0 bench** (layer 1 step 6) prices these numbers on the
  weird forest, the grazed plain and the mat shore, and the measured
  split replaces these rows.

## 7. Rust, TOML and Luau; mods

The owner's rules ([replan, "The split"](replan-human-scale.md#the-split)):
Rust for what runs per instance, vertex or pixel; TOML for tables and
coefficients; Luau for once-per-order decisions; everything a mod might
change works in a release build.

| Part | Rust (fixed vocabulary, hot loops) | TOML (mod-extendable) | Luau (once per order) |
|---|---|---|---|
| Life source | `LifeSource`, `LineageOrders`, region views | — | — |
| Roles | role matching | `roles.toml` `[[role]]` | `core:looks.role_weights` edge cases |
| Figures | building blocks, inputs, skins, anchors, mesh build, LODs, impostors | `roles.toml` `[[figure]]` | `core:looks.order_born` may pick a figure per role and write `order:<key>` inputs |
| Species and individuals | pools, cell species, quantiles, keys | `roles.toml` `[draw]`; `detail.toml` `[stand]` | — |
| Order-level derived values | — | — | `core:looks.order_born`: lifespan, group size, activity, water dependence, tolerances, mounds, clonal growth |
| Suitability | the responses' curves, downscaling | `microclimate.toml` `[[life_response]]` | tolerances (above) |
| Placement | placement cells, ranks, thinning, cover, groups, swarms | `detail.toml` `[stand]`, `[movers]`; `bands.toml` | — |
| Motion | motion styles (vertex terms), clocks | `roles.toml` `[motion.*]` | — |
| Eases | the ease table | `pace.toml` `[[ease]]` | — |
| Budgets | enforcement, the bench | `roles.toml` `[[budget]]`; `bands.toml` `organisms` | — |
| Names | `sim-lore` naming from species keys | name tables (exist) | — |

**What a mod can add without recompiling:**
- a **new role** with existing layers, placements and motions (the
  example mod's `glower`);
- a **new figure** made only from existing building blocks, inputs and
  skins, for any role, or a patch to a core figure
  (`target = "core:figures/canopy"`, appending a part);
- **its own inputs**: numbers its `core:looks.order_born` listener writes
  as `order:<key>`, read by its figures' parameters;
- new **life responses** for its own tolerances (microclimate);
- retuned `[draw]`, `[motion.*]` and budget shares, by patch.

**What needs Rust** (the checker says "needs Rust"): a new building
block, input, skin, motion style, placement rule, far representation or
drawing layer.

**The example mod** adds the `lantern_cluster` figure for its `glower`
role: pale stalks with glowing bulbs, sized by its own input
`order:lantern_scale`:

```toml
{{#include ../mods/example/data/roles.toml}}
```

**Checker additions.** Every role has at least one figure; every figure's
role, budget class, blocks, inputs, materials, `on` references and `when`
ids resolve; every block parameter is in range; `[[budget]]` shares sum
to 1 per band and name each class some figure uses; every
`[motion.*]` style is a Rust style.

## 8. Requests

**On 0c (life regions, [port plan §3.9](port-plan-0c.md#39-evolution-and-life-regions)):**
1. **Readable regions.** Expose the region view to readers: `region_of`
   for a leaf and for a point (key arithmetic), the region's leaf runs,
   and region keys that stay fixed (regions are a fixed level, not
   adaptive).
2. **Per region, per lineage, in the frame snapshot:** biomass in kg/m²,
   and per lineage its order node id (stable across ticks), traits,
   energy, habitat, body-form axes, mean log mass, pigment, thermal
   optimum and tolerance, water need, and the look words `sim-lore`'s
   habitus reads. Most exist today; they must survive the port and be
   readable app-side, which is what `LineageOrders` needs.
3. **Order changes in the change list:** `order_appear` when the first
   lineage of an order gains population in a region, `order_vanish` when
   the last loses it, with sim timestamps (pace §8's request 3, given a
   definition here).
4. **`core:life_cover`'s formula** documented in its declaration, with
   its constants as knobs, so the band 2–4 cover the viewer derives from
   figures can be checked against it (decision 13).

**On 0d:** stored refinement must not change region keys or species cell
keys (both are fixed tile levels). The pulse test's biomass series
covers life; no more.

**On 0e:** the top material and regolith depth per point (crusts favour
rock, canopies need soil depth: a life response on regolith once it
exists); the ocean shells' water clarity, for how deep swimmers, reefs
and sea forests show (with layer 5's water optics); `core:salinity`
for real, for the brine realm.

**On layer 1's other steps:**
- *microclimate:* the life responses and the two strata, as this page
  uses them;
- *marks:* burn and lava ages, read for recovery (§3.7);
- *band 0 bench:* the weird forest, grazed plain and mat shore with life,
  pricing §6;
- *retire the focus patch:* `sim-lore`'s per-region stand becomes
  placement (§3);
- *pace:* `present.rs` evaluates the life eases.

**On layer 2:** band 2's canopy texture reads the figures' far colour and
cover, so band 1 meets it with no step.

**On layer 3:** picking an instance opens the species' field-guide card
(name, order, realm, tier), keyed by its species key; adopted orders are
highlighted; player actions on life ease as `player_edit`.

**On layer 4:** the `Order` model implements `LifeSource`; real realms
replace §1.1's placeholder; tolerances become stored statistics with a
spread; richness is simulated; `ProceduralBodies` implements
`BodyProvider` (§5).

**On layer 5:** translucent and emissive skins in the physical shading,
the night pass of the bench (glow), and canopy wind waves under light.

## 9. Decisions for review

Each was made unattended from Earth and the design notes. *Reverse* says
how to undo it.

1. **Figures are rows in `roles.toml`,** one per (order, role), built only
   from Rust building blocks. *Reverse:* a separate `figures.toml`, or
   extend `looks.toml` (which holds the ground bake's bindings).
2. **Layer 1 draws species from order statistics, not from today's
   lineages.** The lineages only feed means, spreads and richness, so the
   draw code is layer 4's from the start. *Reverse:* draw the top
   lineages of each order directly (real names now, rewritten in layer 4).
3. **A species pool per (order, region)** with a stable index `k`, and
   at most 3 species per order per species cell, chosen by keyed weighted
   sampling. *Reverse:* draw species per cell independently (more
   variety, no shared names across a region).
4. **Logistic quantiles** for the draws (one `ln`, deterministic with
   `DetMath`), clipped at 2.5 spreads, instead of a probit
   approximation. *Reverse:* a rational probit in `sim-core`.
5. **Geometric-series abundance** with `rank_k` 0.4. *Reverse:* a
   log-series or Zipf weight in `[draw]`.
6. **Sessile heterotrophs are shapers** (a new term on the shaper row);
   otherwise they held no role. *Reverse:* a fourth core role
   (`core:sessile`), or a harvester term.
7. **Mats, crusts, films and carpets are bake covers** (`sheet`), with
   instances only for their domes and towers near the eye. *Reverse:*
   instanced mats (costly, no visible gain at 1 m).
8. **Herds are stationary snapshots per day epoch**, members walking in
   place on the view clock; no herd state. *Reverse:* store herd
   positions as marks (budget), for adopted orders only.
9. **Swarms are GPU particle clouds** anchored on hosts or the ground,
   pickable only as a cloud. *Reverse:* CPU-placed members with a twin.
10. **Aquatic life shows only at the surface and through water under
    ~2 m** (band 0 decision 17); deeper it is a water tint. *Reverse:*
    with underwater band 0.
11. **Downscaling is exact from region to leaf** and approximate inside
    a leaf (the aggregate µ's mean). *Reverse:* integrate µ over each
    leaf (costly).
12. **Budgets split `bands.toml`'s `organisms` by class shares** (plants
    0.6 at band 0, 0.85 at band 1), and own life's GPU time (3.5 and
    0.6 ms, band 0 and 1 specs' figures). *Reverse:* fixed counts per
    class.
13. **From layer 1, the cover bands 2–4 show is derived from figures** in
    the app, not read from `core:life_cover`, which stays the sim's
    albedo and cover quantity; a check compares the two. *Reverse:* show
    `core:life_cover` far out and accept a seam at band 2.
14. **A cell's species set changing eases as `role_switch`** (no new ease
    class). *Reverse:* a `species_turnover` row in `pace.toml`.
15. **Feathers apart from flight:** `core:plumage` adds plumes, crests and
    tail fans to any figure that carries it; flight alone gives
    membranes, flight with plumage gives vanes. *Reverse:* plumage only
    on movers.
16. **Placeholder realms from today's `Habitat`** (sea → sunlit sea, land
    → lowland, chemo at vents → vents) until layer 4. *Reverse:* realms
    from the leaf's fields per region.
17. **Climbers draw as herbs** for now (habitus layer `climber` matches
    `herb`). *Reverse:* a `climber` figure that drapes filaments on the
    dominant canopy figure in its cell (§10, question 1).
18. **Meshes per species, not per individual,** variation through the
    instance record. *Reverse:* a few variants per species (memory × n).
19. **Motion is per-vertex attributes in the 3D organisms plan's format,**
    so layer 4's meshes need no new shader. *Reverse:* skinned meshes
    (CPU cost, more realism for walkers).
20. **Figures name shapes, never Earth taxa.** *Reverse:* none intended.
21. **`[draw]`, `[motion.*]` and `[[budget]]` live in `roles.toml`,** not
    `detail.toml`, so the life drawing tables are in one file.
    *Reverse:* move them; `detail.toml`'s `[stand]` and `[movers]` stay
    where they are.
22. **A new surface material, `bio_crust`,** for crusts (Earth's dark
    soil crusts, albedo ~0.1–0.2). *Reverse:* draw crusts with
    `microbial_mat`.
23. **Recovery after disturbance by lifespan** (`establish_share` 0.2),
    so short-lived figures return first. *Reverse:* a fixed recovery
    time per figure.
24. **Mounds are band 1's feature, not a figure.** *Reverse:* a `mound`
    figure from `blob` parts.

## 10. Open questions

1. **Climbers and epiphytes.** Drawn as herbs for now (decision 17).
   Draping them on the canopy needs a part that attaches to *another
   order's* instance; worth it?
2. **The weirdness check** (band 0 question 4): owner's eye on the
   `cargo ex figures` contact sheet, or a measured distance from a set of
   Earth-like presets?
3. **Three species per order per cell** reads poorly for Earth-like
   tropical stands (100+ tree species per hectare). A higher cap for
   canopy figures at band 0 only?
4. **Notable species.** Should a species the player adopts or names keep
   a record (a mark for life, growth §1h), so it survives changes of its
   region's statistics?
5. **Underwater band 0** (band 0 decision 17) decides how much of the
   aquatic figures is ever seen up close.
6. **Sound per figure** (footfalls, calls, rustle) waits for the audio
   work, as band 0's sound cues do.
7. **Shared hosts for swarms:** swarms anchor on the dominant harvester's
   instances in the cell; should they follow a trophic link instead (the
   grazer's food order) once layer 4 has one?

## 11. Hand-synced copies found

*Status 2026-12-12 ([layer 1 plan](layer1-plan.md), Part B): the GPU
time, species cap, life eases and region size copies are fixed; the
`bodies.toml` header and the Rust vocabularies need code and are listed
in the plan's §10 under their build steps.*

- **Life's GPU time** is written in prose tables in band 0 §4.1
  (organisms 3.0 ms, movers 0.5 ms) and band 1 §5.1 (0.4 and 0.2 ms).
  `roles.toml` `[[budget]]` now owns them. *Fixed:* both tables point at
  it, and band 0 §4.1 includes it.
- **The 64-species cap** in band 1 §5.2 ("a cap of 64 species in view
  (knob)") had no file; it is now `[draw] species_in_view`. *Fixed:* band
  1 §5.2 points at it.
- **`pace.toml`'s life eases** say `min_ticks = 2.0 # life's cadence in
  schedule.toml today`, a copy of `schedule.toml`'s `[process.life]`
  cadence. *Fixed:* a `min_ticks_from = "core:life"` key reads it (and
  `climate_class` reads `core:climate` the same way).
- **Two vocabularies named `layer`:** `habitus.toml`'s (canopy, ground,
  climber, crust) and `roles.toml`'s drawing layer (ground, canopy,
  floor, water column, seabed, air). Not a copy but a clash; figures call
  the first `habit_layer`.
- **`bodies.toml`'s header lists frame names** ("e.g. microbe: cells,
  filaments, …"), a copy of `bodies.rs`'s `FRAMES`; the checker should
  print the list and the header point at it, as `patterns.toml` does.
- **Band 0 §2.5** says life regions are "~500 km (icosphere level 4)";
  after 0c they are cube level 4, ~580 km (port plan decision 2).
  *Fixed:* band 0 §2.5 and §0 here point at the knob `life.regions_level`
  (which the port plan calls `numerics.region_level`).
- **Rust vocabularies in comments** (`roles.toml`'s layers, placements,
  motions, far forms, skins and inputs) are copies until Rust declares
  them; then the checker prints them and the comments point there.
