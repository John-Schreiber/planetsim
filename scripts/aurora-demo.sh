#!/bin/sh
# Run the aurora demo (PLANETSIM_DEMO=aurora) on the second monitor, 1280x720,
# and leave the pictures in out/demo-*.png. Usage: scripts/aurora-demo.sh [extra env: A=b ...]
cd "$(dirname "$0")/.." || exit 1
rm -f out/demo-*.png
PLANETSIM_DEMO=aurora PLANETSIM_DEMO_SITE=polar PLANETSIM_RUN=aurora-v1 PLANETSIM_WINDOW=1280x720 PLANETSIM_NO_AUDIO=1 \
  timeout 400 pwsh -File scripts/cargo-queue.ps1 fast > out/aurora-run.txt 2>&1
echo "exit $?"; ls out/demo-*.png
