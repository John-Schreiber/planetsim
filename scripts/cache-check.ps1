<#
.SYNOPSIS
  Report and prune the per-worktree cargo build folders on the D: Dev Drive.

.DESCRIPTION
  The user-level ~/.cargo/config.toml sets
      build-dir = "D:/cargo-build/{workspace-path-hash}"
  so every checkout and git worktree gets its own folder
  D:\cargo-build\<2 hex>\<14 hex>, several GB each. D: is only ~51 GB, and
  when it fills, every session's builds fail with "There is not enough space
  on the disk. (os error 112)".

  Report mode (no switches) lists D:'s free space and every build folder:
  its size, when anything inside it was last written, and which checkout it
  belongs to. The mapping comes from `cargo metadata` (its build_directory),
  the same way scripts/new-worktree.ps1 finds a worktree's folder. A folder
  that no existing checkout maps to is "orphaned": its worktree was removed,
  or it belongs to another project.

  -Prune deletes folders only while free space is below -MinFreeGB, and stops
  once it reaches -TargetFreeGB. Order: orphaned folders first (oldest
  first), then the least recently used. It never deletes:
    - a folder written in the last -KeepHours (a session may be building),
    - the folder of the checkout you run it from (you are about to build),
    - anything outside D:\cargo-build, including sccache's cache (D:\sccache),
      which keeps itself under its own size limit.

  Sizes are logical. Folders seeded by new-worktree.ps1 share disk blocks
  (ReFS block cloning), so deleting one may free less than its size; the
  space recovered is measured from the drive's free space instead.

  Exit code: 0 when free space is at least -MinFreeGB (after any pruning),
  1 when it is still below.

  Scripts that build heavily (play.ps1, new-worktree.ps1) call this with
  -Prune -Quiet first, so the common paths clean up after themselves.

  To run it on a schedule as well (hourly, as you; nothing needs admin), run
  this once in a terminal:

    schtasks /Create /SC HOURLY /TN "planetsim cache-check" /TR "pwsh -NoProfile -WindowStyle Hidden -File C:\Users\bzbb4\planetsim\scripts\cache-check.ps1 -Prune -Quiet"

  Remove it with: schtasks /Delete /TN "planetsim cache-check" /F

.EXAMPLE
  pwsh scripts/cache-check.ps1                     # report only
  pwsh scripts/cache-check.ps1 -WhatIf             # what -Prune would delete
  pwsh scripts/cache-check.ps1 -WhatIf -MinFreeGB 30 -TargetFreeGB 35
  pwsh scripts/cache-check.ps1 -Prune              # delete if below 10 GB free
#>
param(
    # Delete build folders when free space is below MinFreeGB.
    [switch]$Prune,
    # Show what -Prune would delete, without deleting. Implies -Prune.
    [switch]$WhatIf,
    [double]$MinFreeGB = 10,
    [double]$TargetFreeGB = 20,
    # Folders written more recently than this are never deleted.
    [double]$KeepHours = 6,
    # Print only warnings and deletions (for use from other scripts).
    [switch]$Quiet
)
$ErrorActionPreference = 'Stop'

# Fixed on purpose: this script deletes only below this folder.
$BuildRoot = 'D:\cargo-build'

function Say([string]$text) { if (-not $Quiet) { Write-Host $text } }
function FreeGB { [IO.DriveInfo]::new('D').AvailableFreeSpace / 1GB }

if (-not (Test-Path $BuildRoot)) {
    Say "No $BuildRoot on this machine; nothing to check."
    exit 0
}
if ($TargetFreeGB -lt $MinFreeGB) { $TargetFreeGB = $MinFreeGB }

# Called quietly from another script with enough space: skip the scan, which
# takes several seconds.
if ($Quiet -and (FreeGB) -ge $MinFreeGB) { exit 0 }

