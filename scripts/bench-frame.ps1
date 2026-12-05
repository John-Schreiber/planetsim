# Frame bench (docs/bench-frame.md): run the viewer over a fixed world and a
# fixed list of camera views, and print frame times, GPU pass times and
# triangle counts per view.
#
#   pwsh scripts/bench-frame.ps1                 # release, 3840x2160
#   pwsh scripts/bench-frame.ps1 -Fast           # fast profile (checking the script, GPU passes)
#   pwsh scripts/bench-frame.ps1 -Size 2560x1440 -Label before
#   pwsh scripts/bench-frame.ps1 -Size 3840x2160,2560x1440
#   pwsh scripts/bench-frame.ps1 -Fullscreen     # borderless on the main screen at its own size
#
# GPU pass times don't depend on the build profile; frame times do a little
# (the CPU side), so compared numbers use release (.claude/skills/build).
#
# The world file and the app build go through the build queue as usual. The
# measuring holds the queue (cargo-queue.ps1 -Hold), so no other session's
# build runs and skews the timings; it waits for running builds first.
param(
    [string]$Label = "run",
    [string[]]$Size = @("3840x2160"),
    [switch]$Fast,
    [switch]$Fullscreen,
    [switch]$Vsync,
    [string]$World = "out/bench/world-L6-S1-400.psnap"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$queue = Join-Path $PSScriptRoot 'cargo-queue.ps1'
. (Join-Path $PSScriptRoot 'queue-hold.ps1')

if (-not (Test-Path $World)) {
    Write-Host "Making the bench world $World (about two minutes)..."
    pwsh -NoProfile -File $queue ex bench_world -- 6 1 400 $World
    if ($LASTEXITCODE -ne 0) { throw "bench_world failed" }
}

# Build before holding the queue, so the hold covers only the measuring.
if ($Fast) {
    pwsh -NoProfile -File $queue -Brief fast-build
} else {
    pwsh -NoProfile -File $queue -Brief build --release -p app
}
if ($LASTEXITCODE -ne 0) { throw "app build failed" }

$out = "out/bench.jsonl"
$before = if (Test-Path $out) { (Get-Content $out).Count } else { 0 }

$env:PLANETSIM_BENCH = $Label
$env:PLANETSIM_FPS = "0"
# Full rate even if another window takes focus during the run.
$env:PLANETSIM_UNFOCUSED_FPS = "full"
if ($Vsync) { Remove-Item Env:PLANETSIM_NOVSYNC -ErrorAction SilentlyContinue } else { $env:PLANETSIM_NOVSYNC = "1" }
$sizes = if ($Fullscreen) { @("fullscreen") } else { $Size }
$hold = $null
try {
    $hold = Enter-QueueHold -Label "bench-frame $Label" -Command "bench-frame.ps1 $($sizes -join ',')"
    foreach ($s in $sizes) {
        if ($s -eq "fullscreen") {
            Remove-Item Env:PLANETSIM_WINDOW -ErrorAction SilentlyContinue
            $env:PLANETSIM_FULLSCREEN = "1"
        } else {
            $env:PLANETSIM_WINDOW = $s
            Remove-Item Env:PLANETSIM_FULLSCREEN -ErrorAction SilentlyContinue
        }
        Write-Host "bench '$Label' at $s"
        if ($Fast) {
            cargo fast -- --load $World
        } else {
            cargo run --release -p app -- --load $World
        }
        if ($LASTEXITCODE -ne 0) { Write-Warning "app exited with $LASTEXITCODE" }
    }
} finally {
    Exit-QueueHold $hold
}
Remove-Item Env:PLANETSIM_BENCH, Env:PLANETSIM_FPS, Env:PLANETSIM_UNFOCUSED_FPS, Env:PLANETSIM_NOVSYNC, Env:PLANETSIM_WINDOW, Env:PLANETSIM_FULLSCREEN -ErrorAction SilentlyContinue

if (-not (Test-Path $out)) { throw "no $out written" }
$lines = Get-Content $out | Select-Object -Skip $before
$rows = foreach ($l in $lines) {
    $j = $l | ConvertFrom-Json
    $p = $j.passes_ms
    $gpu = { param($name) $v = $p.PSObject.Properties | Where-Object { $_.Name -like "*$name*elapsed_gpu" } | Select-Object -First 1; if ($v) { [math]::Round($v.Value, 2) } else { "" } }
    [pscustomobject]@{
        view      = $j.view
        window    = $j.window
        mean      = [math]::Round($j.frame_ms_mean, 2)
        p99       = [math]::Round($j.frame_ms_p99, 2)
        fps       = if ($j.frame_ms_mean -gt 0) { [math]::Round(1000 / $j.frame_ms_mean, 0) } else { 0 }
        opaque    = & $gpu "main_opaque_pass_3d"
        transp    = & $gpu "main_transparent_pass_3d"
        post      = & $gpu "tonemapping"
        "ktris"   = [math]::Round($j.tris.total / 1000, 0)
        "k near"  = [math]::Round($j.tris.near / 1000, 0)
        "k ovl"   = [math]::Round($j.tris.overlay / 1000, 0)
        "k patch" = [math]::Round($j.tris.patch_mesh / 1000, 0)
        patch     = $j.patch
    }
}
$rows | Format-Table -AutoSize
