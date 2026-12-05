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
