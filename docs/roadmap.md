# Roadmap: plans, work queue and open decisions

The one place to look for what is planned, what comes next, and what waits
on the owner. Version **0.2** (branch `0.2`; master as it stood is tagged
`0.1-alpha`). Detail stays in the linked docs. This page holds the status,
the order and the open questions, and no other page repeats them.

To update: when a step lands, change its row here and in the replan's
status line. When a decision is taken, move it to "Settled" with the date.
Task branches start from `0.2` and merge back into `0.2`.

## Plans

| Plan | Status | In one line | Doc |
|---|---|---|---|
| Replan: adaptive samples, human scale first | accepted (the queue) | Layer 0: an adaptive cube-sphere quadtree with shell columns and crust particles (big bang, old saves dropped). Layer 1: human scale and retiring the focus patch. Layers 2–5 (bands outward, game, life, graphics) are provisional. Smooth pacing and the Rust / data / Luau split apply at every step. | [replan-human-scale.md](replan-human-scale.md) |
| Growth directions | ideas | The owner's notes (2026-12-11) sorted and filled out: life with stakes (orders, realms, pyramids), energy-priced and roguelike actions, events, map modes, look. Feeds layers 1–5. | [growth-directions.md](growth-directions.md) |
| Previous plans | deprecated, for review | Every plan from 0.1, with the previous roadmap (packages, open decisions, settled list). Reviewed after layers 0–1; valid items are pulled into the queue as they fit. | [deprecated/](deprecated/roadmap-2026-12-06.md) |

## Work order (from 2026-12-11)

Detail, reasoning and the per-step checklist (maintenance, code
organization, Rust / data / Luau split) are in
[replan-human-scale.md](replan-human-scale.md).

Valid, current items from the previous queue are pulled in where they
fit (owner, 2026-12-11). The rest wait for the review.

