# 2026-12-13 d1-crust-grid (0d step D1: the plates' own crust grid)

Branch `d1-crust-grid` from `0.2` at 1f910de, worktree
`.claude/worktrees/d1-crust-grid`, build folder seeded by copying
`port-0c`'s `target/build-local` (D: nearly full, so
`CARGO_BUILD_BUILD_DIR` points into the worktree). Spec:
`docs/port-plan-0d0e.md` §3.1, §2 ground rules, §5 D1, and the review
(`worklogs/2026-12-13-plan-0d0e-review.md`) findings 1–3 and 15 (fade
measurement), already folded into the plan text.

Resume from: the table below, then `git log 1f910de..`.

## Progress

| Part | State | Commit |
|---|---|---|
| `sim_space::Transfer` (restrict, limited prolong, inject, pick; identity copies) | done | 837d2eb |
| Tectonics on its own `Space` (`World::crust_grid`), `World::crust` per leaf, readers moved, knob `interior.crust_level`, FORMAT 35 | done | 60cee0d |
| Tests on a hand-refined tree: volume per transfer, snapshot replay, `predictable_plates` | done | e7410e6 |
| Continental share mixture (0c row 9), knob `interior.continental_share_mix` | done | 29aec20 |
| Detail fade, knob `interior.detail_memory_km`; `ex crust_grid` (drift, relief) | done | 926d717 |
| Measurements: digest, drift, relief against plate speed | done | this log |

## What was built

**`Transfer`** (`crates/sim-space/src/transfer.rs`). Built from key
containment between two complete trees on the cube. Per leaf: `Same`
node, `Inside` a node (with its sample's offset from the area-weighted
centroid of the node's leaves, in the node's tangent frame), or `Holds`
a run of nodes. Restriction is the area-weighted mean (exact for a
constant); prolongation is a least-squares gradient over the grid
neighbours with a Barth–Jespersen limiter, so restricting it gives the
node back and no leaf leaves the range of its node and neighbours;
`inject` copies classes from the node holding the leaf's sample;
`prolong_flat`, `mean_free`, `anomaly` serve the fade. Equal trees are
the identity and every method copies. Unit tests: Σ value·area kept to
1e-12 both ways, restrict∘prolong = id per node, limiter keeps a step in
[0, 1], a grid finer than some leaves.

**The crust grid** (`crates/sim/src/crust.rs`). `World::crust_grid`
holds the uniform space at `interior.crust_level` (0 = the leaves'
coarsest level at creation; a uniform world's own space is reused, so
the grid is bit-identical to the leaves), the transfer (rebuilt after a
load), and on a refined tree the grid's surface load and uplift and the
leaf thickness and load as last synced. `World::crust` holds `plate`,
`continental`, `continental_share`, `age_myr`, `boundary`,
`convergence_m_yr`, `thickness_m`, `tectonic_m`, `dynamic_topo` per leaf;
every reader outside `tectonics/` (isostasy, the player's hand, derived
fields, ground, landforms, patch, render, scenario export, baseline,
examples, tests, the app's spaceview) moved to it.

Per tick (`World::tick_plates`, called where `plates.tick` was):

- identity: the leaf thickness is copied to the grid, the plates tick on
  the leaf fields directly, the grid's arrays are copied back;
- refined: leaves → grid adds the restriction of what the surface changed
  since the last tick (thickness, surface load); the plates tick on grid
  buffers (zeroed elevation increment, the grid's load and uplift);
  grid → leaves injects plate, crust type, age, boundary, convergence,
  prolongs share, tectonic thickness and dynamic topography, adds the
  prolonged change of thickness, load and elevation, and sets the leaf
  uplift to the prolonged grid uplift; then the fade.

The plate step (`World::plate_dynamics`) works the same way (plume swell
as an elevation increment). Crust births and deaths in the change list
are mapped to the leaf holding the node's sample.

Creation on a refined tree restricts the generator's elevation to the
grid (scenario plate fields are picked or restricted), builds the plates
there, and gives each continental leaf the thickness that floats its own
elevation with the node mean moved to the grid's (so the leaves keep the
generator's sub-grid relief and the grid's volume).

**Share mixture.** `Tectonics::continental_share` per node: the winning
plate's Σ w·area of continental particles over Σ w·area at a gather, 1
or 0 where a node is set whole (ridge, rift, eroded margin, emergence,
creation). The leaves' isostasy (Airy step, crustal flow, the relaxation
target's density, and thermal subsidence of the oceanic share) uses
`TectonicParams::isostatic_elevation_mix`, exact for shares 0 and 1.
Plate decisions keep the boolean type and never read the share.

**Fade.** On a refined tree, after the grid's changes reach the leaves,
each leaf's anomaly in thickness and surface load (leaf less the
prolonged grid value) loses `min(1, v·dt/D)`, `v` its plate's speed at
the leaf; the removed amount is made mean-free per node, so the grid's
crust and volume don't change. Elevation follows through isostasy on the
next step (mantle relaxation 5 kyr ≪ the tick).

