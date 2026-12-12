<#
.SYNOPSIS
  Published builds: binaries one session built, for build-free sessions to
  run against their own worktree without compiling (replan "Build-free work
  runs against a previous build").

.DESCRIPTION
  -Publish   (the build slot) builds, through the build queue, the app
             (`cargo fast-build`), the headless checker (`planetsim-check`)
             and the sim examples, all in the fast profile, then copies them
             with the DLLs the app needs (bevy_dylib, Rust's std) to
             <main checkout>/target/published/<commit>/ with manifest.json.
             -SkipBuild copies what is already built.
  -List      lists the published builds, newest first.
  -Run <name> [-Commit <c>] [-Data <worktree>] [-- args]
             runs `app`, `planetsim-check` or an example from a published
             build (default: the newest) with PLANETSIM_DATA and
             PLANETSIM_RULES pointing at -Data (default: the current
             worktree) and the DLLs on PATH. For the app, also
             BEVY_ASSET_ROOT (<worktree>/app) so it reads that worktree's
             assets; set PLANETSIM_RUN to label the window. This is the
             launcher for published builds: don't start their app.exe
             directly.

.EXAMPLE
  pwsh -File scripts/published.ps1 -Publish
  pwsh -File scripts/published.ps1 -List
  pwsh -File scripts/published.ps1 -Run planetsim-check -- --run 20
  $env:PLANETSIM_RUN = "marks spec check"; pwsh -File scripts/published.ps1 -Run app -- 5 1
#>
# No param() block: PowerShell would bind the program's own `--run` to -Run
# and drop a bare `--` (as in cargo-queue.ps1). Switches come first; the
# first `--` ends them and the rest goes to the program unchanged.
$Publish = $false; $SkipBuild = $false; $List = $false
$Run = $null; $Commit = $null; $Data = $null; $Rest = @()
for ($i = 0; $i -lt $args.Count; $i++) {
    switch -CaseSensitive ($args[$i]) {
        '-Publish' { $Publish = $true }
        '-SkipBuild' { $SkipBuild = $true }
        '-List' { $List = $true }
        '-Run' { $Run = $args[++$i] }
        '-Commit' { $Commit = $args[++$i] }
        '-Data' { $Data = $args[++$i] }
        '--' { $Rest = @($args | Select-Object -Skip ($i + 1)); $i = $args.Count }
        default { Write-Error "unknown switch $($args[$i]) (program arguments go after --)"; exit 2 }
    }
}
$ErrorActionPreference = 'Stop'

$repo = (git -C $PSScriptRoot rev-parse --show-toplevel).Trim()
# The main checkout (worktrees share it): published builds live in its target/.
$common = (git -C $repo rev-parse --path-format=absolute --git-common-dir).Trim()
$main = Split-Path $common -Parent
$root = Join-Path $main 'target/published'

function Get-Published {
    if (-not (Test-Path $root)) { return @() }
    Get-ChildItem $root -Directory | Where-Object { Test-Path (Join-Path $_.FullName 'manifest.json') } |
        ForEach-Object { $m = Get-Content (Join-Path $_.FullName 'manifest.json') -Raw | ConvertFrom-Json; $m | Add-Member dir $_.FullName -PassThru } |
        Sort-Object published -Descending
}

if ($Publish) {
    $queue = Join-Path $PSScriptRoot 'cargo-queue.ps1'
    if (-not $SkipBuild) {
        Push-Location $repo
        try {
            foreach ($cmd in @(@('fast-build'), @('build', '--profile', 'fast', '-p', 'checker'), @('build', '--profile', 'fast', '-p', 'sim', '--examples'))) {
                pwsh -File $queue -Brief @cmd
                if ($LASTEXITCODE -ne 0) { throw "build failed: cargo $cmd" }
            }
        } finally { Pop-Location }
    }
    $sha = (git -C $repo rev-parse --short=12 HEAD).Trim()
    $dirty = [bool](git -C $repo status --porcelain --untracked-files=no)
    $dest = Join-Path $root $sha
    New-Item -ItemType Directory -Force $dest | Out-Null
    $fast = Join-Path $repo 'target/fast'
    $files = @('app.exe', 'bevy_dylib.dll', 'planetsim-check.exe')
    foreach ($f in $files) { Copy-Item (Join-Path $fast $f) $dest -Force }
    # app.exe imports bevy_dylib under its hashed name (bevy_dylib-<16 hex>.dll,
    # as cargo leaves it in the build dir's deps/); give the copy that name too,
    # or the app exits with STATUS_DLL_NOT_FOUND (0xC0000135).
    $appText = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Join-Path $dest 'app.exe')))
    $hashed = [regex]::Matches($appText, 'bevy_dylib-[0-9a-f]{16}\.dll') | ForEach-Object Value | Sort-Object -Unique
    foreach ($h in $hashed) { Copy-Item (Join-Path $dest 'bevy_dylib.dll') (Join-Path $dest $h) -Force; $files += $h }
    $ex = Join-Path $dest 'examples'
    New-Item -ItemType Directory -Force $ex | Out-Null
    $examples = Get-ChildItem (Join-Path $fast 'examples') -Filter *.exe | Where-Object { $_.BaseName -notmatch '-[0-9a-f]{16}$' }
    $examples | Copy-Item -Destination $ex -Force
    $sysroot = (rustc --print sysroot).Trim()
    $std = Get-ChildItem (Join-Path $sysroot 'bin') -Filter 'std-*.dll'
    $std | Copy-Item -Destination $dest -Force
    $manifest = [ordered]@{
        commit    = $sha
        branch    = (git -C $repo rev-parse --abbrev-ref HEAD).Trim()
        dirty     = $dirty
        profile   = 'fast'
        published = (Get-Date).ToString('o')
        worktree  = $repo
        rustc     = (rustc --version).Trim()
        binaries  = @($files + ($std | ForEach-Object Name) + ($examples | ForEach-Object { "examples/$($_.Name)" }))
    }
    $manifest | ConvertTo-Json | Set-Content (Join-Path $dest 'manifest.json')
    Write-Host "published $sha$(if ($dirty) { ' (dirty tree)' }) to $dest ($($examples.Count) examples)"
    exit 0
}

if ($List) {
    Get-Published | ForEach-Object { "{0}  {1}  {2}{3}" -f $_.commit, $_.published, $_.branch, $(if ($_.dirty) { ' (dirty)' } else { '' }) }
    exit 0
}

if ($Run) {
    $builds = @(Get-Published)
    if ($builds.Count -eq 0) { throw "no published builds in $root (run -Publish from the build slot)" }
    $b = if ($Commit) { $builds | Where-Object { $_.commit -like "$Commit*" } | Select-Object -First 1 } else { $builds[0] }
    if (-not $b) { throw "no published build for commit $Commit" }
    $exe = @((Join-Path $b.dir "$Run.exe"), (Join-Path $b.dir "examples/$Run.exe")) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $exe) { throw "$Run is not in published build $($b.commit)" }
    $worktree = if ($Data) { (Resolve-Path $Data).Path } else { $repo }
    $env:PATH = "$($b.dir);$env:PATH"
    $env:PLANETSIM_DATA = $worktree
    if (-not $env:PLANETSIM_RULES) { $env:PLANETSIM_RULES = Join-Path $worktree 'rules' }
    if ($Run -eq 'app') { $env:BEVY_ASSET_ROOT = Join-Path $worktree 'app' }
    Write-Host "published $($b.commit): $Run against $worktree"
    & $exe @Rest
    exit $LASTEXITCODE
}

Get-Help $PSCommandPath -Detailed