# --- Which checkouts exist? -------------------------------------------------
# Read git's own files instead of running git: the shared .git folder lists
# every worktree under .git\worktrees\<name>\gitdir.
$repo = Split-Path -Parent $PSScriptRoot
$dotGit = Join-Path $repo '.git'
if (Test-Path $dotGit -PathType Leaf) {
    # A worktree: .git is a file "gitdir: <main>/.git/worktrees/<name>".
    $wtGitDir = ((Get-Content $dotGit -Raw) -replace '^gitdir:\s*', '').Trim()
    $commonGit = Split-Path (Split-Path $wtGitDir)
} else {
    $commonGit = $dotGit
}
$commonGit = [IO.Path]::GetFullPath($commonGit)
$checkouts = @(Split-Path $commonGit)   # the main checkout
foreach ($entry in Get-ChildItem (Join-Path $commonGit 'worktrees') -Directory -ErrorAction SilentlyContinue) {
    $gitdirFile = Join-Path $entry.FullName 'gitdir'
    if (Test-Path $gitdirFile) {
        $checkouts += Split-Path ((Get-Content $gitdirFile -Raw).Trim())
    }
}
$checkouts = $checkouts | ForEach-Object { [IO.Path]::GetFullPath($_) } |
    Where-Object { Test-Path (Join-Path $_ 'Cargo.toml') } | Sort-Object -Unique

# --- Map each checkout to its build folder (cargo metadata, in parallel) ----
$owners = @{}   # build folder path -> checkout path
$checkouts | ForEach-Object -ThrottleLimit 8 -Parallel {
    $json = cargo metadata --format-version 1 --no-deps --manifest-path (Join-Path $_ 'Cargo.toml') 2>$null
    if ($LASTEXITCODE -eq 0 -and $json) {
        $dir = ($json | ConvertFrom-Json).build_directory
        if ($dir) { [pscustomobject]@{ Checkout = $_; Dir = [IO.Path]::GetFullPath($dir) } }
    }
} | ForEach-Object { $owners[$_.Dir.ToLowerInvariant()] = $_.Checkout }

# The checkout this script was started from (the caller's build comes next).
$here = (Get-Location).Path
$ownCheckout = $checkouts | Where-Object {
    $here.StartsWith($_, [StringComparison]::OrdinalIgnoreCase)
} | Sort-Object Length -Descending | Select-Object -First 1

# --- Scan the build folders: size and newest write anywhere inside ----------
$folders = Get-ChildItem $BuildRoot -Directory | Get-ChildItem -Directory |
    Where-Object { $_.FullName -match '\\[0-9a-f]{2}\\[0-9a-f]+$' } |
    ForEach-Object -ThrottleLimit 8 -Parallel {
        $bytes = 0L; $files = 0
        $newest = $_.LastWriteTimeUtc
        $opts = [IO.EnumerationOptions]@{ RecurseSubdirectories = $true; IgnoreInaccessible = $true; AttributesToSkip = 0 }
        foreach ($f in $_.EnumerateFiles('*', $opts)) {
            $bytes += $f.Length; $files++
            if ($f.LastWriteTimeUtc -gt $newest) { $newest = $f.LastWriteTimeUtc }
        }
        foreach ($d in $_.EnumerateDirectories('*', $opts)) {
            if ($d.LastWriteTimeUtc -gt $newest) { $newest = $d.LastWriteTimeUtc }
        }
        [pscustomobject]@{ Path = $_.FullName; Bytes = $bytes; Files = $files; LastWrite = $newest.ToLocalTime() }
    }

$now = Get-Date
foreach ($f in $folders) {
    $owner = $owners[$f.Path.ToLowerInvariant()]
    $f | Add-Member Owner ($owner ?? '')
    $f | Add-Member Orphaned (-not $owner)
    $f | Add-Member Recent (($now - $f.LastWrite).TotalHours -lt $KeepHours)
    $f | Add-Member Own ([bool]$owner -and $owner -eq $ownCheckout)
}

# --- Report -----------------------------------------------------------------
$drive = [IO.DriveInfo]::new('D')
Say ("D: {0:N1} GB free of {1:N1} GB   (prune below {2} GB, up to {3} GB; keep folders written in the last {4} h)" -f
    (FreeGB), ($drive.TotalSize / 1GB), $MinFreeGB, $TargetFreeGB, $KeepHours)
