#!/usr/bin/env bash
# Linux side of the cross-platform check (see crossplatform.ps1).
# Unpacks /tmp/planetsim-check.tar, runs the sim tests, then runs the life
# example twice and prints its output (timing lines removed) on stdout;
# diagnostics go to stderr.
set -u
export PATH="$HOME/.cargo/bin:$PATH"
# Kept between runs so only the workspace crates rebuild.
export CARGO_TARGET_DIR=~/planetsim-check-target
dir=~/planetsim-check
# -m: current mtimes, so cargo never takes an older ref's files as built.
rm -rf "$dir" && mkdir -p "$dir" && tar -m -xf /tmp/planetsim-check.tar -C "$dir"
cd "$dir"
cargo test --release -p sim 2>&1 | grep -E "test result|FAILED|panicked|^error" >&2
cargo build --release -p sim --example life 2>&1 | tail -1 >&2
args=${LIFE_ARGS:-"5 2 150"}
"$CARGO_TARGET_DIR"/release/examples/life $args | grep -v -E "wall|share" > /tmp/check_a.txt
"$CARGO_TARGET_DIR"/release/examples/life $args | grep -v -E "wall|share" > /tmp/check_b.txt
echo "linux run-to-run differing lines: $(diff /tmp/check_a.txt /tmp/check_b.txt | grep -c '^[<>]')" >&2
cat /tmp/check_a.txt