## Checks

**Digest at level 7 after the restructure** (`ex world_hash`, which now
also prints `World::digest`): equal to 1f910de at every checkpoint for
level 7 seeds 1, 2, 3 (3 Myr, 30 ticks, three plate steps), level 5 seed
5 (30 Myr) and level 3 seed 1 (20 Myr). Snapshot bytes grow ~4.2 MB at
level 7 (61.9 vs 57.6 MB at creation): `World::crust` is saved.

**After share and fade, `interior.continental_share_mix = 0`** gives the
same digests as 1f910de on the same five runs: the fade is a no-op on a
uniform world (the transfer is the identity) and the share code
reproduces the boolean crust type exactly at 0.

**Low-level tests unchanged:** `ftest-all` green after the restructure
(sim 114 lib tests, all integration tests, `predictable_plates` 87 s);
see "Final checks" for the end state.

**Transfer conservation:** unit tests to 1e-12 (random thickness on a
level 3–5 tree against a level-3 grid and a level-4 grid). On a
hand-refined world (level 5 grid, leaves 5–7, `crust::tests`), Σ
thickness·area on the leaves equals the grid's to 1e-12 at creation and
after each of 15 ticks; a snapshot taken there replays to the same
digest.

**`predictable_plates` on a hand-refined tree:** new test
`plates_ignore_the_hidden_seed_on_a_refined_tree` (leaves at levels 5–7
over a 0.7 rad cap, crust grid at 5, 150 Myr, two hidden seeds): plate
ids, crust type, tectonic thickness per node and the particles' ids,
plates, crust, positions and tectonic thickness equal bit for bit. 50 s
in the fast profile.

**Drift of the share on three seeds** (level 7, 50 Myr,
`ex crust_grid -- drift 7 50`, share mix 0 against the default 1):

| seed | land % | sea level m | land mean m | land p90 m | continental % | shelf (0 to −200 m) % |
|---|---|---|---|---|---|---|
| 1 | 18.99 → 19.23 | 348 → 276 | 888 → 874 | 1993 → 2056 | 32.41 → 32.41 | 3.55 → 4.09 |
| 2 | 23.09 → 23.07 | 168 → 166 | 953 → 954 | 2044 → 2048 | 30.58 → 30.58 | 2.12 → 2.14 |
| 3 | 24.28 → 24.33 | 127 → 125 | 734 → 735 | 1468 → 1466 | 30.64 → 30.64 | 3.40 → 3.34 |

Continental area is identical (the share never reaches plate decisions).
Seeds 2 and 3 move by under 0.1 % of land and 2 m of sea level. Seed 1
moves more: 72 m lower sea, 0.5 % more shelf. Its passive margins now
stand partly at shelf depth instead of at full ocean depth over a whole
node, so the ocean basins hold more water below the old level; that is
the share's intended effect, and seed 1 has the most margin nodes of the
three. Fixture (`world_matches_baseline`, red before this branch) not
re-run: no tuning here.

**Drift of the fade:** zero at level 7 by construction (identity
transfer), confirmed by the digests above.

**Fine relief against plate speed** (`ex crust_grid -- relief 6 40 2 1`:
level 6 floor and crust grid, two levels finer over a 0.6 rad cap,
57,852 leaves; RMS of elevation less its grid reconstruction over the
refined leaves, by the plate speed at the leaf):

