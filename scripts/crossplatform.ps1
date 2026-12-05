# Cross-platform check (DESIGN item 17): build one git ref on Windows (here)
# and Linux (over SSH), run the sim tests on both, then step the same world
# twice on each and compare fingerprints of its whole state (the
# `world_hash` example: an FNV-1a hash of World::snapshot_bytes() at
# checkpoints). Reports run-to-run determinism per platform, whether the
# two platforms agree, and the first checkpoint where they part.
#
#   pwsh scripts/crossplatform.ps1 [-Ref HEAD] [-LinuxHost planetsim-linux] [-HashArgs "5 2 150 15"]
#   pwsh scripts/crossplatform.ps1 -Quick      # level 4, 20 Myr, no tests (the pre-push hook)
#
# Exits 1 when anything differs or a test fails, so a hook can stop on it
# (scripts/hooks/pre-push, opt-in: git config core.hooksPath scripts/hooks).
#
# The Linux host needs a Rust toolchain in ~/.cargo (rustup, user-local).
# Only committed files are tested (git archive), so commit first.
# Each side keeps its build folder between runs (planetsim-check-target), so
# only the workspace crates rebuild; delete it to force a clean build. The
# Windows build goes through the build queue (scripts/cargo-queue.ps1).
param(
    [string]$Ref = "HEAD",
    [string]$LinuxHost = "planetsim-linux",
    [string]$HashArgs = "5 2 150 15",
    [switch]$Quick
)
$ErrorActionPreference = "Stop"
if ($Quick) { $HashArgs = "4 2 20 4" }
$runTests = if ($Quick) { "0" } else { "1" }
$repo = Split-Path -Parent $PSScriptRoot
$queue = Join-Path $PSScriptRoot "cargo-queue.ps1"
$work = Join-Path ([IO.Path]::GetTempPath()) "planetsim-check"
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $work | Out-Null
$target = Join-Path ([IO.Path]::GetTempPath()) "planetsim-check-target"
$tar = Join-Path $work "src.tar"
git -C $repo archive --format=tar $Ref -o $tar
Write-Host "ref: $(git -C $repo rev-parse --short $Ref)   world: $HashArgs"
$failed = $false

# Linux runs in the background while Windows builds. Windows OpenSSH, as the
# agents' own user (host planetsim-linux in ~/.ssh/config, agent key only;
# set up once by setup-linux-builder.ps1). -LinuxHost debian.schreiberia.org
# uses the owner's 1Password key instead.
$ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe"
$scp = "$env:SystemRoot\System32\OpenSSH\scp.exe"
$script = (Get-Content (Join-Path $PSScriptRoot "linux-check.sh") -Raw).Replace("`r`n", "`n")
$scriptFile = Join-Path $work "linux-check.sh"
[IO.File]::WriteAllText($scriptFile, $script)
& $scp -q -o BatchMode=yes $tar "${LinuxHost}:/tmp/planetsim-check.tar"
& $scp -q -o BatchMode=yes $scriptFile "${LinuxHost}:/tmp/linux-check.sh"
$job = Start-Job -ArgumentList $ssh, $LinuxHost, $HashArgs, $runTests {
    param($ssh, $h, $a, $t)
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    & $ssh -o BatchMode=yes $h "HASH_ARGS='$a' RUN_TESTS=$t bash /tmp/linux-check.sh" 2>&1
}

$src = Join-Path $work "src"
New-Item -ItemType Directory $src | Out-Null
# -m: stamp files with the current time, not the commit time. Cargo rebuilds
# when a source is newer than its last build, and commit times are older than
# any earlier build in the kept target folder.
tar -m -xf $tar -C $src
$env:CARGO_TARGET_DIR = $target
Push-Location $src
try {
    if (-not $Quick) {
        $tests = pwsh -NoProfile -File $queue test --release -p sim 2>&1 | Select-String -CaseSensitive "test result|FAILED|^error"
        $tests | ForEach-Object { "windows: $_" }
        # Case-sensitive: "0 failed" in every summary line is not a failure.
        if ($tests -cmatch "test result: FAILED|^error") { $failed = $true }
    }
    pwsh -NoProfile -File $queue -Brief build --release -p sim --example world_hash | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "world_hash build failed" }
    $argList = $HashArgs.Split(" ")
    $exe = Join-Path $target "release\examples\world_hash.exe"
    $w1 = @(& $exe @argList)
    $w2 = @(& $exe @argList)
} finally {
    Remove-Item Env:CARGO_TARGET_DIR
    Pop-Location
}
$wd = @(Compare-Object $w1 $w2).Count
"windows run-to-run differing checkpoints: $wd"
if ($wd) { $failed = $true }

$linux = Receive-Job $job -Wait
$linux | Where-Object { $_ -cmatch "test result|FAILED|differing|^error" } | ForEach-Object { "linux: $_" }
if ($linux -cmatch "test result: FAILED|^error|differing checkpoints: [1-9]") { $failed = $true }
$lin = @($linux | Where-Object { $_ -match "^\s*[\d.]+ Myr\s+[0-9a-f]{16}" })
if ($lin.Count -eq 0) {
    "linux: no checkpoints (build or run failed)"
    $failed = $true
} else {
    $diff = @(Compare-Object $w1 $lin)
    "windows vs linux differing checkpoints: $([int]($diff.Count / 2)) (of $($w1.Count))"
    if ($diff.Count -gt 0) {
        $failed = $true
        for ($i = 0; $i -lt [Math]::Min($w1.Count, $lin.Count); $i++) {
            if ($w1[$i] -ne $lin[$i]) {
                "first difference at checkpoint ${i}:"
                "  windows: $($w1[$i])"
                "  linux:   $($lin[$i])"
                break
            }
        }
    }
}
if ($failed) { "cross-platform check: FAILED"; exit 1 }
"cross-platform check: ok"
