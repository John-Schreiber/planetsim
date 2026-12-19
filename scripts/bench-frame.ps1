# Frame bench (docs/bench-frame.md): run the viewer over a fixed world and a
# fixed list of camera views, and print frame times, GPU pass times and
# triangle counts per view.
#
#   pwsh scripts/bench-frame.ps1                 # release, borderless fullscreen on a screen that is not
#                                                # the primary (if there is one), at that screen's own size
#   pwsh scripts/bench-frame.ps1 -Fast           # fast profile (checking the script, GPU passes)
#   pwsh scripts/bench-frame.ps1 -Size 2560x1440 -Label before
#   pwsh scripts/bench-frame.ps1 -Size 3840x2160,2560x1440
#   pwsh scripts/bench-frame.ps1 -Screen primary # the screen to use: other (default), primary or a number
#                                                # (PLANETSIM_SCREEN; detected at run time)
#   pwsh scripts/bench-frame.ps1 -Size 2560x1440 # a decorated window instead; it is shrunk and centred to
#                                                # fit the screen, and the script warns when the size
#                                                # does not fit the work area. Never compare fullscreen
#                                                # and windowed numbers: the `window` column must match.
#   pwsh scripts/bench-frame.ps1 -Views globe,limb,zoom-sweep   # some views only (names in app/src/bench.rs)
#   pwsh scripts/bench-frame.ps1 -Live          # the simulation runs during the measurement (default: paused)
#   pwsh scripts/bench-frame.ps1 -Repeat 3       # three runs in one hold; also prints the minimum per view
#
# The zoom sweep (view `zoom-sweep`) also writes one line per frame to
# out/bench-sweep.jsonl (docs/bench-frame.md has the fields).
#
# GPU pass times don't depend on the build profile; frame times do a little
# (the CPU side), so compared numbers use release (.claude/skills/build).
#
# The world file and the app build go through the build queue as usual. The
# measuring holds the queue (cargo-queue.ps1 -Hold), so no other session's
# build runs and skews the timings; it waits for running builds first.
param(
    [string]$Label = "run",
    [string[]]$Size = @(),
    [string]$Screen = "other",
    [switch]$Fast,
    [switch]$Fullscreen,
    [switch]$Vsync,
    # The simulation keeps running during the measurement (PLANETSIM_BENCH_LIVE),
    # to price what it adds; the default is a paused world.
    [switch]$Live,
    [string[]]$Views = @(),
    [int]$Repeat = 1,
    # Default: out/bench/world-L7-S1-400-f<snapshot format>.psnap, the format read
    # from crates/sim/src/snapshot.rs (FORMAT), so a world made for an older
    # format is never picked up (it would no longer load) and a new one is made.
    [string]$World = ""
)
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$queue = Join-Path $PSScriptRoot 'cargo-queue.ps1'
if (-not $World) {
    $fmt = Select-String -Path (Join-Path $repo 'crates/sim/src/snapshot.rs') -Pattern '^pub const FORMAT: u32 = (\d+);' | Select-Object -First 1
    if (-not $fmt) { throw "cannot read FORMAT from crates/sim/src/snapshot.rs" }
    $World = "out/bench/world-L7-S1-400-f$($fmt.Matches[0].Groups[1].Value).psnap"
}
. (Join-Path $PSScriptRoot 'queue-hold.ps1')

