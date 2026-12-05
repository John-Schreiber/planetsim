# planetsim

Before any cargo build, run, test, check or clippy, read
`.claude/skills/build/SKILL.md`. In short: use the `fast` aliases
(`cargo fast`, `cargo ex <name>`, `cargo ftest`, `cargo lint`), run through
the build queue: `pwsh -File scripts/cargo-queue.ps1 -Brief fast-build`. Use `--release`
only for performance numbers, cross-machine determinism checks, or a build the
owner keeps. Release rebuilds take minutes here; fast ones take seconds.
Hold the queue (`cargo-queue.ps1 -Hold <label> -- <command>`) only while
measuring performance, never for builds or tests.

Every id, table and list has one source of truth. Never hand-sync resource
ids, enum lists, index tables, names or palettes across files (Rust, WGSL,
Luau, TOML, scripts, docs). Define it once (a TOML file in `crates/sim/data/` or `app/assets/`, a Rust
enum or const table) and derive the rest: generate it in `build.rs`, read it at
load time, or inject it into shaders and scripts from that one definition. If
two copies must exist, add a test or build check that fails when they differ.
When you find an existing hand-synced copy, fix it or note it to the owner.

## Unattended runs (owner away)

- Never stop to wait for the owner. When in doubt: if it can be a setting,
  pick a sensible default from Earth and DESIGN.md's guidelines and make it
  a knob. If that would be a lot of extra work, make one clear choice and
  document it. Otherwise document the question, bypass it, and take the next
  item.
- Keep a worklog for your task: one file, `worklogs/YYYY-MM-DD-<branch>.md`,
  committed on your branch with your work. Note what you did, what you
  measured, what is open, and every such decision (the choice, why, how to
  reverse it) under a "Decisions for review" heading. Worklogs are kept for
  the owner's review and cleaned up later; the merging session copies open
  decisions into `docs/roadmap.md`. Don't edit files in the main checkout.
- Work on your own branch and worktree, in small signed commits (planetsim
  signs with a repo-local agent key, so it works unattended; never turn
  signing off). Don't merge to master yourself: report the commits to the
  session that merges.
- Never force-push, reset or delete others' work, and do nothing
  outward-facing (no pushes, posts or external services).
- Launch the app only through cargo (`cargo-queue.ps1 fast -- …`,
  `PLANETSIM_DEMO=1` for a run that quits by itself); never start
  `target/fast/app.exe` directly or kill `app` processes by name. Set
  `PLANETSIM_RUN` so test windows are labelled.
- If a usage limit stops you, a scheduled wakeup will nudge you after the
  reset: pick up from your status doc and git log.
