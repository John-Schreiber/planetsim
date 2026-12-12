# Worklog 2026-12-12: life-roles-spec

Branch `life-roles-spec`, from `0.2` f421bd3. Build-free task: the spec
for layer 1's placeholder life by role (vegetation B as role
placeholders). No cargo, builds, tests or app runs; port-0c holds the
build slot.

## Done

- `docs/life-roles-spec.md`: the spec. What the sim gives per order and
  region (`LifeSource`, `OrderLook`, `OrderRegionStats`) and layer 1's
  adapter over today's lineages; keyed species pools and per-cell draws
  (≤ 3 per order per 1 km cell); placeholder figures from thirteen Rust
  building blocks; placement on spacing-tied grids with cover conserved
  and µ life responses; motion on the view clock, herds as day-epoch
  snapshots, life eases; the layer 4 swap (`BodyProvider`, `BodyMesh`,
  a swap test); budgets; the Rust / TOML / Luau split and mods; requests;
  24 decisions, 7 open questions, 7 hand-synced copies. Listed in
  `docs/SUMMARY.md` under Plans after the pace spec.
- `crates/sim/data/roles.toml` (DRAFT, read by no code): `[draw]`,
  `[motion.*]`, seventeen `[[figure]]` rows with parts, two `[[budget]]`
  rows, schema anchors; the shaper role gains a sessile-heterotroph term.
- `crates/sim/data/materials.toml`: a `bio_crust` surface row (DRAFT).
- `mods/example/data/roles.toml`: the `lantern_cluster` figure for the
  mod's `glower` role, using a mod input `order:lantern_scale`.
- Anchors only (no value changes): `microclimate.toml` `life_response`,
  `detail.toml` `stand` and `movers`, `pace.toml` `life_eases`, so the
  spec includes them instead of copying.
- `docs/data-schemas.md`: §2.9 and the two tables point at the figure
  tables.

Read: CLAUDE.md, write-docs skill, roadmap, replan (layers 1 and 4, the
split), growth §1 and §8, band 0 and band 1 specs (life, placement,
budgets, split, decisions), microclimate §1.3, §10 and `[[life_response]]`,
pace §1, §3 and `pace.toml` eases, marks spec (structure), data schemas
(mod format, tables, example mod), port plan §2.3 and §3.9, the
deprecated procedural vegetation and 3D organisms plans, `roles.toml`,
`realms.toml`, `tiers.toml`, `looks.toml`, `bands.toml`, `detail.toml`,
`habitus.toml`, `bodies.toml`, `traits.toml` (slugs), `materials.toml`,
the example mod's data.

## Checks

- `pwsh -File scripts/docs.ps1 -NoApi`: clean; every include renders,
  no anchor lines leak into the new page.
- Every TOML file under `crates/sim/data`, `crates/sim/data/knobs`,
  `mods/example/data` and `app/assets` parses with Python's `tomllib`
  (51 files).
- A throwaway Python check over `roles.toml` and the example mod: every
  trait, realm, material, role, budget class, block, input and `on`
  reference resolves; budget shares sum to 1 per band.

## Decisions for review

All 24 are in [life-roles-spec §9](../docs/life-roles-spec.md#9-decisions-for-review)
with how to reverse each. The ones most worth the owner's eye:

1. **Layer 1 draws species from order statistics, not from today's
   lineages** (decision 2). Lineages only feed means, spreads and
   richness. *Reverse:* draw each order's top lineages directly.
2. **Sessile heterotrophs become shapers** (decision 6): with the old
   rows a sessile filter feeder held no role at all. *Reverse:* a fourth
   core role.
3. **Herds are day-epoch snapshots** with members walking in place
   (decision 8); no herd state. *Reverse:* herd positions as marks for
   adopted orders.
4. **Far cover comes from the figures, not `core:life_cover`**
   (decision 13), so bands 1–2 meet without a step; a check compares the
   two. *Reverse:* show `core:life_cover` far out.
5. **Budgets as class shares of `bands.toml`'s `organisms`**, with life's
   GPU time (3.5 ms band 0, 0.6 ms band 1) owned by `roles.toml`
   (decision 12).
6. **Feathers apart from flight** (decision 15): plumage adds plumes,
   crests and tail fans on any figure; vanes only with flight.
7. **Figures live in `roles.toml`** (decision 1) rather than `looks.toml`,
   which holds ground-bake bindings.

## Open

- The seven open questions in [§10](../docs/life-roles-spec.md#10-open-questions):
  climbers, the weirdness check, the per-cell species cap for rich
  stands, notable species, underwater band 0, sound, swarm hosts.
- Hand-synced copies listed in [§11](../docs/life-roles-spec.md#11-hand-synced-copies-found),
  not fixed here (other specs' prose tables; `pace.toml`'s `min_ticks`
  copy of the life cadence; `bodies.toml`'s frame list): band 0 §4.1 and
  band 1 §5.1 life ms, band 1 §5.2's 64-species cap, two `layer`
  vocabularies, band 0 §2.5's region size.
- The roadmap's layer 1 row is left to the merging session.
