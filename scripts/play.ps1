# Build the release viewer and keep a copy to play with.
#
#   pwsh scripts/play.ps1                  build, copy, and print the path
#   pwsh scripts/play.ps1 -Name standins   ... with a label in the name
#   pwsh scripts/play.ps1 -Run             ... and start it
#
# Windows won't let cargo overwrite target/release/app.exe while it is
# running, so play from the copy instead:
# play/planetsim-<yyyy-MM-dd-HHmm>[-<name>].exe ("-dirty" when there are
# uncommitted changes). Names sort by time; play/builds.txt records each
# build's time, name and commit. Older copies stay until
# there are more than -Keep of them, so a build you liked is still there
# while newer ones are made. The binary carries its shaders and fonts, so
# it runs from any folder.
#
# Before building, scenarios.ps1 rebuilds any scenario in scenarios/ that no
# longer loads or whose generator changed (-SkipScenarios to leave them). The
# release build waits for a build slot (cargo-queue.ps1).
#
# After the build, docs.ps1 builds the book and API reference into
# play/docs/ (index.html), matching the newest copy (-SkipDocs to leave it).
# A docs failure only warns; the exe is still kept.

param(
    [switch]$Run,
    [switch]$SkipScenarios,
    [switch]$SkipDocs,
    # A short label for this build (e.g. what's new in it).
    [string]$Name = '',
    [int]$Keep = 8
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# Release builds are the biggest: free space on D: first if it is low.
& (Join-Path $PSScriptRoot 'cache-check.ps1') -Prune -Quiet
if ($LASTEXITCODE -eq 1) { Write-Warning 'D: is still low on space; the build may fail.' }

if (-not $SkipScenarios) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'scenarios.ps1')
    if ($LASTEXITCODE -ne 0) { Write-Warning 'scenario rebuild failed; building anyway (F3 may open a stale scenario).' }
}

& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'cargo-queue.ps1') build --release -p app
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$sha = (git rev-parse --short HEAD).Trim()
$dirty = if (git status --porcelain --untracked-files=no -- app crates) { '-dirty' } else { '' }
$dir = Join-Path $root 'play'
New-Item -ItemType Directory -Force $dir | Out-Null
$stamp = Get-Date -Format 'yyyy-MM-dd-HHmm'
$label = ($Name.Trim() -replace '[^\w-]+', '-').Trim('-')
$tag = if ($label) { "-$label" } else { '' }
$name = "planetsim-$stamp$tag$dirty.exe"
$dest = Join-Path $dir $name
try {
    Copy-Item 'target/release/app.exe' $dest -Force
} catch {
    # The copy with this name is running: keep it, write one with seconds.
    $name = "planetsim-$stamp$(Get-Date -Format 'ss')$tag$dirty.exe"
    $dest = Join-Path $dir $name
    Copy-Item 'target/release/app.exe' $dest
}
Add-Content (Join-Path $dir 'builds.txt') "$(Get-Date -Format 'yyyy-MM-dd HH:mm')  $name  $sha$dirty  $((git log -1 --format=%s).Trim())"

# Keep the newest few; skip any that are running (locked).
Get-ChildItem $dir -Filter 'planetsim-*.exe' |
    Sort-Object LastWriteTime -Descending |
    Select-Object -Skip $Keep |
    ForEach-Object { try { Remove-Item $_.FullName -ErrorAction Stop } catch {} }

if (-not $SkipDocs) {
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'docs.ps1')
    if ($LASTEXITCODE -eq 0) {
        $docs = Join-Path $dir 'docs'
        if (Test-Path $docs) { Remove-Item -Recurse -Force $docs }
        Copy-Item -Recurse (Join-Path $root 'target/book') $docs
        Write-Host 'play/docs/index.html'
    } else {
        Write-Warning 'docs build failed; play/docs is unchanged.'
    }
}

Write-Host "play/$name"
if ($Run) { Start-Process $dest }