| Myr | D = 100 km, land by speed bin (cm/yr) 0–2 / 2–4 / 6–10 | sea 0–2 / 2–4 / 6–10 | D = 0 (no fade), land | sea |
|---|---|---|---|---|
| 0 | 466 / 296 / 628 | 671 / 811 / 548 | same | same |
| 5 | 58 / 68 / 112 | 302 / 293 / 242 | 73 / 102 / 272 | 376 / 397 / 365 |
| 20 | 91 / 113 / 90 | 231 / 319 / 165 | 125 / 186 / 258 | 362 / 477 / 407 |
| 40 | 113 / 117 / – | 251 / 192 / 90 | 160 / 224 / – | 389 / 384 / 306 |

(4–6 cm/yr and > 10 cm/yr bins hold few or no refined leaves on this
seed.) Full output, `land|sea [leaves]` per speed bin:

```
level 6 + 2 over a cap, 57852 leaves, seed 1, detail_memory_km 100
Myr    RMS sub-grid relief (m) of refined leaves by plate speed (cm/yr), land | sea; [leaves]
           0-2              2-4              4-6              6-10            10-    
    0   466| 671 [24033]  296| 811 [ 8887]  289| 530 [ 1228]  628| 548 [ 1451]    -|   - [    0]
    5    58| 302 [24129]   68| 293 [10099]    -|   - [    0]  112| 242 [ 1371]    -|   - [    0]
   10    73| 250 [24756]   84| 317 [ 9568]  170|   - [   46]  139| 227 [ 1229]    -|   - [    0]
   15    84| 220 [26925]  114| 334 [ 7563]  205| 375 [   97]  286| 198 [ 1014]    -|   - [    0]
   20    91| 231 [28799]  113| 319 [ 5769]  309| 486 [  182]   90| 165 [  849]    -|   - [    0]
   25    94| 223 [27689]  118| 332 [ 7040]    -| 333 [  310]    -| 132 [  560]    -|   - [    0]
   30   101| 215 [26777]  104| 363 [ 8080]    -| 252 [  373]    -| 110 [  369]    -|   - [    0]
   35    97| 216 [23101]  102| 238 [11884]  270| 358 [  293]    -|  99 [  321]    -|   - [    0]
   40   113| 251 [19453]  117| 192 [15727]   52| 290 [  189]    -|  90 [  230]    -|   - [    0]

level 6 + 2 over a cap, 57852 leaves, seed 1, detail_memory_km 0
Myr    RMS sub-grid relief (m) of refined leaves by plate speed (cm/yr), land | sea; [leaves]
           0-2              2-4              4-6              6-10            10-    
    0   466| 671 [24033]  296| 811 [ 8887]  289| 530 [ 1228]  628| 548 [ 1451]    -|   - [    0]
    5    73| 376 [24129]  102| 397 [10099]    -|   - [    0]  272| 365 [ 1371]    -|   - [    0]
   10    94| 367 [24756]  137| 478 [ 9568]  329|   - [   46]  268| 428 [ 1229]    -|   - [    0]
   15   111| 348 [26925]  199| 496 [ 7563]  314| 485 [   97]  380| 386 [ 1014]    -|   - [    0]
   20   125| 362 [28799]  186| 477 [ 5769]  426| 836 [  182]  258| 407 [  849]    -|   - [    0]
   25   133| 354 [27689]  189| 547 [ 7040]    -| 681 [  310] 2360| 322 [  560]    -|   - [    0]
   30   143| 342 [26777]  193| 594 [ 8080] 1866| 629 [  373]    -| 353 [  369]    -|   - [    0]
   35   143| 371 [23101]  187| 444 [11884]    -| 834 [  293]    -| 260 [  321]    -|   - [    0]
   40   160| 389 [19453]  224| 384 [15727]  421| 642 [  189]    -| 306 [  230]    -|   - [    0]
```

Reading: the generator's sub-grid relief (300–800 m) is gone within the
first 5 Myr either way (isostasy and erosion), and refined land then
carries ~60–120 m of relief finer than the 144 km grid with the fade,
~100–220 m without it, growing slowly without it. The fade lowers it by a
quarter to a half, most at the faster plates (6–10 cm/yr: 90–110 m
against 260–380 m at 15–20 Myr), as `D/v` says. The "sea" numbers are
inflated by the measure: crust age is injected per node, so ocean floor
is flat within a node while the reconstruction it is measured against
slopes. Rivers re-cut what fades on land; nothing re-cuts the sea floor.
Neither run smears ranges visibly in these numbers; the owner's look at
a refined world waits for D3 (refinement live) and H1 (globe draws it).

