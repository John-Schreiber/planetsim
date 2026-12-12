# Tectonic landforms: faulting, horst and graben, basin and range, karst

> **Now (2026-12-05):** Partly done: B and C are in master. A, A4, C1 feedback and D are queued. Strike-slip is on hold. See the [roadmap](../roadmap.md) for order and open decisions.

Status: Parts B and C built on branch `landforms` (2026-12-03), Part A not
built (a proxy stands in); see "Status (2026-12-03)" at the end and
`docs/landforms-status.md`. Owner decisions are before it. It builds on the tier 1/2/3 design
in `docs/rendering-and-lod.md` (geology record, generated geological map,
focus patch) and on `docs/mesh-and-tectonics.md`. It does not change the
order of the work queue.

## The scale problem

A level-6 cell is ~110 km across. Most structural landforms sit *between*
that and the focus patch's 100 m grid:

| Feature | Typical size | Lives at |
|---|---|---|
| Basin-and-Range province, rift system, karst region | 300–1500 km | super-tile (global cells) |
| Continental rift valley (East Africa, Rhine) | 30–60 km wide | sub-tile, with a super-tile signature |
| A single range or basin in Basin and Range | 15–30 km spacing | sub-tile |
| Horst, graben, half-graben, tilted block | 2–30 km | sub-tile (patch / tier 2) |
| Fault scarp, triangular facets, fans | 0.1–5 km | patch |
| Polje, large doline, tower karst | 0.2–20 km | patch |
| Small dolines, karren, cave mouths | < 200 m | shader detail only |

So: **the province is sim state, the structures are generated, and the
small landforms are simulated in the patch.** Effects that cross scales
go upward as parameterisations and downward as generator inputs. A sub-tile
model is never run globally.

## What exists today

- Rigid plates and boundary classes: `Boundary::{Interior, Spreading,
  Subduction, Collision, IslandArc}` (`tectonics.rs:321`), plus
  `convergence_m_yr`. **There is no transform class and no shear
  component**, so strike-slip faults cannot appear.
- Extension happens only at the moment of a rift (`rift_thinning` on gap
  cells, `tectonics.rs:847`). Thick crust never collapses, and there is no
  back-arc extension.
- Uplift is per cell (`World::uplift`). The patch takes 15 % of it as a
  smooth field.
- The patch's rock comes from `Geology::rock(x, y, depth)` with three
  derived `Setting`s (Platform, Orogen, Volcanic; `patch/geology.rs`).
  The Platform column already holds `CapLimestone` and `MassiveLimestone`
  over shales, which is a ready-made karst and spring test.
- Global lake filling with evaporation (`erosion.rs`) and carbonate burial
  by sea life (`world.rs:879`) already exist. Karst and endorheic basins
  can hook into both.

## Part A — super-tile: a deformation regime per cell

### A1. Boundary kinematics with shear

At each boundary cell, split the relative plate velocity into a normal part
(opening +, closing −) and a tangential part (shear). Store both, not
just `convergence_m_yr`. Add `Boundary::Transform` for cells where shear
dominates (|v_t| > 2|v_n|). This is a plate-side quantity, so it may feed
plate decisions. It keeps `tests/predictable_plates.rs` valid because it
reads only plate state.

### A2. A distributed-strain field

Rigid plates confine deformation to one cell. Real continents deform over
wide zones when the lithosphere is weak. Spread the boundary strain rate
into the plate over a width

  W = W0 · f(tectonic_m, heat)

wide for thick, hot continental crust (Tibet, Basin and Range: 500–1000 km)
and narrow for cold cratons and ocean floor (one cell). The per-cell
results:

- `strain_rate` (2D, horizontal): extension, shortening and shear rates,
  plus a principal azimuth **in the plate's rest frame**;
- `strain_total`: cumulative per regime. This becomes tier 1's
  "Deformation" entry (fold strike, shortening, rift direction,
  stretching, fault flags), which that doc already reserves.

A cell's **regime** then follows from it: stable, extensional (narrow
rift / wide rift / back-arc), compressional (fold-thrust / foreland
basin), transform (strike-slip / transtension / transpression).

