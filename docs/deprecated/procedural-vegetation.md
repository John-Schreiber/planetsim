# Procedural forests and grasslands from the lineages' adjectives

> **Now (2026-12-05):** Partly done: Part A is in master. Parts B–E are queued. The former status page is folded in at the end. See the [roadmap](../roadmap.md) for order and open decisions.

Status: Part A (sim side: looks, habitus table, stands) built 2026-12-03 on
branch `vegetation`; Parts B–E not started. See "Status (2026-12-03)" at
the end. The owner's decisions are before it. It builds on "Life as things, not tints" (option 5 in
`docs/rendering-and-lod.md`), the specimen plates (`crates/sim/src/plate.rs`)
and the adjective lexicon (`crates/sim/data/adjectives.toml`). It does not
change the order of the work queue.

## The idea in one line

The words that name and describe a producer lineage also say how its
stands look. *Conicus* makes spires, *flabellatus* fans out, *repens* hugs the
ground, *gregarius* grows in groves, and *ruber* is red. A forest of
*Melanorhiza conica rubra* is then a red, spiry forest. The name, the field
guide, the plate and the landscape all come from one choice of words.

## What exists today

- **Globe:** `render::life_fields` gives each cell four values: plant cover,
  canopy (the woody share), sea bloom and lights. `render::plant_colours`
  mixes a colour per cell from base colours (forest, herbs, mats), pigment
  and 12 % of a hash hue. `globe.wgsl` darkens the ground with two fbm
  textures: a mottle, and finer "crowns" scaled by canopy. Every forest on
  the planet has the same texture; only the colour differs.
- **Focus patch:** `Patch::cover` is the world's vegetation field resampled
  (256², 200 m). `patchview::publish` blends one ground colour over rock,
  less on steep ground. There are no stands, no riparian strips and no tree
  line.
- **Words:** `names::word(group, view, rng)` picks a register-weighted
  adjective per group (size, texture, shape, colour, habit, climate,
  substrate, place, abundance). `Evolution::field_guide` draws size,
  texture, shape and colour from a per-lineage hash RNG
  (`name_style ^ node`), so the choice is deterministic but not stored.
- **Shapes:** `plate.rs::grow` is a small branching L-system driven by
  `form`, `LIGNIN`, `ROOTS`. `Lineage::body` gives a body noun (tree,
  spire, canopy, thicket; frond, tower, creeper, cushion; mat, film ...).
- **Cell buffer:** `prep::pack_cells` writes 9 words per cell; all are in use
  (word 8 holds wind, rain and temperature), so stands need a 10th word.

### Scale check (this decides the approach)

At the camera floor (`MIN_ALTITUDE` 0.004 ≈ 25 km, `FOV_NEAR` 1.0 rad,
2160 px high), one pixel covers ~12 m straight down and 20–50 m toward the
tilted horizon. A 20 m crown is one pixel or less. **At every zoom we have
today, a forest is a texture, not a set of objects.** Individual crowns need
a lower camera over the focus patch (question 2). So the plan does textures
first, and instances only once the camera can get close enough to see them.

## Part A: a lineage's look (sim crate, no rendering)

### A1. Store the chosen words: `Look`

Factor the word choices out of `guide_appearance` into
`Evolution::look(&Lineage) -> Look`: the size, texture, shape, colour and
habit adjectives (lexicon indices), drawn in the same order from the same
hash RNG. `guide_appearance` then reads from the `Look`, so field-guide
text stays byte-identical (golden test on a fixed world). Cache it per
lineage node. Traits change only at speciation, so it is computed once per
lineage, not every frame.

Habit is new to the guide's draw order. Draw it last, so the earlier
words don't change.

### A2. Words to visual parameters: `data/habitus.toml`

A data table (like `adjectives.toml`, loadable by the Luau layer later)
maps each adjective to changes in a small parameter set, the **habitus**:

| Parameter | Meaning | Set mostly by |
|---|---|---|
| `height` | stand height, m (also shadow length) | size (log mass), `LIGNIN` |
| `crown` | crown shape: 0 spire … 0.5 round … 1 flat-topped/umbrella | shape |
| `crown_size` | crown diameter / height | shape, size |
| `openness` | gaps inside crowns (feathery vs solid) | shape (ramosus, plumosus, pinnatus) |
| `spacing` | mean distance between crowns, in crown widths | climate (aridus → wide), abundance, water need |
| `clumping` | 0 even … 1 groves and clearings | habit (gregarius, solitarius), abundance |
| `blade` | ground layer grain: 0 cushion … 1 long thin blades | shape (filiformis, linearis, tenuis), habit |
| `twist` | swirl or spiral in the ground texture | shape (spiralis, tortuosus, contortus, circinatus) |
| `gloss` | specular sheen, sun glints | texture (nitidus, lucidus, vitreus; `REFLECTIVE`) |
| `rough` | high-frequency contrast in the canopy | texture scale (smooth → spiny) |
| `colour`, `colour2` | crown colour and underside/stem colour | colour (hue, lightness), pigment, form[3] |
| `layer` | canopy, ground, climber or crust | habit (erectus, repens/prostratus, scandens, pendulus), body |

