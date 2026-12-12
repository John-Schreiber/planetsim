# Baseline fixture (replan step 0a, crates/sim/src/baseline): record the
# numbers the 0.2 world must match or beat.
#
#   pwsh scripts/baseline.ps1                # all three parts
#   pwsh scripts/baseline.ps1 -Stats         # world statistics (fast profile, minutes, no hold)
#   pwsh scripts/baseline.ps1 -Perf          # step time and pulse series (release, queue held)
#   pwsh scripts/baseline.ps1 -Frame         # frame bench (release, bench-frame.ps1 holds) into the perf file
#
# Writes crates/sim/tests/fixtures/baseline-0.1.toml (stats),
# baseline-0.1-perf.toml (perf, pulse, frame) and baseline-0.1-pulse.csv.
# -Stats also saves the frame bench's world (out/bench/world-L6-S1-400.psnap)
# if it is missing; -Perf and -Frame read it.
param(
    [switch]$Stats,
    [switch]$Perf,
    [switch]$Frame,
    [string]$Label = "baseline-0.1"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$queue = Join-Path $PSScriptRoot 'cargo-queue.ps1'
. (Join-Path $PSScriptRoot 'queue-hold.ps1')
if (-not ($Stats -or $Perf -or $Frame)) { $Stats = $true; $Perf = $true; $Frame = $true }
if (-not $env:PLANETSIM_RUN) { $env:PLANETSIM_RUN = "baseline" }

if ($Stats) {
    pwsh -NoProfile -File $queue ex baseline -- stats
    if ($LASTEXITCODE -ne 0) { throw "baseline stats failed" }
}

if ($Perf) {
    # Build first, then hold the queue only while measuring.
    pwsh -NoProfile -File $queue -Brief build --release -p sim --example baseline
    if ($LASTEXITCODE -ne 0) { throw "release build failed" }
    $hold = $null
    try {
        $hold = Enter-QueueHold -Label "baseline perf" -Command "baseline.ps1 -Perf"
        cargo run --release -p sim --example baseline -- perf release
        if ($LASTEXITCODE -ne 0) { throw "baseline perf failed" }
    } finally {
        Exit-QueueHold $hold
    }
}

if ($Frame) {
    pwsh -NoProfile -File (Join-Path $PSScriptRoot 'bench-frame.ps1') -Label $Label
    if ($LASTEXITCODE -ne 0) { throw "bench-frame failed" }
    pwsh -NoProfile -File $queue ex baseline -- frame $Label
    if ($LASTEXITCODE -ne 0) { throw "baseline frame failed" }
}
