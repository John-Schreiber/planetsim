# Cross-platform check: build one git ref on Windows (here) and Linux (over
# SSH), run the sim tests on both, run the life example twice on each, and
# compare. Reports run-to-run determinism per platform and whether the two
# platforms agree.
#
#   pwsh scripts/crossplatform.ps1 [-Ref HEAD] [-LinuxHost debian.schreiberia.org] [-LifeArgs "5 2 150"]
#
# The Linux host needs a Rust toolchain in ~/.cargo (rustup, user-local).
# Only committed files are tested (git archive), so commit first.
# Each side keeps its build folder between runs (planetsim-check-target), so
# only the workspace crates rebuild; delete it to force a clean build.
param(
    [string]$Ref = "HEAD",
    [string]$LinuxHost = "debian.schreiberia.org",
    [string]$LifeArgs = "5 2 150"
)
$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$work = Join-Path ([IO.Path]::GetTempPath()) "planetsim-check"
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $work | Out-Null
$target = Join-Path ([IO.Path]::GetTempPath()) "planetsim-check-target"
$tar = Join-Path $work "src.tar"
git -C $repo archive --format=tar $Ref -o $tar
Write-Host "ref: $(git -C $repo rev-parse --short $Ref)"

# Linux runs in the background while Windows builds.
$script = (Get-Content (Join-Path $PSScriptRoot "linux-check.sh") -Raw).Replace("`r`n", "`n")
$scriptFile = Join-Path $work "linux-check.sh"
[IO.File]::WriteAllText($scriptFile, $script)
scp -q -o BatchMode=yes $tar "${LinuxHost}:/tmp/planetsim-check.tar"
scp -q -o BatchMode=yes $scriptFile "${LinuxHost}:/tmp/linux-check.sh"
$job = Start-Job -ArgumentList $LinuxHost, $LifeArgs {
    param($h, $a)
    # The Linux side prints UTF-8 (±, ›); decode it as such.
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    ssh -o BatchMode=yes $h "LIFE_ARGS='$a' bash /tmp/linux-check.sh" 2>&1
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
    cargo test --release -p sim 2>&1 | Select-String "test result|FAILED|panicked" | ForEach-Object { "windows: $_" }
    cargo build --release -p sim --example life 2>&1 | Select-Object -Last 1 | Out-Null
    $argList = $LifeArgs.Split(" ")
    $life = Join-Path $target "release\examples\life.exe"
    $w1 = & $life @argList | Where-Object { $_ -notmatch "wall|share" }
    $w2 = & $life @argList | Where-Object { $_ -notmatch "wall|share" }
} finally {
    Remove-Item Env:CARGO_TARGET_DIR
    Pop-Location
}
"windows run-to-run differing lines: $(@(Compare-Object $w1 $w2).Count)"

$linux = Receive-Job $job -Wait
$linux | Where-Object { $_ -match "test result|FAILED|panicked|differing" } | ForEach-Object { "linux: $_" }
$lin = $linux | Where-Object { $_ -notmatch "test result|FAILED|panicked|differing|Finished|Compiling|^error" }
$diff = @(Compare-Object $w1 $lin)
"windows vs linux differing lines: $($diff.Count) (of $($w1.Count) each)"
if ($diff.Count -gt 0) {
    # First line where they part ways.
    for ($i = 0; $i -lt [Math]::Min($w1.Count, $lin.Count); $i++) {
        if ($w1[$i] -ne $lin[$i]) {
            "first difference at line ${i}:"
            "  windows: $($w1[$i])"
            "  linux:   $($lin[$i])"
            break
        }
    }
}