Rules:

- Each entry is a small nudge (`crown += 0.3`), applied on top of a base
  from the lineage's raw traits (`form`, `size`, `water_need`, `pigment`,
  innovations). Two lineages with the same words still differ slightly.
- **The colour word wins.** If the colour adjective has a `hue`, the crown
  colour takes it (*ruber* forests are red, *caeruleus* blue-green). Pigment
  sets lightness. This replaces `plant_colour`'s base colours plus hash hue
  (question 1).
- A test checks that every shape, texture, habit and colour adjective in
  the lexicon has a habitus entry or an explicit `none`, the way
  `tests/adjectives.rs` checks the lexicon.

### A3. Who forms stands (no kingdoms)

Stands are made by **sessile land life**, not by "plants":
- land lineages with `Photo` (or `Chemo` on land) energy, weighted up by
  multicellularity and roots;
- `FLIGHT` or a motile habit word (errans, vagans, cursor) sends a lineage
  to the fauna specks instead, even if it photosynthesises;
- sessile heterotrophs (wood-eaters, `LIGNIN_DECAY`) don't make stands, but
  they open **gaps** in the canopy where they are dense.

Body and innovations pick the default `layer`:
`LIGNIN` → canopy (tree, spire, canopy, thicket); `ROOTS` without `LIGNIN` →
ground layer (frond, tower, creeper, cushion); not multicellular → crust
(mats with a cracked-polygon texture). Habit words move it: *scandens*
makes a climber that drapes over the canopy layer, *repens* puts a rooted
lineage on the ground layer.

### A4. Stands per region: forest, savanna, grassland

Each life region gets a **stand**: its top canopy lineage, its top ground
lineage (by biomass), and how much of each. Structure follows from
quantities the sim already has:

- **woody share** (`life_fields[1]`) and **cover** (`life_fields[0]`):
  high woody share → closed forest; middle → savanna (crown clumps over a
  ground layer); low → grassland; low cover → sparse ground over bare soil
  or crust;
- the canopy lineage's `spacing`/`clumping` sets how open the forest is,
  so an *aridus solitarius* tree makes savanna even at a fairly high
  woody share.

A gap in the canopy shows the ground layer, not bare soil. That is what
makes a forest read as a forest.

Output per cell (10th packed word, blended from regions like
`plant_colours`): canopy stand id (12 bits), ground stand id (12 bits),
climber/gap weight (8 bits). Ids index a **habitus table**: one record per
living land lineage (a few hundred at most, 32–48 bytes each), uploaded only
when it changes.

## Part B: the globe (shader)

### B1. Stand texture, two layers

Replace the generic mottle and crowns in `globe.wgsl` with:

1. **Ground layer:** anisotropic noise along the cell's wind direction
   (word 8), stretched by `blade`, swirled by `twist`, coloured by the
   ground lineage. At low `blade` it is cushions (cellular blobs); at
   high `blade` it is a fine combed grain. Crusts are a Voronoi crack
   network.
2. **Canopy layer:** one cellular (Worley) evaluation at the crown
   spacing, giving each feature point a crown. The distance to the point,
   shaped by `crown` (spire = sharp cone, round = dome, umbrella = flat
   disc with a rim), gives a height for the crown's shading and a cast
   shadow toward the anti-sun side. `openness` cuts holes, `clumping`
   thins points with a low-frequency mask (groves and clearings), and
   `rough`/`gloss` set the lighting response. Under the canopy, the
   ground layer shows through the gaps.

Ecotones: the three cells around a fragment may have different ids,
which can't be interpolated. Pick one per fragment, weighted by the
barycentric weights plus a noise offset (stochastic blending). Borders
then look like interfingering stands, not lines.

### B2. LOD and cost

- Far from the ground (pixel footprint > crown spacing ×4), skip the
  Worley pass and use each stand's mean colour and mean shading. This is
  what the globe already pays for today.
- Close up, one Worley pass (3×3 neighbourhood) plus one or two noise
  octaves for the ground layer, gated by footprint like the existing
  octaves.
