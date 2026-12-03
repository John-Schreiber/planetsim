---
name: build
description: How to build, run, test and lint planetsim, and which profile to use. Read before running any cargo build, run, test, check or clippy command in this repo, and before launching the app or a sim example. Release builds take minutes here; the fast profile takes seconds.
---

# Building planetsim

The default is the `fast` profile, through the aliases in `.cargo/config.toml`.
Use `--release` only when the result depends on release-only behaviour
(list below). Release builds of the app take 5–6 minutes; the same rebuild
takes 10–30 s with `fast`.

## Day-to-day commands

| Task | Command |
|------|---------|
| Run the app | `cargo fast` / `cargo fast -- 7 42` |
| Build the app only | `cargo fast-build` |
| Run a sim example | `cargo ex life -- 6 1 500` |
| Sim tests | `cargo ftest` (filter: `cargo ftest -- name`) |
| One test file | `cargo ftest --test determinism` |
| Lint | `cargo lint` |
| Type-check only | `cargo check -p sim` (fastest feedback; no codegen) |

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
  shares compiled dependencies between worktrees, so a new worktree's first
  build mostly hits the cache instead of compiling Bevy again. Check with
  `sccache --show-stats`. Workspace crates are incremental and always compile
  locally. D: is 51 GB: when you remove a worktree, delete its
  `D:\cargo-build` folder too (match by modified time or rebuild-and-see).
- **Don't `cargo clean`** unless a build is actually broken; it costs a full
  Bevy rebuild in every profile.
