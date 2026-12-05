# Rebuild the generated scenarios in scenarios/ when they are invalid or stale.
#
#   pwsh scripts/scenarios.ps1           check; rebuild only what needs it
#   pwsh scripts/scenarios.ps1 -Force    rebuild all of them
#   pwsh scripts/scenarios.ps1 -CheckOnly   report, change nothing (exit 1 if any need a rebuild)
#   pwsh scripts/scenarios.ps1 -List     every scenario in scenarios/ with its
#                                        description (from its scenario.toml)
#
# A scenario needs a rebuild when:
# - it is missing, or
# - `scenario check` can't read it the way the app does (a knob renamed, a
#   raster or manifest field the sim no longer accepts), or
# - its generator changed: the hash of earth_import.rs, raster.rs and its
#   recipe below differs from the one stored in <dir>/.stamp when it was
#   built. A folder that passes the check but has no .stamp (built before this
#   script) is adopted: its stamp is written, nothing is rebuilt.
#
# Rebuilding runs earth_import (fast profile, through the build queue). The
# source data goes in data/ (git-ignored) and is downloaded once if missing:
# ETOPO 2022 surface elevation (NOAA NCEI, ~37 MB) and Bird's PB2002 plates.
# play.ps1 runs this before every play build.

param(
    [switch]$Force,
    [switch]$CheckOnly,
    [switch]$List
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$queue = Join-Path $PSScriptRoot 'cargo-queue.ps1'

if ($List) {
    $dirs = @(Get-ChildItem scenarios -Directory | Where-Object { Test-Path "$($_.FullName)/scenario.toml" } | ForEach-Object { "scenarios/$($_.Name)" })
    & pwsh -NoProfile -File $queue ex scenario -- list @dirs
    exit $LASTEXITCODE
}

# name -> earth_import arguments after <input> <out dir>.
$recipes = [ordered]@{
    'earth-today-bare' = @('6', '3', '--plates', 'data/pb2002', '--preset', 'bare')
    'earth-today'      = @('6', '3', '--plates', 'data/pb2002', '--preset', 'today')
    'earth-primordial' = @('6', '3', '--plates', 'data/pb2002', '--preset', 'primordial')
}
$etopo = 'data/etopo/etopo2022_surface_s5.dods'
$downloads = [ordered]@{
    $etopo = 'https://www.ngdc.noaa.gov/thredds/dodsC/global/ETOPO2022/60s/60s_surface_elev_netcdf/ETOPO_2022_v1_60s_N90W180_surface.nc.dods?z%5B2:5:10799%5D%5B2:5:21599%5D'
    'data/pb2002/PB2002_plates.dig.txt' = 'http://peterbird.name/oldFTP/PB2002/PB2002_plates.dig.txt'
    'data/pb2002/PB2002_poles.dat.txt'  = 'http://peterbird.name/oldFTP/PB2002/PB2002_poles.dat.txt'
}
$generator = @('crates/sim/examples/earth_import.rs', 'crates/sim/src/raster.rs')

function Get-Stamp([string]$name) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $text = ($generator | ForEach-Object { (Get-FileHash $_ -Algorithm SHA256).Hash }) -join "`n"
    $text += "`n" + ($recipes[$name] -join ' ')
    ([System.BitConverter]::ToString($sha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($text))) -replace '-', '').Substring(0, 16)
}

# 1. Which folders read cleanly as the app would?
$present = @($recipes.Keys | Where-Object { Test-Path "scenarios/$_/scenario.toml" })
$valid = @{}
if ($present) {
    # cargo's progress goes to stderr (the console); the report is stdout.
    $out = & pwsh -NoProfile -File $queue ex scenario -- check @($present | ForEach-Object { "scenarios/$_" })
    $report = @($out | Where-Object { $_ -match '^(ok|invalid) ' })
    if (-not $report) { $out | ForEach-Object { Write-Host $_ }; throw 'scenario check did not run' }
    $report | ForEach-Object { Write-Host $_ }
    foreach ($line in $report) {
        if ($line -match '^ok\s+scenarios/(\S+)') { $valid[$Matches[1]] = $true }
    }
}

# 2. Decide what to rebuild.
$todo = @()
foreach ($name in $recipes.Keys) {
    $dir = "scenarios/$name"
    $stampFile = "$dir/.stamp"
    $want = Get-Stamp $name
    $reason = $null
    if ($Force) { $reason = 'forced' }
    elseif (-not (Test-Path "$dir/scenario.toml")) { $reason = 'missing' }
    elseif (-not $valid[$name]) { $reason = 'fails check' }
    elseif (-not (Test-Path $stampFile)) {
        if (-not $CheckOnly) { Set-Content $stampFile $want -NoNewline }
        Write-Host "adopted $dir (stamp $want)"
    }
    elseif ((Get-Content $stampFile -Raw).Trim() -ne $want) { $reason = 'generator changed' }
    if ($reason) { $todo += $name; Write-Host "stale   $dir ($reason)" }
}
if (-not $todo) { Write-Host 'scenarios up to date'; exit 0 }
if ($CheckOnly) { exit 1 }

# 3. Source data, once.
foreach ($path in $downloads.Keys) {
    if (Test-Path $path) { continue }
    New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
    Write-Host "downloading $path"
    curl.exe -fsSL -o $path $downloads[$path]
    if ($LASTEXITCODE -ne 0) { Remove-Item $path -ErrorAction SilentlyContinue; throw "download failed: $path" }
}

# 4. Rebuild.
foreach ($name in $todo) {
    $dir = "scenarios/$name"
    Write-Host "building $dir"
    & pwsh -NoProfile -File $queue run --profile fast -p sim --example earth_import -- $etopo $dir @($recipes[$name])
    if ($LASTEXITCODE -ne 0) { throw "earth_import failed for $dir" }
    Set-Content "$dir/.stamp" (Get-Stamp $name) -NoNewline
}
Write-Host "rebuilt: $($todo -join ', ')"