### A3. Two endogenous sources of extension (no hand-placed rifts)

These replace a set rule with a stock-and-flux balance, as the
endogenous-feedback direction asks:

1. **Orogenic collapse.** When thick crust (high `tectonic_m`) is no
   longer held up by convergence, gravity spreads it. Driving stress grows
   with crustal thickness above a reference. The resisting stress is the
   boundary force (convergence) plus strength. Where driving exceeds
   resisting, the cell extends at a rate set by the excess, thinning
   `tectonic_m` until the two balance. A mountain belt whose collision
   stops then turns into a Basin-and-Range province by itself, as the
   western US did after the Laramide orogeny.
2. **Slab rollback / back-arc.** Behind subduction of old, dense ocean
   floor (`age_myr` at the trench above a threshold), the overriding plate
   extends: the Aegean, the Sea of Japan, the Pannonian basin.

Both change only `tectonic_m` and the strain field. Plate motion stays as
it is. Isostasy already turns thinning into subsidence.

### A4. What the global sim gets from sub-tile structure

Each item is a parameterisation, derived analytically from the same
generator statistics that Part B uses:

- **Closed-basin fraction** in extensional cells: the share of runoff that
  ends in sub-cell playas instead of leaving the cell. It depends on block
  spacing, throw rate and sediment supply against aridity, and it feeds
  the existing lake/evaporation balance. Basin and Range then *drains
  inward* at the globe scale, as it should, and traps its sediment.
  Evaporites become a layer for tier 1.
- **Rift shoulders:** flexural uplift either side of a narrow rift and
  subsidence on its axis. This uses the existing flexure pass applied to
  the thinning load, so it needs no new mechanism.
- **Fault-damage erodibility:** K is multiplied up along active faults,
  because fractured rock erodes faster and rivers follow faults.
- **Transform valleys:** linear low corridors along strike-slip zones, plus
  pull-apart basins at releasing bends (Dead Sea) and pressure ridges at
  restraining ones.

## Part B — sub-tile: faults generated from the cell record

### B1. A deterministic fault set

`faults(cell record, rest-frame position, seed) → segments`, in the style
of tier 2 (regenerated, never stored):

- Strike = the cell's principal azimuth, ± jitter. Spacing comes from the
  regime (wide rift: 15–30 km; narrow rift: one master fault per 40–60 km
  segment; fold-thrust: 5–15 km).
- Lengths follow a power law, and displacement scales with length
  (D ≈ 0.01–0.05 L). Segments relay and overlap at their tips.
- Polarity is chosen per province: alternating for horst and graben,
  consistent within a domain for tilted blocks and half-grabens. Polarity
  flips across accommodation zones, as in East Africa.

**Consistency rules between the scales** (the part that has to be right):

1. The sum of fault heave across a cell equals the cell's
   `strain_total` × width, so the sub-tile structure accounts for exactly
   the extension the globe recorded.
2. Generated relief is zero-mean about the cell elevation, as the patch's
   noise already is (`landscape.rs` `from_world`), so global hypsometry
   does not change.
3. Everything is fixed to the rest frame, so faults travel with the
   continent and do not slide under it (motion feel).
4. Each fault's slip *rate* is the cell's strain rate. Throw grows through
   a patch spin-up, so the canonical spin-up (tier 3) still gives the same
   answer whether the patch was cached or regenerated.

### B2. In the focus patch

- **Uplift as a fault field.** The patch's `uplift[i]` gains a footwall-up,
  hanging-wall-down term from each fault, tapered at the tips and with a
  flexural shape (footwall rotation and hanging-wall rollover). Scarps then
  grow, and the existing erosion produces triangular facets, wineglass
  canyons, alluvial fans and bajadas without new code.
- **Rock offset across faults.** Call `Geology::rock(x, y, depth +
  throw(x, y))`, and add block tilt for dominoes. Strata then step across
  faults in canyon walls and the cross-section tool. Tilted blocks expose
  older rock on their footwall crests, giving the hogbacks and cuestas that
  the Platform's regional dip already hints at.
