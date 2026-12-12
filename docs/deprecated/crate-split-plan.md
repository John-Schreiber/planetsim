# Crate split and build times

> **Now (2026-12-06, `arch-cleanup`):** Partly done: the cache decisions and the first two crate splits (`crates/sim-lore`, 5.6k lines; `crates/sim-core`, 1.9k lines after breaking `climate` ↔ `units`) are built. Later splits (`sim-life`, `sim-surface`, `sim-physics`), 256 codegen units and remote builds remain open. See the [roadmap](../roadmap.md) for order and open decisions.

Decisions from 2026-12-04 on build times, caching and remote builds, and
the standing plan to split the workspace into more crates.

## Decisions

- **Split into crates regularly, when a good interface is ready.** Not one
  big move. The goals are maintainability first (a crate boundary makes an
  interface explicit and stops new tangles), then build times (cargo
  rebuilds a crate and everything above it, never the crates below). See
  [When to split](#when-to-split).
- **sccache grows with the D: drive.** `scripts/grow-build-drive.ps1` now
  raises sccache's limit to 30% of the new drive size, or to `-CacheGB`.
- **No network cache.** sccache entries only match builds for the same
  target, so a cache on the Linux box can't serve Windows builds, and a cache
  over the network is slower than the local Dev Drive. One build folder shared by
  all worktrees is out too: cargo locks it, so builds would run one at a
  time, and branches would overwrite each other's incremental state.
- **The Bevy DLL is shared by seeding.** sccache can't cache `bevy_dylib`,
  but every worktree builds it with the same hash while the dependency
  graph is the same, so `scripts/new-worktree.ps1` block-clones it from
  another worktree. A dependency change that touches Bevy's graph rebuilds
  it once per worktree. Example: `mlua`'s `serialize` feature (Luau, in
  `rules`) turned on `erased-serde`'s `default` feature, which changed
  `bevy_reflect` and everything above it. That is a one-time cost now that
  master has `mlua`; no fix needed.
- **`cargo lint` keeps its own metadata-only copy of Bevy.** Clippy builds
  `.rmeta` files only; expected, never produces the DLL.

## Open

- **Codegen units for workspace crates.** `fast` sets `codegen-units = 16`.
  Incremental builds recompile per codegen unit, so few units means each
  edit recompiles a large share of the crate. 256 units for `sim`, `rules`
  and `app` only (Bevy unchanged) cut rebuilds by 40–45% (table below).
  Not adopted: its effect on simulation speed isn't measured yet. To adopt,
  add to `Cargo.toml`, then compare the `life` example's speed and output
  with and without:

      [profile.fast.package.sim]
      codegen-units = 256
      [profile.fast.package.app]
      codegen-units = 256
      [profile.fast.package.rules]
      codegen-units = 256

- **Remote builds on the Linux box** (`debian.schreiberia.org`: 12 cores,
  15 GB RAM, Docker; reach it with Windows OpenSSH, which uses the
  1Password key). Proposed, not built: send platform-neutral jobs (`ftest`,
  `ex`, `check -p sim`, `lint`) there when both local build slots are busy,
  in a Docker image with the pinned toolchain and Bevy's Linux build
  packages. Sync each worktree by changed files only, so timestamps stay
  and builds stay incremental. App builds stay local: they are Windows
  binaries that need Bevy's DLL.
- **rust-analyzer's `debug` folder** (about 2 GB per worktree) could go if
  rust-analyzer checked with the `fast` profile.

## Measurements

2026-12-04, master 37dda5d, Ryzen 7 5700X3D, `fast` profile, rebuild after a
one-line edit, through the build queue:

| Edit in | 16 units: `sim` + `app` | total | 256 units: `sim` + `app` | total |
|---|---|---|---|---|
| `sim/fieldguide.rs` (leaf) | 17.8 + 12.2 s | 32 s | 9.6 + 7.4 s | 19 s |
| `sim/units` (core) | 11.6 + 3.4 s | 17 s | 5.0 + 3.5 s | 10 s |
| `sim/climate.rs` | — | — | 13.2 + 3.5 s | 19 s |
| `app/main.rs` | 6.9 s | 9 s | 3.8 s | 5.7 s |

`sim` is about 28k lines in one crate, `app` 12k, `rules` 0.4k. A leaf edit
in `sim` still recompiles much of it; a split moves that cost into a
small crate.

## When to split

Split when a piece of work touches an area that is close to
self-contained, or makes it so. Good signs:

- The modules form a layer: nothing below them uses them (graph below), or
  the few uses can be turned around with a trait, a callback, or data
  passed in.
- They change often for their own reasons (wording, presentation, one
  physical process) while what they depend on changes rarely.
- The split doesn't need `pub` on internals that were private. If it does,
  the interface isn't ready; fix that first.

Don't:

- break a cycle by moving half of it; untangle it first;
- put hot inner loops behind a crate boundary without measuring (`#[inline]`
  or generics keep them fast; check `life` and `bench` in release);
- change simulation results: `cargo ftest --test determinism` must pass
  unchanged.

Each split is its own commit: move code, fix paths, nothing else.

## The `sim` module graph (master 37dda5d)

Foundation, used almost everywhere, changes rarely: `dmath`, `mesh`, `rng`,
`noise`, `palette`.

Cycles that block a clean layering:

- `evolution` ↔ `names` ↔ `traits` (with `milestones`, `biospheres`)
- ~~`climate` ↔ `units`~~ *(broken on `arch-cleanup`: `SECONDS_PER_YEAR` moved to `units`)*
- `world` → `ground` → `patch` → `world`, with `landforms` in the loop

Leaves (nothing else in `sim` uses them): `snapshot`, `bench`. (`fieldguide`,
`encyclopedia`, `look`, `stand`, `chronicle`, `plate`, `forecast` moved into
`crates/sim-lore` on `arch-cleanup`.)

## Candidate splits, in rough order

1. **`sim-lore`** *(done on `arch-cleanup`)*: `fieldguide`, `encyclopedia`,
   `look`, `stand`, `chronicle`, `plate`, `forecast` (~5.6k lines, ~18% of
   `sim`), exposed via extension traits (`sim_lore::prelude::*`).
2. **`sim-core`** *(done on `arch-cleanup`)*: `dmath`, `mesh`, `rng`,
   `noise`, `palette`, and `units` (~1.9k lines, re-exported by `sim`).
   Foundation is now explicit with its own `clippy.toml` determinism guards.
3. **Life** (`evolution`, `traits`, `names`, `milestones`, `biospheres`,
   `game`), after the `evolution`/`names`/`traits` cycle becomes one-way.
4. **Surface** (`patch`, `ground`, `landforms`), after `patch` stops
   reaching into `world` (take the fields it needs as a view).
5. **Physics** (`climate`, `gyre`, `climate_grid`, `geochem`, `erosion`,
   `tectonics`, `coast`, `impacts`): last; hot loops, measure each step.

`app` can split the same way later (UI panels, rendering, input) once its
plugins have clean boundaries.
