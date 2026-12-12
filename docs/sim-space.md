# sim-space: design for the adaptive cube-sphere crate (step 0b)

*Status: built and tested (2026-12-12, branch `sim-space-impl`); see §15
for what was built, the measurements and where it differs from this
design, and §16 for the inspector that shows the tree on the globe. The
design below dates from 2026-12-11 (branch `sim-space`). The spec is
[the replan's](replan-human-scale.md) "Layer 0", "Goal across all steps:
smooth, regular pacing in time", "Build-free work runs against a previous
build" and "At every step" sections. Open questions are at the end and in
the worklog `worklogs/2026-12-11-sim-space.md`.*

`sim-space` is a new workspace crate between `sim-core` and `sim`. It holds
the world's horizontal representation: an adaptive quadtree on the
cube-sphere surface, a sample point per leaf, fields stored per leaf, shell
columns under and over the leaves, the crust particles, and the scheduler
that keeps the sim's pacing even. It knows no physics. In 0b it stands
alone: no sim module is ported to it yet (that is 0c).

```text
sim-core   maths (DetMath, V3), RNG, units (In<U>)
   │
sim-space  addressing, tree, samples, fields, columns, particles, schedule, data loader
   │
sim        physics modules, each reading and writing fields through sim-space
```

`sim-space` depends on `sim-core`, `rayon`, `serde` and `toml`, and never on
`sim`. The app may depend on it directly (for the shared tile addressing).

## 1. Addressing: cube faces and quadtree keys

### Faces, shared with the CDLOD tiles

The tiles in `app/src/render/tiles.rs` already address the sphere as six
cube faces, each a quadtree of `(face, level, u0, v0, size)` squares with
`u, v ∈ [0, 1]`. `sim-space` uses the **same** faces, the same face order
and the same `(u, v)` orientation, so a sim leaf and a render tile with the
same `(face, level, ix, iy)` cover exactly the same patch of the sphere.

`tiles.rs` defines its face frames `(normal, right, up)` in Bevy axes (Y up)
as `FACES`. The sim uses Z up, and the app converts Bevy `(x, y, z)` to sim
`(x, −z, y)` (`util::math::to_sim`, a proper rotation). The same frames in
sim axes:

| face | tiles name | normal (sim) | right (sim, +u) | up (sim, +v) |
|---|---|---|---|---|
| 0 | +X | (1, 0, 0) | (0, 1, 0) | (0, 0, 1) |
| 1 | −X | (−1, 0, 0) | (0, −1, 0) | (0, 0, 1) |
| 2 | +Y (Bevy) | (0, 0, 1) | (1, 0, 0) | (0, 1, 0) |
| 3 | −Y (Bevy) | (0, 0, −1) | (1, 0, 0) | (0, −1, 0) |
| 4 | +Z (Bevy) | (0, −1, 0) | (1, 0, 0) | (0, 0, 1) |
| 5 | −Z (Bevy) | (0, 1, 0) | (−1, 0, 0) | (0, 0, 1) |

This table is derived from `tiles.rs` for this design only. It must not
become a second hand-kept copy. **One source of truth:** `sim-space` owns
the face table (`cube::FACES`, sim axes) and the warp. In 0c the app's
`FACES`, `FACES_F64` and `cube_to_sphere_f64` become thin wrappers that
convert `sim-space`'s frames to Bevy axes. Until then, a test in the app
(`tiles.rs` tests, with `sim-space` as a dependency) checks that every face
frame and a grid of `cube_to_sphere_f64` points match `sim-space` after the
axis change. The WGSL constants (`wgsl_consts`) stay generated from Rust.

Face choice for a direction (`dir_to_face`) uses the largest absolute
component, with ties broken in the order the tiles use (`sphere_to_cube`:
Bevy x, then y, then z), which is sim x, then z, then y. Ties only happen
exactly on seams, but they must break the same way everywhere.

### The warp: equiangular (tangent) projection

A cube-to-sphere warp maps face coordinates `(u, v)` to a direction. The
tiles use the **equiangular** (tangent) projection, and `sim-space` keeps it:

    s = tan((2u − 1) · π/4),   t = tan((2v − 1) · π/4)
    dir = normalize(normal + s · right + t · up)

and back: `u = (atan(s) · 4/π + 1) / 2` with `s = dir·right / dir·normal`.

Why this one:
- **Shared keys need the same warp.** A key names a patch of the sphere
  only if both sides map `(u, v)` the same way. Changing the warp means
  changing the tiles too.
- **It is good enough.** Equiangular cells vary in area by roughly 1.3–1.4×
  from face centre to corner (the gnomonic one by 5.2×), and grid lines are
  great circles, so every cell edge is a great-circle arc and a child's edge
  lies exactly on its parent's. That makes face lengths exact and shared
  edges between levels exact.
- **Exact cell areas.** In gnomonic coordinates `(s, t)`, the solid angle
  of `[s0, s1] × [t0, t1]` is `A(s1,t1) − A(s0,t1) − A(s1,t0) + A(s0,t0)` with
  `A(s, t) = atan(s·t / √(1 + s² + t²))`. Areas sum to 4π/6 per face by
  telescoping.
- The alternatives (COBE quadrilateralized sphere, Everitt's or Arvo's
  warps) flatten the area ratio to ~1.0–1.1 but lose the great-circle grid
  lines, cost more and break tile sharing. Not worth it: jittered samples
  and true areas and face lengths already absorb the 1.41× variation.

`refine.rs` is not a warp in this sense: it domain-warps the *sample
lookup* of the icosphere so cell edges look ragged. The jittered samples
(§3) replace that job, and `refine.rs` goes away in 0c with the icosphere.

All trigonometry goes through `DetMath` (`tan_d`, `atan_d`, `atan2_d`,
`asin_d`). `sqrt` and arithmetic are IEEE-exact and need no wrapper.

### Keys: one `u64` per node

    bits 63..61   face (0..5)
    bits 60..5    Morton path, left-aligned to MAX_LEVEL = 28 (56 bits)
    bits  4..0    level (0..28)

- The Morton path interleaves the node's integer coordinates
  `ix = u0 · 2^level`, `iy = v0 · 2^level`, with `ix` on the even bits. A
  child's quadrant is `q = (ix & 1) | (iy & 1) << 1`.
- The path is left-aligned (shifted up by `2 · (MAX_LEVEL − level)`), so
  **sorting keys as plain `u64` gives a pre-order traversal**: face first,
  then Z-order, and a node before all its descendants. The descendants of
  a node form one contiguous run after it.
- `MAX_LEVEL = 28` is about 0.04 m on Earth, past the replan's ~23 levels
  to 1 m; that leaves room for planets up to ~16× Earth's radius at 1 m.
  The planet-size cap test in layer 1 checks it.
- A tile `(face, level, u0, v0, size)` converts with
  `Key::from_tile(face, level, ix, iy)` and `key.tile() -> (face, level, ix, iy)`;
  `key.uv_rect() -> (u0, v0, size)` gives the tiles' `rect`. Tile level 12
  (the tiles' `MAX_LEVEL`) is key level 12.

Position to key: `dir → (face, u, v)`, then `ix = floor(u · 2^28)` clamped
to `2^28 − 1` (likewise `iy`), giving the level-28 key that contains the
point. Integer from then on, so `locate` is exact and the same on every
platform once `(u, v)` is computed with `DetMath`.

### Seams

A node's four edges are numbered as in the tiles' seam test: 0 bottom
(`v = 0`), 1 top (`v = 1`), 2 left (`u = 0`), 3 right (`u = 1`). The twelve
seams aren't typed in by hand. A seam table `[[Seam; 4]; 6]` (neighbour
face, its edge, reversed or not) is computed once (`LazyLock`) by matching
edge endpoints. The cube corners are `normal ± right ± up`, integer
vectors, so the comparison is exact. A test checks that the computed table
equals the twelve seams listed in `tiles.rs`'s
`cube_seam_continuity_and_morph_match`, and that points on each seam map to
the same direction from both faces.

A same-level neighbour across an edge is `(ix ± 1, iy)` or `(ix, iy ± 1)`.
When that leaves `[0, 2^level)`, the along-edge index `k` maps to the
neighbour face as `k` or `2^level − 1 − k` (reversed), next to that face's
matching edge.

## 2. The linear quadtree

### Storage

```rust
struct Tree {
    leaves: Vec<Key>, // sorted ascending: Morton pre-order, one run per face
}
```

No pointers and no interior nodes. A leaf is addressed by its index into
`leaves`. Every per-leaf array (fields, geometry, columns, tendencies) is
parallel to `leaves`, so a traversal in index order is a deterministic
Morton-order traversal, and `par_iter` over chunks gives rayon a fixed
order to collect into.

**Cover lookup.** For any node key `k`, a binary search
(`partition_point(|l| l <= k)`) finds either the leaf that contains `k`
(ancestor-or-self, at index `i − 1`), or the run of leaves inside `k` when
`k` is refined (starting at `i`). That is `Tree::cover(k)`, and `locate`,
neighbour queries and balance checks are built on it.

### Geometry built per leaf

After each change of the tree, `Space` rebuilds, in parallel and collected
in order:
- `centre[i]`: the direction at the node's `(u, v)` centre;
- `area[i]`: the exact solid angle (steradians). Sum over leaves is 4π
  within rounding. At level 16 and deeper the closed form loses digits
  (it subtracts nearly equal `atan` values), so there the area comes from a
  2×2 Gauss–Legendre rule over `(1 + s² + t²)^(−3/2) ds dt`, which is
  accurate to far below rounding at those sizes;
- `sample[i]`: the jittered sample direction (§3);
- the neighbour lists (CSR, like `Mesh`'s): for each edge, one leaf at the
  same or the next coarser level, or two leaves at the next finer level,
  with the shared **face length** (great-circle arc, `2·asin(|a − b| / 2)`
  for precision on short arcs). A shared edge between levels has the finer
  leaf's edge length, exactly, because edges are great-circle arcs.

```rust
pub struct Neighbour {
    pub leaf: u32,   // index of the neighbouring leaf
    pub edge: Edge,  // which edge of *this* leaf
    pub length: f64, // shared face length, radians on the unit sphere
}
```

Multiply by the planet radius for metres. Angles to the neighbour's sample
come from `sample` positions; the sim computes them per process.

### Refine and coarsen with 2:1 balance

Neighbouring leaves across an edge differ by at most one level (edge
balance). Corner balance is not enforced: finite-volume fluxes cross edges
only, and the sampler gathers enough rings to stay continuous without it
(§3). *Reverse:* add a corner pass to the closure below if a stencil needs
it.

**Refine** (`Space::refine(want)`):
1. mark every leaf where `want(i, key)` is true;
2. close the marks: a marked leaf at level `l` forces any edge neighbour at
   level `< l` to split as well (its children would sit next to the marked
   leaf's children, two levels apart). Repeat until no new marks. The
   closure is the minimal set, so its result does not depend on the order
   the worklist runs in, and it runs in index order anyway;
3. rebuild `leaves` in one ordered pass, replacing each marked leaf by its
   four children (in quadrant order, which is sorted order).

**Coarsen** (`Space::coarsen(want)`): a parent `P` is a candidate when its
four children are consecutive leaves. It merges when `want(P)` is true and
no edge neighbour of its children (outside the sibling group) is finer than
the children. Merges never make a neighbour finer, so all accepted merges
can be applied in one pass.

Both return a **`Remap`** that says where every new leaf came from, and
holds the old geometry (moved out, not copied), so fields, columns and the
sim's own arrays can follow:

```rust
pub enum Origin {
    Same { old: u32 },             // leaf unchanged
    Child { parent: u32, q: u8 },  // split: one of four children
    Merged { first: u32 },         // merge of old leaves first..first+4
}
```

Stored refinement is driven by sim state only (relief, coast distance,
discharge, plate stress, particle density, life density, marks); the
criteria are data (§8). Viewed refinement (layer 1) uses the same keys but
never changes this tree.

## 3. Samples, `locate` and `sample`

### Jittered sample per leaf

Each leaf has one sample point inside it, the place its values "live" for
gradients, routing and interpolation. It is offset from the node centre in
`(u, v)`:

    (r1, r2) = hash(seed, key)              // SplitMix64 of seed ^ key bits
    u = u0 + size · (0.5 + jitter · (r1 − 0.5))
    v = v0 + size · (0.5 + jitter · (r2 − 0.5))

- `jitter ∈ [0, 1]` is a knob (`space.toml`, below). 1 is full stratified
  jitter (anywhere in the node); 0 is the cell centre.
- Deterministic from the seed and the key alone: a node's sample doesn't
  depend on its neighbours or on the order of refinement, so stored nodes
  regenerate their samples exactly, and viewed refinement in layer 1 can use
  the same function below the stored depth.
- **Why stratified jitter is "blue noise" here:** one jittered point per
  cell has a spectrum that vanishes at low frequencies (no clumps or gaps
  larger than a cell), which is the property that keeps the grid from
  printing on the world. It is white at high frequencies, unlike a
  Poisson-disk set; with `jitter < 1` the minimum spacing between
  neighbours is `(1 − jitter) · size`, which damps that too. A true
  blue-noise offset table (void-and-cluster, permuted per node) can replace
  the hash later without changing the API. The isotropy test (§9) picks the
  default.

### `locate(p)`

`dir → (face, u, v) → level-28 key → Tree::cover → leaf index`. Exact,
integer after the `(u, v)` step, `O(log n)`. No hint and no walk, unlike
`Mesh::locate`.

### `sample(values, p)`: smooth interpolation, never "the cell's value"

`sample` interpolates a per-leaf field at any point from the samples near
it:

    w_i = W(|p − sample_i| / R_i),   R_i = radius · √area_i
    value = Σ w_i · v_i / Σ w_i

- `W` is the Wendland C2 kernel `(1 − q)^4 (4q + 1)` for `q < 1`, else 0.
  Each sample has its own radius, proportional to its node's size, so the
  result is smooth across level changes (scatter form). Distances are chord
  lengths (no `acos`), which is accurate at these scales.
- Candidates are the leaves within three edge hops of the containing leaf.
  The kernel radius must stay inside that reach or the result jumps when
  the containing leaf changes. With uniform leaves of size `s`, a sample
  outside three hops is at least about `1.8 s` away, and coverage (some
  sample within reach of every point) needs about
  `(1 + jitter)/2 · √2 · s`. The default `radius = 1.25` fits both for
  `jitter ≤ 0.75`. With 2:1 balance the margins shrink. Tests check
  continuity along long paths across level changes and seams, and that
  `Σ w > 0` everywhere.
- It reproduces constants exactly. Linear fields are reproduced only
  approximately (Shepard weights). If 0c needs exact linear reproduction
  (gradients for slopes), the upgrade is moving least squares with a linear
  basis over the same candidates and kernel. Same signature.
- Fallback when `Σ w = 0` (should never happen): inverse-distance over the
  candidates. Never the containing leaf's value.

`sample` allocates a small candidate list per call. For bulk use (render
fields, the app's readers) 0c adds a batch form that reuses scratch:
`sample_many(values, points, out)`.

## 4. Fields: one declaration each

Each field is declared once, in Rust, next to the module that owns it:

```rust
pub enum Kind {
    Stock,     // a total per node (kg, m³): split by area, summed on merge
    Intensive, // per area or per mass (m of water, °C): interpolated on split, area-weighted mean on merge
}
pub enum Storage { Stored, Derived }

pub struct FieldDecl {
    pub name: &'static str,  // unique; used by snapshots, render fields, the companion, Luau
    pub kind: Kind,
    pub storage: Storage,
    pub saved: bool,         // in snapshots
    pub unit: &'static str,  // U::SYMBOL
    pub si: Option<SiInfo>,  // U::si(), for edge conversion and display
}

impl FieldDecl {
    pub const fn stock<U: SimUnit>(name: &'static str) -> Self;
    pub const fn intensive<U: SimUnit>(name: &'static str) -> Self;
    pub const fn derived(self) -> Self;  // Derived, not saved
    pub const fn unsaved(self) -> Self;
}

/// A typed handle: values read and write as In<U>.
pub struct Field<U> { id: u16, unit: PhantomData<U> }
```

`FieldSet` holds the declarations and one `Vec<f64>` per field, parallel to
the leaves, plus an optional tendency per field (§7):

```rust
impl FieldSet {
    pub fn declare<U: SimUnit>(&mut self, d: FieldDecl) -> Field<U>; // panics on a duplicate name
    pub fn get<U>(&self, f: Field<U>, leaf: usize) -> In<U>;
    pub fn set<U>(&mut self, f: Field<U>, leaf: usize, v: In<U>);
    pub fn values<U>(&self, f: Field<U>) -> &[f64];       // hot loops work on bare f64
    pub fn values_mut<U>(&mut self, f: Field<U>) -> &mut [f64];
    pub fn decls(&self) -> impl Iterator<Item = &FieldDecl>; // snapshot, UI, Luau lists derive from this
    pub fn remap(&mut self, r: &Remap, space: &Space);
    pub fn total<U>(&self, f: Field<U>, space: &Space) -> f64; // Σ v (stock) or Σ v·area (intensive), ordered
}
```

Units: a declaration takes a `sim-core` unit type, so `In<U>` is checked at
compile time. Stocks need units the table lacks today (`Kg`, `M3`); 0b
adds them to `sim-core::units` with their `unit_of!` arms.

**Rust fields and data fields** (owner, 2026-12-11: "if a new field
requires Rust to be meaningful, put it in Rust; if it's possible to define
a field and only use it in Luau, it should be TOML. The game must be
moddable without recompilation."):
- **Rust fields** are declared in Rust beside the module that reads and
  writes them (water, sediment, temperature, crust thickness). Their type
  and `In<U>` unit are part of that code, so a TOML copy would be a second
  copy.
- **Data fields** are declared in TOML (`fields.toml` in a data folder or
  a mod): a namespaced name (see below), unit (a string checked at load time by `iridium-units`,
  as knob units are), kind (stock or intensive), default, saved or not,
  and an optional decay or diffusion rate from a small built-in set. Only
  Luau rules read and write them: a mod's "soil spirit", a pollution
  stock, a cultural marker. They live in the same `FieldSet` as Rust
  fields, under runtime handles, and get the same conservation on refine
  and coarsen, the same snapshot slot by name, and the same Luau and UI
  exposure.
- **The test** for which kind: if any Rust code must read the field for
  it to mean anything, it is a Rust field. Otherwise it is a data field.
  A data field that later needs Rust becomes a Rust field with the same
  name, and saves keep loading because snapshots key fields by name.
- **Performance:** Luau runs per event or per era, not per sample per
  tick. Data fields change through batched Luau hooks (whole-field
  arrays, or the leaves an event touched), plus the built-in decay and
  diffusion, which run in Rust per tick.
- **One list:** UI, snapshot and Luau views are generated from both kinds
  together (`decls()`). Tuning values (knobs, criteria) are TOML for both.

### Namespaced ids, for everything data and Luau touch

*Owner, 2026-12-11: namespace fields, and anything Luau touches, for
easier mod handling.* Every id that data files or Luau can name is
written `namespace:name`:
- **Covered:** fields, knobs, table rows (traits, capabilities, rocks,
  milestones, biospheres; later realms, roles, mark kinds, draft actions,
  scale bands), Luau hooks and the functions a mod exports, events, and
  UI panels a mod adds.
- **Namespaces:** `core` for the built-in game. Each mod's namespace is
  its id from its `mod.toml`: lowercase, unique, checked at load. Inside
  its own files a mod may write bare names, which resolve to its own
  namespace. Naming anything in another namespace needs the full
  `ns:name`.
- **Overriding:** a mod changes another namespace's rows only through an
  explicit patch (`[[patch]] target = "core:traits/oxygenic"`), applied
  in load order. The checker reports every patch and every conflict (two
  mods patching the same row) with the load order that resolves it.
- **Luau isolation:** each mod's rules run in their own environment. A
  mod reads any public field, but writes only its own namespace's fields, plus
  `core` fields the core declares as writable by mods (`mod_writable =
  true`, a short reviewed list of the inputs actions may change). Hooks
  are registered under the mod's namespace, so the order and the source
  of every effect are known.
- **The permission model is policy, held in data** (owner, 2026-12-11:
  "I can see wanting to open it later"). Today's default is strict, but
  nothing else depends on how strict it is:
  - Every write a mod makes goes through one Rust gate (the Luau field
    and row API). Callers never check permissions themselves, so
    changing the policy changes one function's inputs, not the code
    around it.
  - Policy lives in TOML: `mod_writable` is a per-field flag in the field
    declarations (data, even for Rust fields), and `core:mods.write_policy`
    is a knob: `own` (only the mod's own namespace), `declared` (own,
    plus fields marked `mod_writable`; the default), or `open` (any
    field). A mod can also *grant* write access to its own fields for
    other mods (`grant = ["othermod"]`).
  - What stays fixed under any policy: writes go through the stock and
    rate API, so conservation and determinism hold. Every write is logged
    by namespace (who changed what, at which tick), and the log is in
    saves and replays. The checker lists every cross-namespace write a
    mod set makes.
  - Opening the policy later is therefore a knob change and a review of
    the `mod_writable` flags. There is no engine change.
  - **Public or private, declared by the owner of each id** (owner,
    2026-12-11: "at the very least, let mods declare public/private").
    Every field, row, hook and exported function carries `visibility`:
    `private` (only its own namespace can see it, and it isn't in other
    mods' Luau contexts) or `public` (other namespaces can read it, and
    write it only if `writable = true` and the write policy allows it).
    A mod's default is `private` for fields and functions and `public`
    for rows (realms, roles, materials), so its content can be used but
    its internals can't be poked. `grant = ["othermod"]` opens a private
    id to named mods. Core ids are `public`, and `writable` only where
    flagged. The `open` policy never overrides `private`: a mod's private
    data stays private. The checker lists every public id a mod exposes,
    as its interface.
- **Hot paths use numbers, saves use names:** at load, namespaced ids are
  interned into compact numeric handles in a deterministic order (sorted
  by `ns:name`), so the same mod set gives the same handles. Snapshots,
  replays and Luau always use names, never handles.
- **Missing mods:** a save that names fields or rows from a mod that
  isn't loaded keeps them as opaque, named blobs and warns. It never
  reinterprets them.
- **Migration:** today's ids become `core:` ids. Knob keys keep their
  dots (`core:planet.radius`), with `:` separating the namespace. Trait
  slugs, milestone keys and `life.trait.<slug>.*` knobs move under
  `core`. Bare names in core files resolve to `core`, so core data
  changes little.

### Conservation on refine and coarsen

- **Stock, split:** child `c` gets `v_parent · area_c / Σ area_children`.
  The last child gets the remainder `v_parent − Σ others`, so each parent's
  total is kept exactly in floating point.
- **Stock, merge:** sum of the four children, in quadrant order.
- **Intensive, split:** a limited linear reconstruction. The gradient comes
  from least squares over the parent's old neighbours (positions = samples,
  in the tangent frame from `sim-core::mesh::tangent_frame`), limited
  (Barth–Jespersen) so no child leaves the min–max of the parent and its
  neighbours. Child offsets are measured from the area-weighted centroid
  of the children's samples, so the area-weighted mean equals the parent
  value; a rounding residue goes to the last child. A per-area quantity
  (water depth, sediment thickness) declared intensive therefore keeps
  `∫ v dA` exactly, and stays non-negative when its inputs are.
- **Intensive, merge:** area-weighted mean.
- **Derived:** not remapped. Filled with NaN until the owner recomputes it,
  so a stale read shows up in tests.

Tests: random fields on random refine/coarsen sequences keep `total` to
1e-12 relative, the per-parent split is exact, and a constant intensive
field stays exactly constant.

## 5. Shell columns

One generic column store serves rock (on particles), ocean and air (on
leaves). Layers sit bottom (index 0) to top.

```rust
pub trait Layer: Copy {
    fn thickness(&self) -> f32;
    fn set_thickness(&mut self, t: f32);
    /// `self` below, `above` on top: one layer with the summed thickness.
    fn merge(self, above: Self) -> Self;
    /// How much detail merging these two loses; the lowest pair merges first.
    fn merge_cost(&self, above: &Self) -> f32;
}

/// Rock: 12 bytes. The material id indexes sim's rocks table; sim-space doesn't read it.
pub struct RockLayer { pub material: u16, pub thickness: f32 /* m */, pub age: f32 /* Myr at deposition */ }

/// Ocean or air: thickness and two intensive properties.
/// Ocean: temperature, salinity. Air: temperature, humidity.
pub struct FluidLayer { pub thickness: f32 /* m */, pub temperature: f32, pub tracer: f32 }

/// Fixed capacity per column, flat storage: column i is layers[i*cap .. i*cap + count[i]].
pub struct Columns<L: Layer> { cap: u8, layers: Vec<L>, count: Vec<u8> }

impl<L: Layer> Columns<L> {
    pub fn get(&self, i: usize) -> &[L];
    pub fn push_top(&mut self, i: usize, l: L);  // compacts first when full
    pub fn erode(&mut self, i: usize, depth: f32, removed: impl FnMut(L)); // strips from the top
    pub fn split(&mut self, i: usize, layer: usize, frac: f32); // one layer into two, same properties
    pub fn merge(&mut self, i: usize, layer: usize);            // layer and the one above
    pub fn compact(&mut self, i: usize, keep: usize);           // merge lowest-cost pairs until count ≤ keep
}
```

- **Merge rules.** Rock: thickness sums, age is the thickness-weighted
  mean, material is the thicker layer's. The cost prefers same-material
  neighbours and thin layers, so a thick sedimentary stack keeps its
  structure and uniform rock collapses. Fluid: thickness sums, properties
  are thickness-weighted means, so heat and salt are kept.
- **Ties** break by the lowest layer index, so compaction is deterministic.
- **Counts are knobs** (`space.toml`): rock 24, ocean 4, air 4 by default,
  the replan's suggestion (owner question 1). Flat storage with a fixed
  capacity avoids 100k small `Vec`s. At 24 × 12 B plus 2 × 4 × 12 B per
  node that is ~385 B per node, ~40–80 MB at 100–200k, within the replan's
  budget.
- **Fluid columns follow the tree**: `Columns<FluidLayer>::remap(&Remap, &Space)`.
  On a split, children copy the parent's column; thickness is per area, so
  volume is kept. On a merge, layer by layer, thickness is the area-weighted
  mean and properties are weighted by area × thickness, so volume, heat and
  salt are kept. A missing layer counts as zero thickness. Tested.

## 6. Crust particles (skeleton)

The solid earth rides on particles (the replan's "Plates as particles,
now"). In 0b this is the store and its bookkeeping only, with no tectonics.

```rust
pub enum CrustType { Oceanic, Continental } // ids from data if more appear

pub struct Particles {
    next_id: u64,
    id: Vec<u64>,                 // ascending; ids are never reused
    plate: Vec<u16>,
    pos: Vec<V3>,                 // unit sphere, sim axes
    thickness: Vec<In<M>>,
    age: Vec<In<Myr>>,            // since formation
    crust: Vec<CrustType>,
    alive: Vec<bool>,
    columns: Columns<RockLayer>,  // parallel to the arrays above
}

impl Particles {
    pub fn insert(&mut self, p: NewParticle) -> u64;   // appends; id = next_id++
    pub fn remove(&mut self, id: u64);                 // marks dead (binary search by id)
    pub fn compact(&mut self);                         // drops dead ones, order kept
    pub fn rotate_plate(&mut self, plate: u16, r: &Mat3); // pos = r · pos, renormalised
    pub fn bin(&self, space: &Space) -> Bins;          // which particles are in which leaf
}

pub fn rotation(axis: V3, angle: f64) -> Mat3; // Rodrigues, DetMath sin_cos_d

pub struct Bins { off: Vec<u32>, idx: Vec<u32> } // CSR: particles in leaf i, ascending id
```

- **Ordering.** New ids are always the largest, so appending keeps the
  arrays sorted by id. Removal marks a particle dead; `compact` drops dead
  ones with an order-keeping `retain` once per plate step. No swaps, so
  iteration order is id order.
- **Binning** is a spatial hash by leaf: `locate` per particle (a parallel
  `map`, collected in order, no reductions), then a stable counting sort by
  leaf index. Within a leaf, particles are in id order. Deterministic.
- **Continuous motion** (§7): each base tick rotates every plate by its
  Euler pole and the tick's small angle. The positions are renormalised
  after each rotation so rounding can't drift them off the sphere. If the
  long-run drift test (1 Gyr) shows creep, the alternative is keeping each
  plate's accumulated rotation and positions in the plate's frame; noted
  for 0c.
- **Not here yet:** ridge insertion and trench removal rules, gap and
  overlap repair, which particles count for a leaf's crust, particle
  density as a refinement criterion. These are 0c.

## 7. Tendencies and the staggered scheduler

### Tendencies

Every process is applied on every base tick as a rate. A slow process
solves at its own cadence, and its result becomes a tendency per field and
leaf, applied in equal parts every tick until its next solve.

```rust
impl FieldSet {
    pub fn tendency_mut<U>(&mut self, f: Field<U>) -> &mut [f64];  // rate per base tick, created on first use
    pub fn apply_tendencies(&mut self, dt: f64);                   // v += rate · dt, all fields, ordered
}
```

Tendencies are sim state: saved with their field, and remapped like it
(stock rates split by area and sum, intensive rates copy and take the
area-weighted mean). No gradient reconstruction for rates.

### Staggered solves

A process with cadence `N` solves `1/N` of the tree per tick, in Morton
order, so the cost per tick is even and no field moves on a global beat.

```rust
pub struct Scheduler { /* per process: spec + chunk bounds for the current cycle */ }

impl Scheduler {
    pub fn new(cfg: &ScheduleConfig) -> Self;
    pub fn id(&self, name: &str) -> Option<ProcessId>;
    /// Leaves this process solves on this tick (empty if none).
    pub fn due(&mut self, p: ProcessId, tick: u64, space: &Space) -> Range<usize>;
}
```

- **Chunks are key ranges, not index ranges.** At the start of each cycle
  (`(tick − phase) % cadence == 0`) the scheduler splits the leaves into `N`
  runs of equal count and remembers the `N + 1` boundary keys. Chunk `k`
  is "the leaves with keys in `[b_k, b_(k+1))`", found by binary search on
  the tick it runs. A refinement in mid-cycle then still solves each region
  once per cycle, with costs near even. One edge case remains: a merge
  whose children straddle a boundary in mid-cycle can skip part of that
  region for one cycle. It is noted, not fixed, since stored refinement is
  rare.
- **`stagger = false`** solves the whole tree on the cycle's first tick,
  for solves that must be global (gyres, the carbon box). Their results go
  through tendencies, so nothing jumps.
- The bounds are saved, so a loaded game continues the same rotation.

### Cadence table (TOML)

Cadences and stagger are data. Format, `schedule.toml`:

```toml
# One table per process. Ticks are base ticks.
[process.climate]
cadence = 2      # base ticks per full solve of the tree (>= 1)
stagger = true   # spread the solve over `cadence` ticks (default true)
phase = 0        # offset in ticks, to keep processes off each other's beat (default 0)

[process.gyres]
cadence = 6
stagger = false  # global solve; its result is applied through tendencies

[process.life]
cadence = 2
phase = 1

[process.forecast]
cadence = 5
```

The values above mirror today's beats (climate every 2 steps, gyres every
3rd climate update, life on the climate's cadence, forecasts every 5) as a
starting point. 0d tunes them once against the pulse and cost-spread tests.
Unknown keys are an error. A process the sim asks for that the table lacks
is an error at load, so the list can't drift silently.

The table is the process list's one source of truth: the sim reads the
names from it and fails if a Rust process has no entry. The 0b crate ships
it with the test processes. In 0c it moves to `crates/sim/data/schedule.toml`,
with the sim's process names, once there are processes to name.

## 8. Data: one runtime loader, `PLANETSIM_DATA`

Every new table in this crate loads through one function, and so does
every existing table once migrated (the list below). This is the replan's
"Build-free work runs against a previous build".

```rust
/// A data file by name: the last mod or override that has it, else the embedded copy.
pub fn data_file(name: &str, embedded: &'static str) -> Cow<'static, str>;

/// Parse a table through `data_file`, with errors that name the file and the source.
pub fn load_table<T: DeserializeOwned>(name: &str, embedded: &'static str) -> Result<T, DataError>;

pub struct DataError { pub file: String, pub source: DataSource, pub message: String }
pub enum DataSource { Embedded, Override(PathBuf), Mod { name: String, path: PathBuf } }
```

- **Moddable without recompilation, in every build** (owner,
  2026-12-11). The embedded copy is the default. A data folder overrides
  or extends it in release builds too:
  - **Mods:** `mods/<name>/data/*.toml` and `mods/<name>/rules/*.luau`
    beside the game, applied in a load order listed in `mods.toml`. A
    mod file can replace a table, or extend it with new rows; how rows
    merge is set per table (key column, replace or merge).
  - **Dev builds** also honour `PLANETSIM_DATA` (a worktree root, read
    before mods). With it unset, the default is the crate's `data/`
    folder, found at build time from `env!("CARGO_MANIFEST_DIR")`. So a
    fast build reads the worktree it was built from, and an agent without
    a build points `PLANETSIM_DATA` at its own worktree.
  - **Every world records its sources:** the hash of each data file and
    rule file and the mod list go into saves and replays, so a replay with
    a different mod set is refused or flagged, never silently different.
  - Validation is the same for embedded, override and mod files: errors
    name the file and the source, and the headless checker validates a
    mod folder without a build.
- **The loader is the only reader.** No module calls `include_str!` +
  `toml::from_str` itself; a grep test fails on new ones (with an allow
  list that shrinks as the migration goes).
- **Where it lives:** in `sim-core` (`sim_core::data`), since `sim`,
  `sim-lore`, `sim-space` and the app all need it and `sim-core` is below
  all of them. One file folder per crate (`crates/sim/data/`,
  `crates/sim-space/data/`, `app/assets/`) is kept. `PLANETSIM_DATA` names
  a worktree root, and the loader resolves `<root>/crates/<crate>/data/<name>`
  (or `app/assets/`), so one variable covers every crate.
- **Hot reload** (the palette already has `palette-reload`): out of scope
  here. Tables are read once per process, in `OnceLock`s as today; the
  checker and a restarted app see changes. A reload hook can come later
  per table.
- **Determinism:** an override changes results by design. Replays and saves
  record a hash of every data file they loaded (`data_hashes()`), so a
  replay against different data says so instead of diverging silently.

`sim-space`'s own tables, all through the loader:

| File | What | Notes |
|---|---|---|
| `space.toml` | `jitter`, `kernel_radius` | `SpaceConfig::load()`; defaults from §3 |
| `shells.toml` | rock/ocean/air layer counts and kept top layers | §5; drafted in [data schemas §2.4](data-schemas.md#24-shellstoml) |
| `schedule.toml` | process cadences, stagger, phase | §7; the sim's copy is drafted in `crates/sim/data/` ([data schemas §2.2](data-schemas.md#22-scheduletoml)); this crate keeps a test table |
| `refinement.toml` | stored-refinement criteria and the stored depth (0c/0d) | below; drafted in `crates/sim/data/` as it names the sim's signals ([data schemas §2.3](data-schemas.md#23-refinementtoml)) |

**Refinement criteria (format for 0c/0d).** The criteria are data; the
signals are Rust (computed per leaf, per step). A criterion names a signal
the sim publishes, and a threshold:

```toml
min_level = 6
max_level = 13           # stored depth (owner question 2: 10–14)

[[criterion]]
signal = "relief"        # a signal the sim registers by name
refine_above = 800.0     # m of relief inside the node
coarsen_below = 300.0    # hysteresis, so nodes don't flicker
max_level = 13

[[criterion]]
signal = "coast_distance"
refine_below = 2.0       # nodes
```

The sim registers signals by name in a table the checker can list. A
criterion naming an unknown signal fails at load ("needs Rust" in checker
terms). If criteria start needing conditions, they become a Luau rule over
these signals (the replan's split rule), not more TOML keys.

## 9. Isotropy test plan

The question: do routes over jittered samples run in the direction the
terrain says, or do they snap to the grid's axes and diagonals?

**Setup.** A uniform tree at level 7 (128 × 128 cells per face). Use the
central 64 × 64 cells of face 0, where the warp's distortion is under a
few per cent, and project samples to the face's tangent plane. Heights
form a tilted plane plus noise:
`h = −(x cos θ + y sin θ) + η`, where `η` is hashed noise of amplitude 0.05
of the cell size.

**Routing.** Neighbours are the leaves touching a leaf at an edge or a
corner (`Space::touching`), with true directions to their samples.
- *Steepest descent (D8-like):* from a start near the centre, follow the
  steepest drop for 25 steps. The error is the angle between the
  start-to-end vector and θ.
- *Multiple flow directions:* unit flux at the start, routed in descending
  height order to every lower neighbour, weighted by `slope^1.1` (Freeman).
  Flux reaching a circle 20 cells out is a sink. The error is the angle of
  the flux-weighted centroid of the sinks, minus θ. The circular spread is
  reported too.

**Sweep.** θ from 0° to 87° in 3° steps; jitter 0, 0.5, 0.75 and 1; five
noise seeds. Report the mean and largest |error| per method and jitter.
The ideal is 0. A regular grid with D8 errs up to 22.5° (between axis and
diagonal), so that row is the reference.

**Output.** A test `tests/isotropy.rs` prints the table (`--nocapture`)
and asserts only loose bounds at first: jittered MFD's mean error below
regular D8's mean. An example `isotropy` writes the same table as CSV for
the docs. It picks the default `jitter`.

## 10. Public API summary

```rust
// addressing
pub const MAX_LEVEL: u8 = 28;
pub struct Key(u64);
impl Key {
    pub fn root(face: u8) -> Key;
    pub fn from_tile(face: u8, level: u8, ix: u32, iy: u32) -> Key;
    pub fn tile(self) -> (u8, u8, u32, u32);
    pub fn uv_rect(self) -> (f64, f64, f64);
    pub fn face(self) -> u8;
    pub fn level(self) -> u8;
    pub fn parent(self) -> Option<Key>;
    pub fn child(self, q: u8) -> Key;
    pub fn contains(self, other: Key) -> bool;
    pub fn at(dir: V3, level: u8) -> Key;
}
pub enum Edge { Bottom, Top, Left, Right }
pub mod cube { pub fn face_uv_to_dir(face: u8, u: f64, v: f64) -> V3; pub fn dir_to_face_uv(d: V3) -> (u8, f64, f64); }

// the space
pub struct Space { /* tree, geometry, seed, config: all private */ }
impl Space {
    pub fn uniform(level: u8, seed: u64, cfg: &SpaceConfig) -> Space;
    pub fn len(&self) -> usize;
    pub fn key(&self, i: usize) -> Key;
    pub fn keys(&self) -> &[Key];
    pub fn area(&self, i: usize) -> f64;       // steradians
    pub fn centre(&self, i: usize) -> V3;
    pub fn sample_pos(&self, i: usize) -> V3;
    pub fn neighbours(&self, i: usize) -> &[Neighbour];
    pub fn touching(&self, i: usize) -> Vec<u32>; // edge and corner neighbours
    pub fn locate(&self, p: V3) -> usize;
    pub fn sample(&self, values: &[f64], p: V3) -> f64;
    pub fn refine(&mut self, want: impl Fn(usize, Key) -> bool + Sync) -> Remap;
    pub fn coarsen(&mut self, want: impl Fn(Key) -> bool + Sync) -> Remap;
}

// fields (§4), columns (§5), particles (§6), schedule (§7), data (§8)
```

Everything else (the seam table, cover lookup, Morton helpers, the kernel,
the area quadrature) is private. Module layout: `key`, `cube`, `tree`,
`space`, `sample`, `fields`, `columns`, `particles`, `schedule`, `config`.
Each module is one concern with its own tests.

## 11. Rust, data and Luau

| Piece | Where | Why |
|---|---|---|
| Keys, warp, tree, balance, geometry, sampling, remap, columns, particles, binning, scheduler mechanics | Rust | Per leaf per step, determinism-critical |
| Field declarations | Rust for fields Rust code reads; TOML (`fields.toml`, mods) for fields only Luau uses | The game must be moddable without recompilation; lists for UI, snapshots and Luau are generated from both |
| Jitter, kernel radius, layer counts, stored depth, cadences, phases, stagger, refinement thresholds | TOML through the loader | Knobs a designer tunes; build-free agents can change them |
| Which refinement signals exist | Rust (registered by name) | Each is computed per leaf |
| Rules over signals, if criteria grow conditions | Luau | The replan's rule: TOML with conditionals becomes Luau |

`sim-space` has no Luau surface of its own. In 0c the sim's Luau contexts
gain read access to field names and per-region summaries (coarse levels of
the tree), derived from `FieldSet::decls()`. Not per leaf: rules decide,
they don't compute.

## 12. What a headless checker needs from sim-space

The checker (the replan's build-free tool) runs from a published build
against a worktree's `PLANETSIM_DATA` and `PLANETSIM_RULES`. From this
crate it needs:

1. **Validate the tables:** `SpaceConfig::load()`, `ScheduleConfig::load()`
   and (0c) `RefineConfig::load()`, each returning `Result<_, DataError>`
   with the file, the source (embedded or override) and a message. Range
   checks live in the loaders (cadence ≥ 1, `jitter ∈ [0, 1]`, layer
   counts 1–255, `max_level ≤ MAX_LEVEL`), not in the checker, so the app
   and the checker reject the same things.
2. **Cross-check names:** `ScheduleConfig::processes()` against the sim's
   registered process names, and refinement signals against the registered
   signals. A missing name is reported as "needs Rust".
3. **List what exists:** `FieldSet::decls()` (name, kind, unit, saved), so
   the checker can print the fields a rule or table may name.
4. **Run a short seeded world:** `Space::uniform(level, seed, &cfg)`, a few
   refine and coarsen passes from the criteria, fields with tendencies and
   the scheduler for N ticks. Report the leaf count per level, field
   totals before and after (conservation), the per-tick cost spread of the
   staggered solves (chunk sizes), and a determinism hash of the keys and
   field bits. Once 0c ports the sim, the sim's own short run replaces most
   of this; the space part stays as a fast self-check.
5. **A stable hash:** `Space::hash()` and `FieldSet::hash()` over keys and
   field bits in index order, so two runs (or the published build and a
   fresh one) compare in one line.

## 13. Migrating the existing embedded tables to the loader

A list for the session that does it; not done here:

| Table | Read in | Note |
|---|---|---|
| `crates/sim/data/biospheres.toml` | `sim::biospheres` | `parse(include_str!)` in a `OnceLock`: swap for `load_table` |
| `crates/sim/data/bodies.toml` | `sim::bodies` | same pattern |
| `crates/sim/data/milestones.toml` | `sim::milestones` | same pattern |
| `crates/sim/data/roots.toml` | `sim::names::lexicon` | also read by `tests/roots.rs` |
| `crates/sim/data/adjectives.toml` | `sim::names::lexicon` | also read by `tests/adjectives.rs` |
| `crates/sim/data/epithets.toml` | `sim::names::lexicon` | |
| `crates/sim/data/rocks.toml` | `sim::patch::geology` | the patch goes in layer 1; the table moves with the particle columns (0e) |
| `crates/sim/data/capabilities.toml` | `sim::traits::schema` | |
| `crates/sim/data/traits.toml` | `sim::traits::schema` | |
| `crates/sim/data/palette.toml` | `sim_core::palette::TEXT` | has its own `palette-reload`; fold that into the loader |
| `crates/sim/data/habitus.toml` | `sim_lore::stand` | also `sim-lore/tests/habitus.rs` |
| `app/assets/controls.toml` | `app::input::keys` | |
| `app/assets/menus.toml` | `app::ui::menus` | |
| `app/assets/theme.toml` | `app::ui::theme` (`BUILTIN`) | |
| `app/assets/layout.toml` | `app::ui::windows::layout` | |
| `crates/sim/data/knobs/*.toml` | `sim/build.rs` generates the knob table | The *shape* (which knobs exist, their units) needs Rust, so it stays generated. The *default values* can be read at run time through the loader, with the generated table as the schema; a new knob is "needs Rust". |
| `companion/*.html, css, js` | `companion::routes` | not tables; already worth an override for UI work, same loader |

## 14. What 0c needs from this crate, and known gaps

0c ports erosion, routing, climate, tectonics and the app's readers to
`sim-space`. What they get, and what is missing or only sketched:

- **A `Mesh`-like surface:** `len`, `area`, `sample_pos`, `neighbours`
  (with face lengths), `locate`, `sample`. `Mesh::ls_gradient*`, `smooth`,
  `disc` and `rings` have no counterpart yet. They are small and belong in
  `sim-space` as per-leaf stencils (`gradient(i, values)`, `disc(p, r)`),
  added when the first port needs them rather than guessed now.
- **Finite-volume fluxes:** neighbours carry face lengths, and distances
  come from samples. A flux helper (`for_each_face(|i, j, length, dist|)`,
  each face visited once, in order) is the likely first addition.
- **Routing:** needs a deterministic order of leaves by height (sort by
  `(height bits, index)`), and `touching` for multiple flow directions.
  Basins and lakes across seams work through the neighbour lists as they
  are.
- **Climate on coarse levels:** "one tree for all" means climate solves on
  an ancestor level. Needed: `Space::level_view(level)`, the set of nodes at
  a level (leaves coarser than it count as themselves), with restriction
  (sum or mean, as in the remap) and prolongation (the split rules). Not
  designed in detail yet.
- **Tectonics:** particle store, rotation, binning. Missing: insertion and
  removal rules, crust per leaf from bins (mean, max, youngest), the 2:1
  refinement around plate boundaries, and the plate decision rule that
  must not read surface state (`predictable_plates`).
- **Snapshots:** keys, fields with `saved`, tendencies, scheduler bounds,
  particles. Serde derives come with 0c's `FORMAT` bump; 0b leaves types
  serde-ready (plain data, no pointers).
- **Render fields:** the app's tiles can address leaves by key directly,
  and a tile's texels sample through `sample_many`. That replaces
  `bake_lookup`'s `CellLookup` texture and `refine.rs`.
- **Ocean and air columns:** stored per leaf; only remap and layer
  operations exist. The physics that fills them is 0e.

## 15. Status of the implementation

Built 2026-12-12 on branch `sim-space-impl` (worklog
`worklogs/2026-12-11-sim-space-impl.md`). The crate is
`crates/sim-space`; the loader is `sim_core::data`.

| Item | State |
|---|---|
| Keys, faces, warp, seam table (`key`, `cube`) | built, tested; the app's `tiles.rs` test `faces_match_sim_space` checks frames, warp, inverse and all twelve seams against it |
| Linear quadtree, geometry, refine/coarsen with 2:1 edge balance (`tree`, `space`) | built, tested (areas sum to 4π within 1e-12, neighbour symmetry, face lengths add up to perimeters, refine-then-coarsen returns the same tree and hash) |
| Samples, `locate`, `touching`, `sample` (`sample`) | built, tested (constants to rounding, coverage on random points, continuity along a 20,000-step path across levels and a seam) |
| Fields (`fields`): Rust fields with `In<U>` handles, data fields from `fields.toml` layers, namespaced ids, the permission gate, conserving remap, tendencies, built-in decay/diffuse/relax | built, tested (stock and intensive totals within 1e-12 over 12 random refine/coarsen rounds, exact per-parent split, a constant intensive field stays bit-exact) |
| Shell columns (`columns`), with `shells.toml` | built, tested |
| Crust particles (`particles`) | built, tested (100k-step full turn drifts < 1e-9, binning deterministic and in id order) |
| Scheduler (`schedule`), reading the sim's `schedule.toml` | built, tested (even chunks, each leaf once per cycle, refinement mid-cycle) |
| Refinement criteria (`refine`), reading the sim's `refinement.toml` | parser, binding to signals and decisions built; budget handling is the inspector's for now |
| Data loader (`sim_core::data`) | built, tested: embedded, dev override (`PLANETSIM_DATA`, `dev-data` feature, on in the app's `dev`), mods in `mods.toml` load order in every build, hashes of every layer read |
| `Kg`, `M3` units | added |
| 0c gaps (port plan §8), branch `port-pre` | `Neighbour::dist`; `stencil` (gradient and its weights, smooth, disc, rings, `for_each_face`); `sample_weights`, `sample_many`; `view` (`level_view`, `CoarseView` with restriction and prolongation); particles in plate frames with area, `State`, attribute columns, `Bins::near`, `Particles::hash` |
| Headless checker and published build | `planetsim-check` (`crates/checker`): loader tables, mods, compiled-in tables (needs-Rust note when edited), rules, `--run` digest; `scripts/published.ps1` publishes and launches; `sim_core::data::set_roots` |
| §15 chores | workspace member, `lint` and `docs` aliases, `clippy.toml` copy with a match test, a grep test against new `include_str!` tables (allow list of today's 18 uses) |
| Isotropy | measured (below); jitter stays 0.75 |

### Isotropy numbers (§9)

`cargo run --profile fast -p sim-space --example isotropy` (CSV on
stdout, this table on stderr); `tests/isotropy.rs` runs four of the
jitters and asserts that jittered MFD beats regular steepest descent.
Level 7, the central 64 × 64 cells of face 0, θ = 0°–87° in 3° steps,
five noise seeds:

| method | jitter | mean abs error (°) | max abs error (°) | mean spread (°) |
|---|---|---|---|---|
| steepest descent | 0.00 | 9.20 | 18.47 | — |
| steepest descent | 0.25 | 7.74 | 16.76 | — |
| steepest descent | 0.50 | 5.33 | 13.71 | — |
| steepest descent | 0.60 | 4.66 | 12.16 | — |
| steepest descent | **0.75** | **4.28** | 13.52 | — |
| steepest descent | 0.90 | 4.54 | 13.48 | — |
| steepest descent | 1.00 | 5.00 | 14.90 | — |
| MFD (Freeman 1.1) | 0.00 | 0.24 | 0.51 | 9.1 |
| MFD (Freeman 1.1) | 0.50 | 0.34 | 0.83 | 9.2 |
| MFD (Freeman 1.1) | **0.75** | **0.45** | 1.30 | 9.2 |
| MFD (Freeman 1.1) | 1.00 | 0.89 | 2.01 | 9.2 |

Reading: multiple-flow routing is already unbiased in its *mean*
direction on a regular grid (the flux centroid is symmetric); the grid
shows in single-thread routes. Jitter halves steepest descent's bias, with
the minimum at 0.75, while MFD's error grows slowly with jitter. 0.75 is
also the largest jitter the kernel radius 1.25 covers (§3). So the default
stays **0.75** (`space.toml`).

### Differences from the design

- **Tables follow `docs/data-schemas.md`:** `schedule.toml`,
  `refinement.toml` (not `refine.toml`), `fields.toml` and
  `mod_policy.toml` are the sim's, in `crates/sim/data`; sim-space reads
  them by path (`data_file!("../sim/data", …)`). `space.toml` keeps only
  `jitter` and `kernel_radius`; layer counts are in `shells.toml` (with
  `keep_top`), the stored depth in `refinement.toml`.
- **Handles in load order** (core first), not sorted by name
  (data-schemas decision 5). `writable`, not `mod_writable`.
- **Mods:** a mod's file of a row table (fields, schedule `luau` rows,
  refinement criteria) adds rows in its namespace. Singleton tables
  (`space.toml`, `shells.toml`, `mod_policy.toml`) read core layers only
  (`load_core_table`); a mod's copy is reported and ignored until patches
  exist. Mods folder: `PLANETSIM_MODS`, else the worktree's `mods/` in dev
  builds, else `mods/` beside the executable.
- **Area quadrature:** 3×3 Gauss–Legendre from level 10 (not 2×2 from
  16). The 2×2 rule's children did not sum to their parent within 1e-14
  at level 10; the 3×3 rule does, and the closed form loses digits from
  about level 10.
- **`sample` reproduces constants to rounding** (a few ulps), not
  bit-exactly; Shepard normalisation rounds.
- **`coarsen` takes `want(first_index, parent_key)`**, like `refine`.
- **The write policy** is `mod_policy.toml`'s `write_policy`, passed to
  the gate by the caller; the gate refuses `set` on Rust fields
  (data-schemas decision 20) and logs every write.
- **Not built:** patches and the table registry; serde on `Space`,
  `FieldSet` and particles (0c's `FORMAT` bump); the vector-field helper
  (G6). The checker covers data-schemas §5 A, B4–B6, B8 in part, B12
  through the compiled tables' own checks, D16 (rules load) and F21 in part
  (`--run` digest); the rest needs the registry and the Luau environments.
- **Migrating the 16 existing `include_str!` tables** (§13) is next work
  for the data track; the grep test's allow list names them. Done since:
  the knob defaults (a `default` column read at run time, the generated
  table stays the schema) and `coasts.toml` (new, on the loader).

## 16. The sim-space inspector

A debug view of the tree on the globe, built from the running world, so
the shared addressing and the refinement can be seen
(`app/src/render/spaceview.rs`; config `app/assets/spaceview.toml`).

- **Open it:** press **B** (`space_view` in `controls.toml`), or View →
  "sim-space inspector". **Shift+B** (or the menu's "with LoD tiles")
  adds the CDLOD tiles selected this frame as green outlines. For a run
  that starts with it on: `PLANETSIM_SPACEVIEW=1` (or `=tiles`) with
  `cargo fast`.
- **What it shows:** leaf outlines coloured by level (warm coarse to cool
  fine), each leaf's jittered sample as a small white cross, the twelve
  cube seams in red.
- **How it refines:** `refinement.toml`'s levels and criteria (the sim's
  own), capped by `spaceview.toml` (`max_level` 10, `max_leaves` 80,000),
  over signals from today's fields: relief inside the leaf (interpolated
  elevation at 3×3 points plus every cell inside), coast distance and
  plate-boundary distance in leaves, river discharge in m³/s. Criteria on
  signals the world doesn't have yet (marks, biomass) are skipped and
  logged. Over budget, criteria are dropped lowest priority first.
- **Cost:** rebuilt every 2 s on a background thread (150–280 ms for
  ~60–80k leaves, fast build); the sim thread copies plate ids and
  discharge into its frames only while the view is on. Each rebuild logs
  the leaf counts per level and the main-thread time (0.28–0.39 ms
  per frame mean). Frame bench at 4K (fast build, ~80k leaves): globe
  3.8 → 4.6 ms mean, limb 5.5 → 6.4 ms; tile outlines add little. Off,
  it costs nothing.