- Budget: under 0.5 ms of GPU at 4K over full-screen land; measure it with
  the existing telemetry before and after. The habitus table is tiny, and
  per-cell packing adds one pass beside `plant_colours` on the prep thread.

### B3. One look, many uses

The same habitus drives a CPU **stand swatch**: a 128² top-down
rendering of a lineage's stand, drawn with `raster.rs` in the plate style.
It goes on the field-guide card next to the plate ("its forests from
above"), and an example (`cargo ex stands`) writes a contact sheet of all
stands in a seeded world, to review the word → look mapping without
launching the app.

## Part C: the focus patch

The patch (51 km, 200 m cells) is where a landscape can make sense
locally. Per node, on the patch thread at publish time:

- **cover** from the world field, as now, then modified by local terrain:
  - **wetness** from flow accumulation (`p.flow.q`): riparian strips and
    gallery forests along rivers through grassland; marsh on flats near
    the water;
  - **slope**: cliffs bare (as now), talus with scattered crowns;
  - **elevation lapse**: a tree line where the lapse-rate temperature falls
    below the canopy lineage's tolerance, leaving the ground layer above it
    (alpine meadow), then crust, then rock;
  - **fertility** from the regolith stock when the rock-to-ground plan's
    phase 4 lands (thin soil → open stands);
- **stand choice**: canopy and ground ids from the region's stand. Where the
  region has a second canopy lineage with a different water need or cold
  tolerance, the wet or cold side of the patch gets that one, so valleys
  and ridges carry different forests.

The patch is drawn with vertex colours today. To use the same canopy and
ground functions as the globe, it needs a small material (or it could
reuse the globe's shader module). The functions should live in one WGSL
file shared by both, the way `noise.wgsl` is.

## Part D: individual crowns (only if the camera goes lower)

Only worth it if question 2 is yes. Over a focus patch, the camera could
go to a few km, where a 20 m crown is 5–20 px.

- **Sprites from the plate code:** per canopy lineage, rasterise 4–8
  coloured (not inked) variants of `plate::grow`, driven by the same
  habitus (fork count from `openness`, spread from `crown`, height from
  `height`), into a small atlas: 64² per variant, made once per lineage,
  on the patch thread.
- **Instanced billboards:** placed by a hash of the patch node and a
  jitter, density = cover × canopy, only within a radius of the camera.
  Beyond that radius, the B1 texture stands in, and the two cross-fade over
  a band. Target: ≤ 200k instances, one draw call.
- Fauna specks could use the same mechanism later (DESIGN.md already
  suggests plate silhouettes for `fauna.rs`).

## Part E: later, motion and change

- Ground layer sway along the wind, slow, with no beat or pulse (see the
  owner's notes on motion: lag rather than pulsing). Off by default until
  it has been seen on screen.
- Disturbance: burn and impact scars as a recovering cover field (cull and
  impact already reduce populations; the patch would show the scar
  regrowing over Myr); wood-eaters opening gaps; coal-age swamps as dark,
  wet, low-canopy stands.
- Succession on fresh ground (lava, a dried lake): crust → ground layer →
  canopy, from the stand's layers in that order.

## Constraints

- **Visual only.** Everything here is a pure function of (world seed,
  lineage traits, `Look`, sim fields). It uses hashes, never a sim RNG
  stream. A test like `plates_draw_and_change_nothing` checks that a run
  with stands drawn is bit-identical to one without.
- **No new sim state** except the cached `Look` (derivable, so skipped in
  snapshots or rebuilt on load).
- **Deterministic across machines** where it touches the sim crate (use
  `DetMath` as the rest of the crate does). The shader parts don't need to
  be.

## Build order

| Phase | What | Where | Test / check |
|---|---|---|---|
| 1 | `Look` factored out of the field guide; cached per lineage | `fieldguide.rs`, `names.rs` | field-guide text unchanged (golden) |
| 2 | `habitus.toml`, `stand.rs`: habitus per lineage, stand per region, 10th packed word | sim crate, `prep.rs` | coverage test over the lexicon; `cargo ex stands` contact sheet |
| 3 | Globe shader: two-layer stand texture, stochastic ecotones, LOD | `globe.wgsl` (+ shared WGSL), uniform/buffer in all copies | GPU time before/after; screenshots at 3 altitudes |
| 4 | Patch: wetness, tree line, slope, stand choice; shared shader functions | `patch/`, `patchview.rs` | patch screenshot: gallery forest along a river in grassland |
| 5 | Field-guide stand swatch | `plate.rs`/`raster.rs`, `lore.rs` | card shows plate + swatch |
| 6 | Instanced crowns (if the camera floor drops) | new `app/src/flora.rs` | instance count, frame time at 4K |
| 7 | Motion, disturbance, succession | shader, patch | seen on screen by the owner |

Phases 1–2 are sim-side and collide with nothing. Phases 3–4 touch the
globe shader and `patchview.rs`. Those belong to the planetsim-24 session,
and the rock-to-ground plan's phases 3–4 also want them (`Patch::cover`,
patch colours), so coordinate before starting.

## Owner decisions (2026-12-02)

1. **Colour follows the colour word: yes.** A lineage named *ruber* has red
   stands, so the planet's forests take the hues their names promise. This
   replaces today's fixed forest/herb/mat greens.
2. **Lower the camera over a focus patch: yes,** to ~3–5 km, so single
   crowns can show (Part D). It comes after phases 1–4.
3. **Naturalistic close up: yes.** Lit colour on the globe and patch; the
   engraved style stays on plates and swatches. An optional "plate" view of
   the landscape (stipple crowns, hatched slopes) may come later.
4. **Plan only for now.** Nothing is built until the owner says go. It is
   not in the work queue.

## Status (2026-12-03)

Part A is built in the sim crate on branch `vegetation` (commits and test
results under "From the status page" below). Nothing in `app/` changed.

### What exists

- **`look.rs`: A1.** `Evolution::look(&Lineage) -> Look` holds the size,
  texture, shape, colour and habit words (lexicon indices) and the epithet
  if it is a lexicon word. `Looks` is a cache keyed by node and by a
  fingerprint of the traits the words depend on (habitat, energy,
  innovations, pigment, size, form, name), owned by the caller; the
  simulation keeps no new state.
- **The name wins.** An epithet of one of the five groups replaces that
  group's drawn word (a *rubra* lineage is described, diagnosed and drawn
  red). Other epithets (*arida*, *densa*) are kept in `Look::epithet` and
  nudge the habitus too.
- **Field guide.** `guide_appearance` and the Latin `diagnosis` read the
  look's words. Step 1 was byte-identical (checked by dumping three worlds
  before and after); step 2 (the name wins, the diagnosis agrees) changes
  guide text on purpose.
