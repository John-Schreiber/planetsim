#!/bin/sh
# Build the app and run the aurora demo (see aurora-demo.sh).
cd "$(dirname "$0")/.." || exit 1
timeout 1500 pwsh -File scripts/cargo-queue.ps1 -Brief fast-build 2>&1 | tail -30 || exit 1
sh scripts/aurora-demo.sh