- **Closed basins.** The patch today drains a closed basin at its lowest
  edge. Wide-rift patches need internal sinks: playas that fill with
  sediment (a new `Rock::Alluvium` / `Evaporite`) and a lake level from the
  local water balance.
- **New `Setting`s:** `Rift`, `BasinRange`, `FoldThrust` and `Transform`,
  chosen by `setting_at` from the regime once Part A exists. Until then,
  derive them from `Boundary` + `tectonic_m` + convergence history, the
  same trick the patch already uses.
- **Strike-slip (later):** horizontal offset needs semi-Lagrangian
  advection of `h` on one side of the fault, because 1 cm/yr over a 100 kyr
  step moves ten 100-m cells. Offset streams and shutter ridges are the
  payoff. Defer this until the patch handles horizontal motion.

## Part C — karst: lithology × climate × base level

Karst is not tectonic, but tectonics sets it up. Uplift exposes carbonate
platforms, and the height above base level sets how deep the karst goes.

### C1. Super-tile

- **Carbonate stock per cell** (a precursor of the tier 1 layer stack):
  `carbonate_m` grows while a cell is continental, submerged, shallow
  (< ~200 m) and warm, scaled by shelled life. This reuses the
  `world.rs:879` burial term, so reefs and platforms become a product of
  life, which fits the life-centred direction.
- **Exposed karst fraction** = exposed carbonate × a climate factor
  (runoff, temperature, soil CO2 from vegetation). In arid climates it is
  near zero. Humid temperate climates give dolines; humid tropical
  climates give towers and cockpits.
- **Effects:**
  - Chemical denudation ∝ runoff (tens of mm/kyr). Mass leaves as solute.
    On timescales over 100 kyr this is CO2-neutral (unlike silicate
    weathering), so it does not enter the climate balance.
  - A fraction of runoff goes **underground**. Surface discharge and
    fluvial incision drop, and the water re-emerges downstream at springs.
  - Soil is thin, so fertility is lower (ties to the rock-to-ground plan).
  - Karst depth = height of the carbonate above local base level. Uplift
    or a sea-level fall deepens it, and drowning makes it fossil.

### C2. Sub-tile (patch)

- `Props` gains `solubility`. Dissolution is a third erosion law beside
  incision and cliff retreat, with rate ∝ local runoff × solubility.
- **Dolines** are point sinks seeded at fault and joint intersections from
  B1, so karst follows the structure, as on Earth. A sink captures flow,
  which leaves dry valleys downstream.
- **Springs** come from the stratigraphy. Water sinking through
  `CapLimestone` / `MassiveLimestone` emerges where the base of the
  limestone meets the shale below (`STRATA` already has both contacts).
- **Poljes:** flat, closed floors on insoluble rock inside a graben. This
  is where B and C meet (the Dinaric karst is fault-controlled).
- **Towers:** residual hills where long dissolution meets humid tropics.
  They should emerge from the dissolution law over a long spin-up. If they
  don't, that shows the law is wrong.
- Features smaller than 200 m (small dolines, karren) are shader detail
  driven by the same karst fraction.

## Part D — payoffs for play and life

- **Life:** rift lakes and endorheic basins isolate populations, so they
  become speciation hotspots (rift-lake fishes). Karst gives cave
  endemism and spring oases. Both can feed `evolution.rs` through an
  isolation term per ecoregion.
- **Lore and field guide:** names for provinces ("the Sundered Ranges",
  "a polje of the …") and notices such as "orogenic collapse: the
  mountains are spreading".
- **Player tools** (CAD-meets-RTS): a drawn fault line with throw and slip
  sense, and a "pull apart" brush that adds extensional strain. Both write
  the strain record, so the effect plays out through the sim instead of as
  a one-shot `reshape`.
- **Map layers:** Regime (stable, extension, compression, shear), fault
  traces as line art at mid zoom, and Karst.

## Order

Each step is testable headless and leaves plates predictable.

