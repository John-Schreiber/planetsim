# 2026-12-11 data-schemas

Branch `data-schemas` from `0.2` (fast-forwarded once at the start to
e2b8c2f to pick up the coordinator's public/private visibility rule).
Worktree `.claude/worktrees/data-schemas`. Build-free: no cargo command
was run. `scripts/docs.ps1 -NoApi` builds, and the cross-page anchors
resolve.

## What was done

- Read the replan ("At every step", "Build-free work"), `sim-space.md`
  (§4 fields, namespaced ids and the permission model with visibility,
  §7 schedule, §8 loader, §13 migration list), `band0-spec.md` (merged
  inputs, §5, decisions 18–21), growth §1f, §1h and §8, the existing data
  files, `crates/rules/src` and `rules/*.luau`, and the code behind the
  tables (`coast.rs` scores, `landforms.rs` karst style, `geology.rs`
  `Rock`, `traits::Mask`, milestone storage, knob build script).
- Wrote `docs/data-schemas.md` (under "Plans" after band0-spec): the mod
  format, schemas included from the drafted files' headers (mdBook
  anchors, so there is one copy), the migration table with findings, the
  Luau type sketch and today's rules mapped onto it, the checker spec, 22
  decisions, and a wiring order for the build session.
- Drafted core tables, each with its schema in the header, Earth values
  with sources, and `TUNE` marks: `crates/sim/data/` `fields`,
  `schedule`, `refinement`, `bands`, `marks`, `realms`, `tiers`, `roles`,
  `looks`, `materials`, `patterns`, `coasts`, `karst`, `weather`,
  `mod_policy`; `crates/sim-space/data/shells.toml`.
- The example mod `mods/example/` (lantern caves): a public read-only
  and a private data field, a realm, a role, a look binding, data knobs,
  a Luau cadence, an event, two patches and `rules/spores.luau`; plus
  `mods/mods.toml` with it off. It is the checker's first fixture.
- Updated sim-space §8's table to point at the drafted files (shells
  split from `space.toml`; `refinement.toml` owns the stored depth).

## Measured

Nothing (build-free). All TOML files parse (Python `tomllib`).

## Findings (also in the doc, §3)

1. `traits::Mask` is a `u128`; core has ~90 trait rows plus world-made
   ones, so mods adding traits will overflow it. Needs a growable or
   table-sized bitset.
2. Milestones are saved by position (`Reached::milestone: u16`) and
   traits as a mask by position. Both must save ids for mods to come and
   go.
3. Knob rows have no default: defaults are Rust `Default` impls, so no
   build-free retuning of defaults. Add a `default` column.
4. `rules/credits.luau`'s `bonuses` is a hand-keyed second list of
   milestone keys; it belongs in `milestones.toml` (hand-synced copy, per
   CLAUDE.md: noted for the owner).
5. `rules/bodies.luau`'s `body_tables` is data; candidate for
   `bodies.toml`.
6. `palette.toml`'s `[[coast]]` colours are matched to `CoastType` by
   position (hand-synced pair); `coasts.toml` keys them by id.

## Open

- Nothing is wired. The build session's order is in the doc, §7.
- `coasts.toml` must be checked bit for bit against `coast.rs`'s scores
  before the old code goes.
- Field id naming (`regolith` vs `regolith_m`, `ice` vs `ice_m`) is
  inconsistent in band0-spec; picked at declaration (decision 8).
- The 14 `rocks.toml` rows move into `materials.toml` at wiring; they
  were deliberately not copied.
- growth §8's band table and band0-spec §4.3 should include `bands.toml`
  once it is wired, instead of their own tables.

## Decisions for review

The full list with reversals is in `docs/data-schemas.md` §6. In short:

1. `core` is a mod with the same loader and gate, loaded first.
2. Load order is the player's explicit list in `mods.toml`, checked, not
   auto-sorted.
3. Ids are lowercase snake_case everywhere (`cap_limestone`,
   `fresh_basalt`, not band0-spec's `FreshBasalt`).
4. No bare-name fallback from a mod to `core`.
5. Handles are interned in load order (core first, file order), not
   sorted by `ns:name` as sim-space §4 said, so core handles never move
   when a mod is added.
6. `remove` on order-sensitive tables is a tombstone.
7. `mod_writable` is spelled `writable` for every kind of id.
8. Field ids carry no unit suffix; the build session picks per field.
9. No Rust field is mod-writable yet; candidates `soil_fertility`,
   `dust_deposition`, `regolith` for the owner to pick.
10. The band 0 mosaic hold is a rule (`hold_factor × blend_s`), not a
    fixed pace number.
11. Marks with relief fade by erosion; burns by plant cover.
12. Realm bounds are AND-ed ranges in TOML; Luau for anything more.
13. One `materials.toml` for rocks, sediments and surfaces.
14. Coast types as products of Rust-computed factors.
15. `schedule.toml` and `refinement.toml` in `crates/sim/data/`;
    refinement owns the stored depth.
16. Band 0 tables in `crates/sim/data/` until `sim-detail` exists.
17. Mods may add only `runs = "luau"` cadences to the schedule.
18. Event kinds are rows (`events.toml`), public by default.
19. Luau writes queue to the end of the tick in a fixed order; hook
    budgets count instructions, not time.
20. `fields:set` only on data fields; Rust fields take `add`/`rate`.
21. Themes become rows so mods can add one; layout stays the player's.
22. `mod_policy.toml` is the player's, not patchable by mods, and holds
    the per-table patch flags.