| Step | What | Pulls in from the previous queue | Status |
|---|---|---|---|
| **0a** | Baseline fixture on today's master: `compare` statistics on three seeds, step time, frame bench | frame bench views, `perf-baseline`, `tests/earth_baseline.rs` (S1) | done (f0c666c–3179ea7; fixture in `crates/sim/tests/fixtures/`, harness `cargo ex baseline`, [worklog](../worklogs/2026-12-11-baseline.md)) |
| **0b** | `sim-space` crate: adaptive cube-sphere quadtree (Morton keys shared with LoD tiles), shell columns, crust particles, sampling, one declaration per field, tendencies and a staggered scheduler (smooth pacing); runtime data loading (`PLANETSIM_DATA`), a published build and a headless checker, so build-free agents can run against a previous build | crate split (U3), `In<U>` units on every new field (DESIGN 17a), one source of truth (DESIGN 22) for field lists | done (merged 6cad6a2; [sim-space.md](sim-space.md) §15 status, §16 inspector: key B, Shift+B with LoD tiles; isotropy jitter 0.75; 13 decisions in the [worklog](../worklogs/2026-12-11-sim-space-impl.md)); published build and headless checker moved to 0c P1 |
| **0c** | Big-bang port on one branch: tectonics to particles, all sim modules and app readers to `sim-space`, each written as solve → tendency, plates as continuous rotation; delete the icosphere and rest-frame maps | thermostat audit (DESIGN 7a) as modules are rewritten; tectonic landforms B/C and collapse kept; forecast branches (DESIGN 15, F1–F3) and routing (DESIGN 16) ported; companion and audio readers | plan done ([port-plan-0c.md](port-plan-0c.md), merged d9c862f; 17 decisions for review, owner's eye on 1–3 leaf/climate/life levels and 9 Earth-like ocean ages); pre-tasks P1–P3 done (merged 84295cd: sim-space gaps G1–G5, G7–G10; knob defaults in TOML; `coasts.toml`; headless checker `planetsim-check` and published builds `scripts/published.ps1`; 14 decisions in the [worklog](../worklogs/2026-12-12-port-pre.md)); branch `port-0c` in progress (build slot). Requests folded in: microclimate (`core:precipitation_phase`, 2 m / 10 m heights), pace ([pace-spec.md](pace-spec.md) §8: `numerics.step_yr` knob, presentation kind per field, timestamped discrete changes, plate rotations per frame, Luau writes as tendencies), then branch `port-0c` |
| **0d** | Adaptive stored refinement, tuned to the baseline; determinism and cross-platform hash; pulse test and tick cost spread | climate cadence (T2, T4) and gyre cadence calibrated once here; T11 made moot; cross-platform check (DESIGN 17); Level 7 question answered by refinement | planned ([port-plan-0d0e.md](port-plan-0d0e.md)) |
| **0e** | Shell layers: rock columns (with 0c), ocean, air | tier 1 geology record (S6) on the particle columns; data table H as the column generator; rock erodibility and albedo (rock to ground 6) | planned ([port-plan-0d0e.md](port-plan-0d0e.md)) |
| **1** | Human scale: band 0 spec and scenes, viewed refinement to ~1 m, microclimate, placeholder life by role, marks (craters first), band 0 bench and planet-size cap, retire the focus patch, interpolation one tick behind with eased discrete changes and a pace controller | display delay and ease (T6, T8), `smooth.rs` cut to a fallback; impacts plan steps 1 and 5 (`CRATER_RATIO`, craters that stay); rock to ground chain re-pointed to samples; close-up look goals; G3's close-up shader budget as the band 0 budget; G0's generated shader constants for the Rust twins; vegetation B as role placeholders; camera keys and feel (DESIGN 25) | band 0 spec done ([band0-spec.md](band0-spec.md), 35aa901; 21 decisions for review); band 1 spec done ([band1-spec.md](band1-spec.md), merged a0d2b36; 22 decisions for review, 12 proposed band 0 changes in its §7, taken as defaults); marks spec done ([marks-spec.md](marks-spec.md), merged d9cfaef; 22 decisions for review, build steps M1–M6; M2 restores `[process.marks]` in `schedule.toml`); microclimate spec done ([microclimate-spec.md](microclimate-spec.md), merged f2a4d66; 20 decisions, 5 open questions; band 1 §7 changes applied to band 0; asks 0c for `core:precipitation_phase` and 2 m / 10 m field heights, 0e for near-surface stability); pace spec done ([pace-spec.md](pace-spec.md), merged 56ae22e; 25 decisions, 6 open questions; 0d enforces its sim-side pulse test); life roles spec done ([life-roles-spec.md](life-roles-spec.md), merged bce410d; 24 decisions, 7 open questions; asks 0c for region views with stable keys, per-region lineage stats with stable order ids, `order_appear`/`order_vanish` changes, `core:life_cover` constants as knobs); build plan done ([layer1-plan.md](layer1-plan.md), merged 363820e; 9 steps K1–K9, 18–21 build sessions, one table of the 40 requests on 0c/0d/0e; 19 decisions; open: patch off at step 2 before gullies return, band 1 first pass vs all 18 features, Earth radius as starting cap); implementation open, after 0c |
| **Mod perms** | Mod permissions pass: which core fields and rows mods may write, `write_policy` default, grants (owner: after the sim core works) | data-schemas decision 9 | after 0d |
| **Review** | Re-evaluate the rest of the previous queue in the new context; rewrite layers 2–5 | everything not pulled in | after 1 |
| 2–5 | Bands outward, game, life, graphics (provisional) | see the replan's layer lists | provisional |
| Parallel | U1 (UI style, in progress); Early Earth phases 0–4 and 6 as box models (S2/S3, grid-independent); life measurements; owner actions B1–B6 | U1, S2/S3 box-model parts | as available |

## Open questions for the owner

- **Stored depth: equal cells or equally interesting cells?** (band 0
  [§7 question 1](band0-spec.md#7-open-questions); owner, 2026-12-12,
  unsure.) Uniform stored depth everywhere, or refinement where the
  world is interesting (relief, coasts, rivers, plate boundaries) so
  each leaf carries about the same amount of change. *Default until 0d:*
  adaptive (equally interesting), as `refinement.toml` drafts, with the
  plate decisions on the fixed crust grid either way. 0d runs both on
  the baseline worlds (fixture statistics, step time, pulse test, band 0
  bench) and reports which to keep; a uniform depth is one setting in
  `refinement.toml`.
- Growth directions Q1–11, the replan questions, band 0 §7 and the
  decision lists: defaults accepted (owner, 2026-12-12). Pacing in time
  at band 0 and sound are deferred to later.
- Decisions from 0.1 still awaiting review are listed in the
  [previous roadmap](deprecated/roadmap-2026-12-06.md#open-questions-and-decisions-for-the-owner).

## Owner actions

Outward-facing, so agents don't do them:
- **B1. Pushing**: sessions commit locally, and the owner decides when to push.
- **B2. The agent signing key on GitHub**: until it is added, pushed
  commits show as Unverified.
- **B3. Remote builds on the Linux box**: proposed, not built. *Default:*
  not built. [crate-split](deprecated/crate-split-plan.md#open)
- **B4. The Linux half of the cross-platform check** for fb8456d onward:
  waiting for the 1Password SSH agent. *To close:* `pwsh
  scripts/crossplatform.ps1`. [perf-baseline](perf-baseline.md)
- **B5. Pre-push cross-platform hook** *(unattended)*: shipped, not
  turned on. *Turn on:* `git config core.hooksPath scripts/hooks`.
- **B6. The `iridium-units` parser bugs**: report upstream (owner: later).
  [units status](units-as-types-status.md#left-to-do)

## Settled

- 2026-12-12: defaults accepted on all open questions and decision lists
  (growth Q1–11 leanings, replan shell counts 24/4/4, stored depth
  10–14 tuned in 0d, band 0 §6–7, sim-space, data schemas, baseline).
  Band 0 pace and sound wait for later.

- 2026-12-12: the 0c port plan's decisions are accepted as proposed,
  including level 7 leaves with climate at cube level 5 and life regions
  at level 4 (decisions 1–3), and Earth-like ocean ages (decision 9: the
  old-margin subduction backstop goes in if the oldest floor stays above
  300 Myr; the fixture's max-age entry becomes a bound near 280 Myr).
  Agents work overnight unattended: sensible defaults, documented, and
  continue past unknowns.

- 2026-12-11: the replan is the roadmap. Old saves need not load, and the
  migration may be a big bang. Shells, not a volume. Crust particles now,
  SPH later. Smooth pacing is a goal at every step. Valid items from the
  old queue may be pulled in. Branch `0.2`, with master tagged `0.1-alpha`.
- 2026-12-11: the game must be moddable without recompilation. Fields
  Rust needs are declared in Rust; fields only Luau uses are declared in
  TOML. Mods (data and rules) load in release builds too. Every id that
  data or Luau touches is namespaced (`core:`, `<mod>:`), with explicit
  patches for overrides and per-mod Luau environments.
- 2026-12-11: no core Rust field is writable by mods for now. A mod
  permissions pass follows once the sim core works.
- Earlier settled decisions: see the
  [previous roadmap](deprecated/roadmap-2026-12-06.md#settled-kept-for-reference).
