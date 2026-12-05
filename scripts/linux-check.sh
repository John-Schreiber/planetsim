#!/usr/bin/env bash
# Linux side of the cross-platform check (see crossplatform.ps1).
# Unpacks /tmp/planetsim-check.tar, runs the sim tests (unless RUN_TESTS=0),
# then runs the world_hash example twice and prints its checkpoint lines
# (time and state hash) on stdout; diagnostics go to stderr.
set -u
export PATH="$HOME/.cargo/bin:$PATH"
# Kept between runs so only the workspace crates rebuild.
export CARGO_TARGET_DIR=~/planetsim-check-target
dir=~/planetsim-check
# -m: current mtimes, so cargo never takes an older ref's files as built.
rm -rf "$dir" && mkdir -p "$dir" && tar -m -xf /tmp/planetsim-check.tar -C "$dir"
cd "$dir"
if [ "${RUN_TESTS:-1}" != "0" ]; then
    cargo test --release -p sim 2>&1 | grep -E "test result|FAILED|panicked|^error" >&2
fi
cargo build --release -p sim --example world_hash 2>&1 | grep -E "^error|Finished" >&2
args=${HASH_ARGS:-"5 2 150 15"}
"$CARGO_TARGET_DIR"/release/examples/world_hash $args > /tmp/check_a.txt
"$CARGO_TARGET_DIR"/release/examples/world_hash $args > /tmp/check_b.txt
echo "linux run-to-run differing checkpoints: $(diff /tmp/check_a.txt /tmp/check_b.txt | grep -c '^<')" >&2
cat /tmp/check_a.txt
