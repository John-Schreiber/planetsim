<#
.SYNOPSIS
  Create a git worktree (or take an existing one) and seed its `fast` build
  folder from another worktree, so its first `cargo fast-build` compiles only
  the workspace crates instead of Bevy.

.DESCRIPTION
  sccache can't cache bevy_dylib (a dylib) or proc-macros, so a new worktree's
  first fast build takes minutes even with a warm cache. Every worktree builds
  dependencies with the same hashes, though, so a copy of another worktree's
  `fast` folder is already up to date for them. On the D: Dev Drive (ReFS)
  robocopy block-clones: the copy takes seconds and shares disk blocks until
  either side changes. `incremental\` is left out; it only holds workspace
  crates, which recompile anyway because their fingerprints include the path.

.EXAMPLE
  scripts/new-worktree.ps1 .claude/worktrees/foo -Branch foo      # new branch
  scripts/new-worktree.ps1 .claude/worktrees/foo                  # seed existing
  scripts/new-worktree.ps1 .claude/worktrees/foo -Branch foo -Build
#>
param(
    [Parameter(Mandatory)][string]$Path,
    # New branch to create for the worktree. Omit to check out an existing
    # branch with -Checkout, or to seed a worktree that already exists.
    [string]$Branch,
    [string]$Checkout,
    # Worktree to copy from. Default: the one with the newest fast bevy_dylib.
    [string]$From,
    # Seed even if the target already has a fast bevy_dylib.
    [switch]$Force,
    # Run and time `cargo fast-build` afterwards.
    [switch]$Build
)
$ErrorActionPreference = 'Stop'

# A new worktree adds a build folder on D:: free space first if it is low.
& (Join-Path $PSScriptRoot 'cache-check.ps1') -Prune -Quiet
if ($LASTEXITCODE -eq 1) { Write-Warning 'D: is still low on space; seeding or building may fail.' }

function Get-BuildDir([string]$dir) {
    $json = cargo metadata --format-version 1 --no-deps --manifest-path (Join-Path $dir 'Cargo.toml') | ConvertFrom-Json
    if (-not $json.build_directory) { throw "cargo metadata gave no build_directory for $dir" }
    [IO.Path]::GetFullPath($json.build_directory)
}

if (-not (Test-Path $Path)) {
    if ($Branch) { git worktree add -b $Branch $Path }
    elseif ($Checkout) { git worktree add $Path $Checkout }
    else { throw "$Path doesn't exist; give -Branch <new> or -Checkout <existing>" }
    if ($LASTEXITCODE) { throw 'git worktree add failed' }
}
$Path = (Resolve-Path $Path).Path
$dst = Join-Path (Get-BuildDir $Path) 'fast'

if (-not $Force -and (Test-Path (Join-Path $dst 'deps\bevy_dylib-*.dll'))) {
    Write-Host "Already seeded: $dst has a bevy_dylib (use -Force to copy again)"
} else {
    if ($From) {
        $src = Join-Path (Get-BuildDir (Resolve-Path $From).Path) 'fast'
    } else {
        $root = Split-Path (Split-Path (Split-Path $dst))   # D:\cargo-build
        $best = Get-ChildItem $root -Directory | Get-ChildItem -Directory |
            ForEach-Object { Join-Path $_.FullName 'fast' } |
            Where-Object { $_ -ne $dst } |
            ForEach-Object { Get-ChildItem (Join-Path $_ 'deps\bevy_dylib-*.dll') -ErrorAction SilentlyContinue } |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (-not $best) { throw "No worktree under $root has a fast bevy_dylib to copy" }
        $src = Split-Path (Split-Path $best.FullName)
    }
    Write-Host "Seeding $dst`n   from $src"
    $t = Measure-Command {
        # /COPY:DAT keeps timestamps, which cargo's fingerprints compare.
        robocopy $src $dst /E /XD incremental /COPY:DAT /DCOPY:DAT /R:0 /W:0 /NFL /NDL /NJH /NJS /NP | Out-Null
    }
    if ($LASTEXITCODE -ge 8) { throw "robocopy failed (exit $LASTEXITCODE)" }
    Write-Host ("Copied in {0:N1} s" -f $t.TotalSeconds)
}

if ($Build) {
    Push-Location $Path
    try {
        $t = Measure-Command { cargo fast-build 2>&1 | Tee-Object -Variable log | Out-Host }
        $compiled = ($log | Select-String '^\s*Compiling ' | ForEach-Object { ($_ -split '\s+')[2] }) -join ', '
        Write-Host ("fast-build took {0:N0} s; compiled: {1}" -f $t.TotalSeconds, ($compiled ? $compiled : 'nothing'))
    } finally { Pop-Location }
}
