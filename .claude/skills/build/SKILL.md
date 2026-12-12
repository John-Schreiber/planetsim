---
name: build
description: How to build, run, test and lint planetsim, and which profile to use. Read before running any cargo build, run, test, check or clippy command in this repo, and before launching the app or a sim example. Release builds take minutes here; the fast profile takes seconds.
---

# Building planetsim

The default is the `fast` profile, through the aliases in `.cargo/config.toml`.
Use `--release` only when the result depends on release-only behaviour
(list below). Release builds of the app take 5–6 minutes; the same rebuild
takes 10–30 s with `fast`.

## The build queue

Builds from several sessions and worktrees used to run at once (six cargo
processes on 8 cores) and all crawled. Run cargo through the queue, which
lets `PLANETSIM_BUILD_SLOTS` builds (default 2) run machine-wide and makes
the rest wait:

    pwsh -File scripts/cargo-queue.ps1 -Brief fast-build
    pwsh -File scripts/cargo-queue.ps1 -Brief lint
    pwsh -File scripts/cargo-queue.ps1 ftest --test determinism

Everything after `-Brief` goes to cargo. `-Brief` prints only errors and
warnings (with their locations) and the result line, and keeps cargo's exit
code. Use it instead of piping cargo into `grep -E "^(error|warning"`.
Without `-Brief` the output is cargo's own. Call it with `pwsh -File` (from
bash or PowerShell); `& scripts/cargo-queue.ps1` inside PowerShell drops a
bare `--`. A killed build frees its slot. Editor checks (rust-analyzer)
aren't queued.

`pwsh -File scripts/cargo-queue.ps1 -Status` shows the hold (below), how
many slots are busy, and the jobs waiting or running.

When invoking the queue inside a worktree from the main repo root, prefer
`-WorkingDirectory` instead of chaining `Set-Location; ...` so the command
stays single-binary and prefix-matchable:

    pwsh -WorkingDirectory .claude/worktrees/<name> -File scripts/cargo-queue.ps1 -Brief fast-build

### Holding the queue for performance numbers

When you measure performance, hold the queue so no other session's build
runs during the measurement and skews it:

    pwsh -File scripts/cargo-queue.ps1 -Hold <label> [-Timeout <min>] -- <command> [args...]

It waits for the builds already running to finish, keeps every slot while
`<command>` runs, and always lets go afterwards, also on an error or Ctrl+C.
Queued jobs wait meanwhile, with one line saying who holds the queue and
since when. A hold whose process died, or held longer than `-Timeout`
minutes (`PLANETSIM_HOLD_MINUTES`, default 30), is stale: the queue moves on
without it, so a crashed bench can't wedge it.

- **Hold** only around measurements where machine load matters: frame
  timings, sim step timings, release perf runs. `scripts/bench-frame.ps1`
  takes the hold itself, for its measuring part only.
- **Build first, without a hold**, then hold only the run:
  `pwsh -File scripts/cargo-queue.ps1 -Brief build --release -p sim --example bench`,
  then `pwsh -File scripts/cargo-queue.ps1 -Hold sim-bench -- cargo run --release -p sim --example bench`.
- **Never hold** for tests, checks, lint or builds. Those queue as usual
  and simply wait while a hold is active.
- In a PowerShell script, dot-source `scripts/queue-hold.ps1` and wrap the
  measuring in `$h = Enter-QueueHold -Label <label>` /
  `finally { Exit-QueueHold $h }`, as `bench-frame.ps1` does.

## Day-to-day commands

Run each of these through the queue: `pwsh -File scripts/cargo-queue.ps1 [-Brief] <args after cargo>`.

| Task | Command |
|------|---------|
| Run the app | `cargo fast` / `cargo fast -- 7 42` |
| Build the app only | `cargo fast-build` |
| Run a sim example | `cargo ex life -- 6 1 500` |
| Sim tests | `cargo ftest` (filter: `cargo ftest -- name`) |
| All non-app workspace tests | `cargo ftest-all` (`sim-core`, `sim-space`, `sim`, `sim-lore`, `rules`, `companion`, `checker`) |
| One test file | `cargo ftest --test determinism` |
| Single crate tests | `cargo test --profile fast -p <sim-core\|sim-space\|sim-lore\|rules\|companion>` |
| Lint (all crates) | `cargo lint` |
| App tests (shader/WESL/UI/parity) | `cargo test --profile fast -p app --features dev` |
| Check scenarios load | `cargo ex scenario -- check scenarios/*` |
| Type-check only | `cargo check -p sim` (fastest feedback; no codegen) |
| API docs (rustdoc) | `cargo docs` (output `target/doc`) |