Timing note: the D = 0 run took 6 min 44 s against 1 min 20 s with the
fade, but it ran beside the drift runs and the lint; not a measurement.

## Final checks

At 926d717: `cargo lint` clean for every crate this branch touches (the
app's four warnings predate it); `ftest-all` green (sim 115 lib tests,
`predictable_plates` both tests in 118 s, all integration tests); app
tests (`cargo test --profile fast -p app --features dev`) 78 passed;
`PLANETSIM_DEMO=1` run through `cargo fast` (`PLANETSIM_RUN="d1-crust-grid demo"`) went through all its steps and quit by itself (2 min 37 s with the build check); its screenshots in `out/demo-*.png` show the usual globe at 60 fps.

## Open

- Roadmap 0c open decision 5 ("the crust grid is the leaf space") is
  resolved here: a separate uniform `Space`, not a `CoarseView` (plan
  §9.3 decision 8).
- The leaf `continental` flag is injected from the node (a 72 km stair
  step at a refined coast); the share is smooth. Readers that want a
  refined coastline should read the share (≥ ½) or the elevation.
- Crust age and convergence are injected, not prolonged, so refined ocean
  floor has node-wide age steps (see the relief note).
- `World::level()` is still the finest leaf level (plan §3.3 moves it to
  the stored start level in D3).
- Crustal flow and flexure still run on the leaves by neighbour passes
  (mesh-dependent; D2).
- Tick cost of the transfer on a refined tree not measured in release
  (D2's cost check covers a hand-refined tree).
- App lint has four warnings in `app/src/render/effects.rs` and
  `app/src/ui/hud.rs`, from before this branch (3d4e287).

## Decisions for review

1. **Identity fast path.** When the leaves are uniform at the crust level
   the grid *is* the leaf space (cloned), and tectonics ticks on the leaf
   fields directly; the per-leaf arrays are copies. That is what keeps the
   digest bit for bit (increments `h + (h' − h)` would not). *Reverse:*
   always go through the general transfer (digest changes in the last
   bits).
2. **`interior.crust_level` 0 means the start level**, the coarsest leaf
   level at creation (= the uniform level today), resolved once and kept
   as the grid's own level. *Reverse:* data.
3. **What goes which way.** Leaves → grid: thickness and surface load
   only (the world changes nothing else; `tectonic_m`, crust type and
   plate never come back, so plates can't see the surface). Grid → leaves:
   plate, crust type, age, boundary, convergence injected; share,
   tectonic thickness, dynamic topography, uplift prolonged; thickness,
   load and elevation as increments. The plan said "ids and classes copy,
   amounts as increments"; age and convergence are taken as classes (age
   because a prolonged age would blend old ocean floor with continents'
   zero age). *Reverse:* prolong them.
4. **The grid's Airy step** stays where `step_crust_airy` runs now: on the
   leaves, reaching the grid as part of the thickness change at the next
   tick (plan §3.1, review finding 3). Grid-side delamination and flow in
   `apply_uplift_and_delamination` are unchanged.
5. **Share as a mix of heights, not of densities alone,** and only in the
   leaves' isostasy; plate decisions (emergence, buoyancy, scatter) keep
   the boolean type. A knob `interior.continental_share_mix` (default 1;
   0 restores the boolean type bit for bit) so the drift can be measured
   and undone. *Reverse:* knob to 0.
6. **Fade on thickness and load, mean-free per node,** speed from the
   leaf's plate at its sample, `interior.detail_memory_km` = 100 (0 = no
   fade). Elevation is left to isostasy. *Reverse:* knob to 0.
7. **Refined-world creation** gives continental leaves the thickness that
   floats their own generator elevation, with the node mean moved to the
   grid's; ocean leaves take the grid's. *Reverse:* plain prolongation
   (sub-grid relief would then start at zero).
8. **`World::crust` is saved** in snapshots (~4 MB at level 7) rather
   than rebuilt, because the leaf thickness carries surface changes not
   yet sent to the grid. FORMAT 34 → 35.
9. **`grid::refined_around`** (a cap refined `rounds` times) is the
   hand-refined tree for tests and `ex crust_grid`, until stored
   refinement exists (D3).