if (-not (Test-Path $World)) {
    Write-Host "Making the bench world $World (level 7: about seven minutes)..."
    pwsh -NoProfile -File $queue ex bench_world -- 7 1 400 $World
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
if ($Views.Count -gt 0) { $env:PLANETSIM_BENCH_VIEWS = ($Views -join ",") } else { Remove-Item Env:PLANETSIM_BENCH_VIEWS -ErrorAction SilentlyContinue }
if (-not $env:PLANETSIM_RUN) { $env:PLANETSIM_RUN = "bench $Label" }
if ($Vsync) { Remove-Item Env:PLANETSIM_NOVSYNC -ErrorAction SilentlyContinue } else { $env:PLANETSIM_NOVSYNC = "1" }
$env:PLANETSIM_SCREEN = $Screen
if ($Live) { $env:PLANETSIM_BENCH_LIVE = "1" } else { Remove-Item Env:PLANETSIM_BENCH_LIVE -ErrorAction SilentlyContinue }
$sizes = if ($Fullscreen -or $Size.Count -eq 0) { @("fullscreen") } else { $Size }
if ($sizes -notcontains "fullscreen") {
    Add-Type -AssemblyName System.Windows.Forms
    $areas = [System.Windows.Forms.Screen]::AllScreens | ForEach-Object { $_.WorkingArea }
    foreach ($s in $sizes) {
        $w, $h = $s -split 'x' | ForEach-Object { [int]$_ }
        if (-not ($areas | Where-Object { $_.Width -ge $w -and $_.Height -ge $h })) {
            Write-Warning "$s does not fit any screen's work area ($(($areas | ForEach-Object { "$($_.Width)x$($_.Height)" }) -join ', ')): the app shrinks it to fit, so the recorded window differs"
        }
    }
}
$hold = $null
$failed = $false
try {
    $hold = Enter-QueueHold -Label "bench-frame $Label" -Command "bench-frame.ps1 $($sizes -join ',')"
    foreach ($r in 1..$Repeat) { foreach ($s in $sizes) {
        if ($s -eq "fullscreen") {
            Remove-Item Env:PLANETSIM_WINDOW -ErrorAction SilentlyContinue
            $env:PLANETSIM_FULLSCREEN = "1"
        } else {
            $env:PLANETSIM_WINDOW = $s
            Remove-Item Env:PLANETSIM_FULLSCREEN, Env:PLANETSIM_SCREEN -ErrorAction SilentlyContinue
        }
        Write-Host "bench '$Label' at $s (run $r of $Repeat)"
        if ($Fast) {
            cargo fast -- --load $World
        } else {
            cargo run --release -p app -- --load $World
        }
        if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Warning "app exited with $LASTEXITCODE" }
    } }
} finally {
    Exit-QueueHold $hold
}
Remove-Item Env:PLANETSIM_BENCH, Env:PLANETSIM_BENCH_VIEWS, Env:PLANETSIM_FPS, Env:PLANETSIM_UNFOCUSED_FPS, Env:PLANETSIM_NOVSYNC, Env:PLANETSIM_WINDOW, Env:PLANETSIM_FULLSCREEN, Env:PLANETSIM_BENCH_LIVE -ErrorAction SilentlyContinue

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
        "k globe" = [math]::Round($j.tris.globe / 1000, 0)
        "k near"  = [math]::Round($j.tris.near / 1000, 0)
        "k ovl"   = [math]::Round($j.tris.overlay / 1000, 0)
        "k patch" = [math]::Round($j.tris.patch_mesh / 1000, 0)
        patch     = $j.patch
    }
}
$rows | Format-Table -AutoSize
if ($Repeat -gt 1) {
    Write-Host "Minimum over $Repeat runs (each column on its own):"
    $rows | Group-Object view, window | ForEach-Object {
        $g = $_.Group
        $min = { param($k) ($g | Where-Object { $_.$k -ne "" } | Measure-Object -Property $k -Minimum).Minimum }
        [pscustomobject]@{
            view = $g[0].view; window = $g[0].window
            mean = & $min "mean"; p99 = & $min "p99"; opaque = & $min "opaque"; transp = & $min "transp"; post = & $min "post"
            "mean spread" = "{0}-{1}" -f ($g | Measure-Object mean -Minimum).Minimum, ($g | Measure-Object mean -Maximum).Maximum
        }
    } | Format-Table -AutoSize
}
foreach ($l in $lines) {
    $j = $l | ConvertFrom-Json
    if ($j.sweep) {
        $s = $j.sweep
        Write-Host ("sweep {0}: {1} frames, p99 {2} ms; image change p99 {3}, largest block {4} at {5} km; {6} pops at [{7}] km; {8} hitches at [{9}] km" -f $j.run, $j.frames, $j.frame_ms_p99, $s.diff_p99, $s.block_max, $s.block_max_km, $s.pops, ($s.pop_km -join ", "), $s.hitches, ($s.hitch_km -join ", "))
    }
}
if ($failed) { Write-Error "the app exited with an error during the run (see above); the table may be incomplete"; exit 1 }