**Name test runs.** When you open the app window for testing, set
`PLANETSIM_RUN` to your session and what you're testing, for example
`$env:PLANETSIM_RUN = "6e scenario-menu save test"`. The title then reads
"planetsim — 6e scenario-menu save test", so the owner can tell windows
apart. Without it, a fast (dev) build shows its checkout folder, such as
"planetsim — scenario-menu (dev)". The play build has no run name.

`fast` is optimised (opt-level 3) like release, so simulation speed and
frame rates are close to release. It drops LTO and the single codegen
unit, keeps incremental builds, and links Bevy as a DLL (`--features dev`).

Measured on this machine (Ryzen 7 5700X3D), rebuild after editing one file:

| | fast | release |
|---|---|---|
| app, edit in `app/` | ~10 s | ~310 s |
| app, edit in `sim/` | ~30 s | ~390 s |
| `life` example, edit in `sim/` | ~13 s | ~45 s |
| sim tests, edit in `sim/` | ~20 s | ~72 s |

## Published builds (build-free sessions)

A session without the build slot runs a build another session published:
`pwsh -File scripts/published.ps1 -Run planetsim-check -- --run 20` checks
the current worktree's data, rules and mods with the newest published
build (exit 0 clean, 1 errors, 2 needs Rust), and `-Run app -- 5 1` starts
that build's app against the worktree (set `PLANETSIM_RUN`). `-List` shows
what is published. The build slot publishes with
`pwsh -File scripts/published.ps1 -Publish` (fast builds through the
queue, copied to the main checkout's `target/published/<commit>/`).
Examples in a published build read their compiled-in data; the app and the
checker read the worktree's. Never start a published `app.exe` directly.

## Documentation

The book (mdBook) is `README.md`, `DESIGN.md`, `CHANGELOG.md` and
`docs/*.md`, listed in `docs/SUMMARY.md`. `pwsh -File scripts/docs.ps1`
builds it and the rustdoc API reference (`cargo docs`, through the queue)
into one site at `target/book/index.html`. `-NoApi` skips rustdoc, `-Serve`
live-reloads while you write, `-Open` opens the result. A new page in `docs/`
must be added to `SUMMARY.md`; the script fails otherwise. The root files
appear in the book through one-line `{{#include}}` wrappers in `docs/`, so
edit the root file, not the wrapper. Needs `mdbook`
(`cargo install mdbook --locked`).

## When release is the right choice

Use `--release` only for:

- **Numbers you will report or compare as performance**: benchmarks
  (`--example bench`), frame timings, "is this fast enough". LTO and one
  codegen unit change speed by a few to tens of percent.
- **Determinism across machines or builds**: `scripts/crossplatform.ps1`,
  `scripts/linux-check.sh`, and any replay or save compared with another
  build. Replays are only promised exact on the same build.
- **Something the owner will play or keep**: a shipped exe, or a build they
  run outside cargo. `target/fast/app.exe` needs Bevy's DLLs and only starts
  through `cargo fast`.

For the owner's "does it look and feel right" checks, `cargo fast` is fine
unless they are judging smoothness or frame pacing. The motion-feel work
measures frame times, so use release for those measurements.

If you are unsure, use `fast`. Never switch to release "to be safe".

When you ask the owner to try a change, give them the exact command for the
build you made (normally `cargo fast -- …`). An older `target/release/app.exe`
would show them stale code.

## Play builds and scenarios

`pwsh -File scripts/play.ps1 [-Run]` makes a release build to keep in
`play/`. First it runs `scripts/scenarios.ps1`, which rebuilds the generated
scenarios (`earth-today`, `earth-today-bare`, `earth-primordial`) when one
fails `scenario check` (no longer loads the way the app reads it) or its
generator changed (hash of `earth_import.rs`, `raster.rs` and its recipe,
stored in `<dir>/.stamp`). Source data is downloaded into `data/` the first
time it is needed. `scenarios.ps1 -CheckOnly` reports what is stale without
changing anything; `-Force` rebuilds all. A new generated scenario needs a
recipe line in `scenarios.ps1`.

After the exe is copied, `play.ps1` runs `scripts/docs.ps1` and puts the book
and API reference in `play/docs/index.html`, so the docs match the newest
play build. `-SkipDocs` leaves `play/docs` as it was; a docs failure only
warns.

## Rules that keep builds fast

- **Always use the aliases.** `cargo run -p app` without `--features dev`, or
  in another profile, builds a second full copy of Bevy (minutes, gigabytes).
  `fast` and `dev` share nothing with `release`.
- **Don't mix features between invocations** of the same profile. Toggling
  `--features dev` rebuilds Bevy.
- **Run tests in one profile.** `cargo test -p sim` (dev) and `cargo ftest`
  each keep their own build; pick `ftest`. The dev profile is opt-level 1, so
  the heavy tests run slower in it.
- **`cargo test` also compiles every example.** Run a single test target with
  `cargo ftest --test <name>` or `cargo ftest --lib` when that is all you need.
- **`predictable_plates` takes about a minute** and gates itself: it runs in
  release builds, or when a plate file (list in the test) differs from HEAD,
  or with `PLANETSIM_PLATES=1`; otherwise it prints "skipped" and passes.
  If you change how the surface feeds into plate decisions in a file not on
  that list, add the file to the list or force the test with the variable.
- **One build at a time.** Cargo locks the target folder; a second command
  waits ("Blocking waiting for file lock"). Don't start a build while another
  is running in this checkout; wait for it.
- **Where builds live (owner's Windows machine, user-level
  `~/.cargo/config.toml`).** Intermediate files go to the D: Dev Drive under
  `D:\cargo-build\<hash of workspace path>`, one folder per worktree;
  `target/` keeps only final binaries. sccache (cache `D:\sccache`, 15 GiB)
  shares compiled dependencies between worktrees. Check with
  `sccache --show-stats`. Workspace crates are incremental and always compile
  locally. **A new worktree's first `fast` build is still slow** (minutes,
  not seconds), for two reasons:
  - The cache is per profile and per feature set. Entries from `release` or
    `dev` builds don't help `fast`; only an earlier `fast` build in some
    worktree fills it.
  - sccache can't cache some crate types: `dylib` (so `bevy_dylib`, which
    links all of Bevy into one DLL, rebuilds every time), `proc-macro` and
    `bin`. The stats list these under "Non-cacheable reasons".
  **Fix: seed the new worktree's build folder.** Dependencies build with the
  same hashes in every worktree, so a copy of another worktree's `fast`
  folder is already up to date for them:
  `scripts/new-worktree.ps1 <path> -Branch <new>` (or `-Checkout <existing>`,
  or just `<path>` for a worktree that already exists, such as one made by
  the worktree tool). It block-clones the newest `fast` folder (seconds,
  ~0.1 GB of real disk), after which only `sim`, `rules` and `app` compile.
  Measured 2026-12-03: first `cargo fast-build` 62 s seeded vs 8 m 33 s
  unseeded. Add `-Build` to run and time that build. D: is 150 GB: when you remove a worktree, delete its
  `D:\cargo-build` folder too (`scripts/cache-check.ps1` shows which folder
  belongs to which worktree and marks orphaned ones).
- **Growing D:.** D: is `C:\Users\bzbb4\rusty.vhdx`, a ReFS Dev Drive
  (150 GB as of 2026-12-05). The owner grows it from an administrator
  PowerShell with `pwsh -File scripts/grow-build-drive.ps1 -SizeGB <n>` while
  no build is running. Agents can't do this; suggest it when pruning keeps
  coming up.
- **Out of disk space.** If a build fails with "There is not enough space
  on the disk. (os error 112)", D: is full. Run
  `pwsh scripts/cache-check.ps1 -Prune`: it deletes orphaned and least
  recently used build folders (never ones written in the last 6 h, never
  sccache's cache) until D: has 20 GB free. Run it without `-Prune` to see
  the folders, or with `-WhatIf` to preview. Ask the owner before deleting
  anything beyond what the script's defaults would delete.
- **Don't `cargo clean`** unless a build is actually broken; it costs a full
  Bevy rebuild in every profile.