if (-not $Quiet) {
    $folders | Sort-Object LastWrite -Descending | Format-Table -AutoSize @(
        @{ n = 'Folder'; e = { $_.Path.Substring($BuildRoot.Length + 1) } }
        @{ n = 'GB'; e = { '{0:N1}' -f ($_.Bytes / 1GB) }; a = 'right' }
        @{ n = 'Last write'; e = { $_.LastWrite.ToString('yyyy-MM-dd HH:mm') } }
        @{ n = 'Belongs to'; e = {
            $tag = if ($_.Orphaned) { '(orphaned)' } else { $_.Owner }
            if ($_.Own) { $tag += '  [this checkout]' }
            if ($_.Recent) { $tag += '  [recent]' }
            $tag } }
    ) | Out-Host
    Say ("Total {0:N1} GB logical in {1} folders. sccache (D:\sccache) is not counted or touched." -f
        (($folders | Measure-Object Bytes -Sum).Sum / 1GB), @($folders).Count)
}

# --- Prune ------------------------------------------------------------------
if ($Prune -or $WhatIf) {
    $free = FreeGB
    if ($free -ge $MinFreeGB) {
        Say ("Nothing to prune: {0:N1} GB free is at least {1} GB." -f $free, $MinFreeGB)
    } else {
        # Orphans first, then everything else; oldest first within each group.
        $candidates = $folders | Where-Object { -not $_.Recent -and -not $_.Own } |
            Sort-Object @{ e = { -not $_.Orphaned } }, LastWrite
        $before = $free
        $estimate = $free
        $deleted = 0
        foreach ($c in $candidates) {
            if ($estimate -ge $TargetFreeGB) { break }
            # Belt and braces: only <BuildRoot>\<hex>\<hex>, never anything else.
            $rel = $c.Path.Substring($BuildRoot.Length)
            if (-not $c.Path.StartsWith("$BuildRoot\", [StringComparison]::OrdinalIgnoreCase) -or
                $rel -notmatch '^\\[0-9a-f]{2}\\[0-9a-f]+$') { continue }
            $who = if ($c.Orphaned) { 'orphaned' } else { $c.Owner }
            $line = "{0} ({1:N1} GB, last write {2:yyyy-MM-dd HH:mm}, {3})" -f $c.Path, ($c.Bytes / 1GB), $c.LastWrite, $who
            if ($WhatIf) {
                Write-Host "Would delete $line"
                # Logical size: an upper bound on what the delete would free.
                $estimate += $c.Bytes / 1GB
            } else {
                Write-Host "Deleting $line"
                try {
                    [IO.Directory]::Delete($c.Path, $true)
                } catch {
                    Write-Warning "Could not delete all of $($c.Path): $($_.Exception.Message)"
                }
                # Remove the <2 hex> parent too if that left it empty.
                $parent = Split-Path $c.Path
                if (-not (Get-ChildItem $parent -Force -ErrorAction SilentlyContinue)) {
                    Remove-Item $parent -ErrorAction SilentlyContinue
                }
                $estimate = FreeGB
            }
            $deleted++
        }
        if ($deleted -eq 0) {
            Write-Warning "Free space is below $MinFreeGB GB but every build folder is recent (last $KeepHours h) or this checkout's own."
        } elseif ($WhatIf) {
            Write-Host ("Would delete {0} folder(s): at most {1:N1} GB recovered (block-cloned folders free less)." -f $deleted, ($estimate - $before))
        } else {
            Write-Host ("Deleted {0} folder(s): recovered {1:N1} GB, now {2:N1} GB free." -f $deleted, ((FreeGB) - $before), (FreeGB))
        }
    }
}

$free = FreeGB
if ($free -lt $MinFreeGB) {
    Write-Warning ("D: has only {0:N1} GB free (below {1} GB). Builds may fail with os error 112." -f $free, $MinFreeGB)
    exit 1
}
exit 0