1. **A1 shear + transform class.** Small. Check against `compare` that
   transform boundaries fall where plate motion is tangential.
2. **A2 strain field + A3 orogenic collapse and back-arc.** Check that a
   collision that stops produces a widening, subsiding high plateau over
   10–30 Myr, and that hypsometry stays within today's bounds.
3. **B1 fault generator + B2 fault uplift and rock offset in the patch.**
   Prototype it in the `canyon` example first, as a Basin-and-Range test
   patch beside the plateau.
4. **A4 closed-basin fraction** and rift shoulders (globe-visible).
5. **C1 carbonate stock + karst fraction**, then **C2** in the patch.
6. Strike-slip in the patch, player tools, life isolation term.

Steps 2 and 5 write fields that tier 1's geology record will later own.
Shape them as that record's "Deformation" and "Layer stack" entries so
they are not built twice.

## Owner decisions (2026-12-02)

- **Orogenic collapse is on by default.** Re-tune against hypsometry and
  the `compare` targets rather than shipping it at zero behind a knob.
- **Playas and evaporites join the rock-to-ground material table now**,
  not after tier 1. `Alluvium` and `Evaporite` get full material entries
  (K, Sc, retreat, diffusivity, weathering, colour, and solubility for
  evaporite).
- **Strike-slip in the patch is in scope** ("I think so": a tentative
  yes). Keep it last in the order. Prove horizontal advection on a test
  patch before committing to it, and come back to the owner if the cost
  is high.

## Status (2026-12-03)

Built on branch `landforms` (not merged). Details, numbers and open work
are in `docs/landforms-status.md`.

- **Part A: not built.** `sim::landforms::BoundaryProxy` guesses each
  cell's regime (Stable, NarrowRift, WideRift, FoldThrust, Transform),
  axis, strain rate and total strain from boundary classes, the
  normal/shear split of plate velocities at plate edges, convergence and
  `tectonic_m`. Everything reads it through the `DeformationSource`
  trait, so A2/A3 can replace it without touching the generators.
  The owner accepts that the stand-in makes about 10 % of land cells wide
  rifts (2026-12-03). Proxies: collapse above 45 km of `tectonic_m` with
  no convergence within two rings; back-arc two to three rings behind a trench consuming
  >60 Myr ocean floor; total strain = rate × 5 Myr (`PROXY_ACTIVE_YR`);
  rate caps per regime.
- **B1: built** (`sim::patch::faults`). Faults are owned by
  (seed, plate, rest-frame cell), so they travel with the plate and
  patches agree at shared edges bit for bit. Rules 1–4 hold (rule 1 to
  within the test's ±40 %, rule 2 per transect by construction).
  Accommodation zones are cell boundaries (polarity drawn per cell).
- **B2: built.** Fault uplift joins the patch uplift while the regime is
  active. Rock offset and block tilt come from the rock frame rising with
  it (no separate `depth + throw` call needed).
  - `Setting::{Rift, BasinRange, FoldThrust, Transform}` exist, and patches
    pick them by regime (`patch_setting`). `setting_at`, and so the globe,
    doesn't use them yet.
  - `Alluvium` and `Evaporite` are full rocks.toml entries, and every rock
    has a `solubility` (owner decision 2026-12-02).
  - Closed basins use the existing lakes and salt crusts.
- **Strike-slip: proved on a test patch, not wired; wiring is on hold at
  the owner's request (2026-12-03)** (`sim::patch::shear`,
  whole-cell semi-Lagrangian shifts). Cheap; wiring it needs decisions,
  see the status doc.
- **C1: built, derived not stored** (`landforms::karst_at`). No carbonate
  stock yet; `GroundLithology` weights `ground`'s bedrock mix by each
  rock's solubility in rocks.toml. No globe
  feedback (denudation, underground runoff, fertility) yet.
- **C2: built** (`sim::patch::karst`): dissolution, doline sinks on a joint
  lattice and fault traces, springs at soluble-over-insoluble contacts.
  Poljes and towers are not coded and not yet seen to emerge.
- Part D: not started.
