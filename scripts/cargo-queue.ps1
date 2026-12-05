# Run cargo once a build slot is free, so builds from several sessions and
# worktrees take turns instead of all fighting for the CPU at once.
#
#   pwsh scripts/cargo-queue.ps1 fast-build
#   pwsh scripts/cargo-queue.ps1 -Brief fast-build     errors, warnings and the result line only
#   pwsh scripts/cargo-queue.ps1 -Brief lint
#   pwsh scripts/cargo-queue.ps1 test --profile fast -p app --features dev -- shader_tests
#
# Everything after the switches goes to cargo unchanged. Slots are machine-wide
# (every checkout and worktree shares them): $env:PLANETSIM_BUILD_SLOTS, or
# 2 by default. A slot is a named mutex, so Windows frees it when the process
# holding it dies; a killed build never leaves the queue stuck.
#
# -Brief replaces the usual `cargo ... 2>&1 | grep -E "^(error|warning"`: it
# prints each error and warning with its location lines, then cargo's last
# line (Finished / error: could not compile / test result). The exit code is
# cargo's.
#
# Editor checks (rust-analyzer) don't go through here and aren't queued.

# No param() block: PowerShell would bind cargo's own -p and swallow `--`.
# Run it with `pwsh -File` (as above), which passes every argument through;
# `& script.ps1` from inside PowerShell drops a bare `--`.
$ErrorActionPreference = 'Stop'
$Brief = $args.Count -gt 0 -and $args[0] -eq '-Brief'
$CargoArgs = @(if ($Brief) { $args | Select-Object -Skip 1 } else { $args })
if (-not $CargoArgs) {
    Write-Error 'usage: cargo-queue.ps1 [-Brief] <cargo args...>'
    exit 2
}

$slots = if ($env:PLANETSIM_BUILD_SLOTS) { [int]$env:PLANETSIM_BUILD_SLOTS } else { 2 }
$mutexes = @(0..($slots - 1) | ForEach-Object { [System.Threading.Mutex]::new($false, "Local\planetsim-cargo-slot-$_") })

$held = $null
$waited = $false
$start = Get-Date
while ($null -eq $held) {
    foreach ($m in $mutexes) {
        try {
            if ($m.WaitOne(0)) { $held = $m; break }
        } catch [System.Threading.AbandonedMutexException] {
            # The last holder died without releasing; the slot is ours now.
            $held = $m; break
        }
    }
    if ($null -eq $held) {
        if (-not $waited) {
            Write-Host "cargo-queue: all $slots build slots busy; waiting..."
            $waited = $true
        }
        try {
            $i = [System.Threading.WaitHandle]::WaitAny([System.Threading.WaitHandle[]]$mutexes, 5000)
            if ($i -ne [System.Threading.WaitHandle]::WaitTimeout) { $held = $mutexes[$i] }
        } catch [System.Threading.AbandonedMutexException] {
            $held = $mutexes[$_.Exception.MutexIndex]
        }
    }
}
if ($waited) { Write-Host ("cargo-queue: got a slot after {0:n0} s" -f ((Get-Date) - $start).TotalSeconds) }

try {
    if ($Brief) {
        $keep = 0
        $last = ''
        & cargo @CargoArgs 2>&1 | ForEach-Object {
            $line = "$_"
            if ($line -match '^(error|warning)(\[|:)') {
                $keep = 1
            } elseif ($keep -and ($line -match '^\s*$')) {
                $keep = 0
                Write-Host ''
            }
            if ($keep) { Write-Host $line }
            if (-not $keep -and ($line -match '^\s*(Finished|test result:)')) {
                Write-Host $line
            }
            if ($line -notmatch '^\s*$') { $last = $line }
        }
        $code = $LASTEXITCODE
        if ($code -ne 0 -and $last -and -not $keep) { Write-Host $last }
    } else {
        & cargo @CargoArgs
        $code = $LASTEXITCODE
    }
} finally {
    $held.ReleaseMutex()
}
exit $code