- **`data/habitus.toml` + `stand.rs`: A2.** Group rules (size, texture and
  abundance by scale, colour by hue and lightness, place, substrate and
  climate say nothing) plus word entries; a `none` list for words with no
  visual meaning. `stand::habitus(&Lineage, &Look) -> Option<Habitus>`.
- **A3.** Stand-formers: land, photo or chemo, no `FLIGHT`, no motile habit
  word (`motile = true` in the table). `LIGNIN` → canopy, else ground;
  single cells → crust. *scandens*/*scansorius*/*parasiticus* → climber,
  *repens*/*prostratus*/*serpens* → ground. Biomass is weighted by
  presence (1 + many cells + roots). Land wood-eaters (`LIGNIN_DECAY`)
  open gaps.
- **A4.** `Evolution::stands(&mut Looks) -> Stands`: a habitus record per
  stand-forming lineage and a `Stand` per life region (kind, top canopy,
  ground and climber lineage, cover, canopy cover, ground cover, climber
  share, gap). Kinds: sea, ice, bare, crust, sparse, grassland, savanna
  (≥ 8 % under crowns), forest (≥ 60 %). Crowns close only as far as
  spacing (`1/spacing²`, less with clumping), moisture (absolute rain and
  rain over the canopy lineage's water need), warmth and ice allow.
  Climbers with no canopy to climb count as ground layer.
- **Renderer data (no hookup yet).** `stand::stand_cells(world, stands)`
  packs a `u32` per terrain cell (canopy id + 1: 12 bits, ground id + 1:
  12 bits, canopy cover: 8 bits) from the nearest region, and
  `Habitus::to_gpu()` is a 48-byte record (10 floats, two RGBA8 colours,
  layer in the first alpha). `cargo ex stands -- 4 1 30` prints the stand
  kinds and every stand-former's words and habitus.

### Differences from the plan above

- The habit word comes from its own hashed stream, not after the other
  four words in the guide's stream: the diagnosis draws from that stream
  next, and drawing habit there would have changed it.
- The 8 spare bits per cell hold canopy cover, not a climber/gap weight;
  climber share and gap stay per region in `Stand`. Canopy cover already
  folds in the gap and the climate limits, and the shader needs it most.
- The look is cached by the caller (`Looks`), not in `Evolution`, so
  snapshots and forecasts are untouched.

### Hookup for Part B (globe) and Part C (patch)

All in `app/`, owned by other sessions; nothing here needs to change for
it:

1. In `prep.rs`, keep a `sim::look::Looks` on the prep thread and call
   `world.life.stands(&mut looks)` when life is republished (cheap: one
   pass over lineages × regions, looks cached).
2. Upload `stands.habitus.iter().map(Habitus::to_gpu)` as a storage buffer
   when it changes (a few hundred records at most).
3. Write `stand::stand_cells(&world, &stands)` as the 10th packed word per
   cell (`pack_cells`), in every copy of the cell struct / WGSL layout.
4. Replace `render::plant_colours`' fixed forest/herb/mat greens with the
   habitus colours (canopy colour over ground colour by canopy cover) to
   carry decision 1 to today's globe before the B1 texture lands.
5. Part C: the patch takes the region's `Stand` for its node; the second
   canopy lineage per region (for valley/ridge contrast) is not computed
   yet; add it to `Stand` when C starts.

### Open questions for the owner

- **Many non-green stands.** With the colour word winning, grasslands come
  out red, blue, purple and ochre as often as green (the namer only
  weights green-ish hues ×1.5 for producers). That is what decision 1
  says; look at `cargo ex stands` and say if producers' colour words
  should lean greener.
- **Guide text changed** for lineages whose epithet is a look word, and
  every Latin diagnosis now uses the look's words. Old saves show new text
  (no state is stored, so nothing breaks).

### From the status page (folded in 2026-12-05)

The page `vegetation-status.md` (branch `vegetation`, from master 16c6cb0,
sim crate only) was folded in here; its sections follow.

#### Commits (Part A)

| Step | What | Commit |
|---|---|---|
| A1 | `Look` (size, texture, shape, colour, habit words) stored per lineage; field guide reads it; text byte-identical | 0d028f0 |
| A1b | The epithet wins its group; the Latin diagnosis uses the look's words (guide text changes on purpose) | 6931da1 |
| A2–A4 | `data/habitus.toml`, `stand.rs` (habitus, stand-formers, stands per region), `stand_cells`, `Habitus::to_gpu`, `cargo ex stands` | e84528d |
| docs | The status page (now folded in here) and this section | (next commit) |

All commits were signed normally; nothing is left staged.

#### Tests

- `cargo ftest`: all pass (lib 60, adjectives 5, determinism 3, ground 2,
  habitus 3, patch 13, player_hand 5, predictable_plates 1 (skipped by its
  gate), rocks 2, shocks 2, snapshot 3).
- New: `look::tests::look_is_stable_and_harmless` (cache = fresh draw,
  unchanged survivors keep their look, the guide uses the look's words and
  the epithet's, world bytes unchanged);
  `stand::tests::words_shape_the_habitus` (ruber red, caeruleus blue,
  conicus vs discoideus crowns, layers, movers/fliers/eaters/sea excluded);
  `stand::tests::stands_follow_climate` (forest when wet, warm and wooded;
  none in desert, cold or ice; grassland, savanna, bare, sea; wood-eater
  gaps); `stand::tests::world_stands_are_deterministic_and_plausible`
  (repeatable, harmless, and with trees planted everywhere: forest in every
  wet warm region and never in deserts or on ice);
  `tests/habitus.rs` (parses, only lexicon words, every lexicon group has a
  rule, every lexicon word covered, every word the namer emits over 4000
  random lineages covered).
- `cargo lint`: no warnings in the new or changed code (the remaining
  warnings are pre-existing, in other files).

#### Left

- **Part B (globe shader)**: two-layer stand texture, stochastic ecotones,
  LOD; needs the hookup in the plan's status section (prep.rs `Looks` +
  `stands`, habitus buffer, 10th cell word, colours in `plant_colours`).
  Owned by the planetsim-24 session (`globe.wgsl`, `prep.rs`).
- **Part C (focus patch)**: wetness, tree line, slope, stand choice;
  needs a second canopy lineage per region (not computed yet).
- **B3 swatch / contact sheet image**: `cargo ex stands` prints text only.
- **Parts D, E**: as planned, after B and C.

#### For the owner

- Colour follows the colour word, so many grasslands are red, blue or
  purple. Owner decided 2026-12-03: keep colours as they are for now (no
  green lean in `names.rs`).
- Guide text changed where the epithet is a look word, and all Latin
  diagnoses now agree with the English description.
- Pre-existing, not fixed: the guide's article before multi-word size
  glosses reads "An of middle size spire" (`fieldguide.rs`,
  `guide_appearance`).
