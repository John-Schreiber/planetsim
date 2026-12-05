# planetsim

Before any cargo build, run, test, check or clippy, read
`.claude/skills/build/SKILL.md`. In short: use the `fast` aliases
(`cargo fast`, `cargo ex <name>`, `cargo ftest`, `cargo lint`), run through
the build queue: `pwsh -File scripts/cargo-queue.ps1 -Brief fast-build`. Use `--release`
only for performance numbers, cross-machine determinism checks, or a build the
owner keeps. Release rebuilds take minutes here; fast ones take seconds.
