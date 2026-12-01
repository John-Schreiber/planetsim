# Cross-platform check: build one git ref on Windows (here) and Linux (over
# SSH), run the sim tests on both, run the life example twice on each, and
# compare. Reports run-to-run determinism per platform and whether the two
# platforms agree.
#
#   pwsh scripts/crossplatform.ps1 [-Ref HEAD] [-LinuxHost debian.schreiberia.org] [-LifeArgs "5 2 150"]
#
# The Linux host needs a Rust toolchain in ~/.cargo (rustup, user-local).
# Only committed files are tested (git archive), so commit first.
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
tar -xf $tar -C $src
Push-Location $src
try {
    cargo test --release -p sim 2>&1 | Select-String "test result|FAILED|panicked" | ForEach-Object { "windows: $_" }
    cargo build --release -p sim --example life 2>&1 | Select-Object -Last 1 | Out-Null
    $argList = $LifeArgs.Split(" ")
    $w1 = & .\target\release\examples\life.exe @argList | Where-Object { $_ -notmatch "wall|share" }
    $w2 = & .\target\release\examples\life.exe @argList | Where-Object { $_ -notmatch "wall|share" }
} finally {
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
