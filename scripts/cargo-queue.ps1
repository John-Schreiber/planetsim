# Run cargo once a build slot is free, so builds from several sessions and
# worktrees take turns instead of all fighting for the CPU at once.
#
#   pwsh scripts/cargo-queue.ps1 fast-build
#   pwsh scripts/cargo-queue.ps1 -Brief fast-build     errors, warnings and the result line only
#   pwsh scripts/cargo-queue.ps1 -Brief lint
#   pwsh scripts/cargo-queue.ps1 test --profile fast -p app --features dev -- shader_tests
#   pwsh scripts/cargo-queue.ps1 -Status               the hold, the slots and the queued jobs
#   pwsh scripts/cargo-queue.ps1 -Hold <label> [-Timeout <min>] -- <command...>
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
# -Hold is for performance measurements only (frame timings, sim step
# timings, release perf runs): it waits for the running builds to finish,
# keeps every slot while <command> runs, and always lets go afterwards, also
# on error or Ctrl+C. Queued jobs wait meanwhile and say who holds the queue.
# A hold whose process died, or held longer than -Timeout minutes
# ($env:PLANETSIM_HOLD_MINUTES, default 30), is stale and ignored. Build the
# binaries first, through the queue without a hold; hold only the measuring.
# Tests, checks and builds never hold. Details: scripts/queue-hold.ps1.
#
# Editor checks (rust-analyzer) don't go through here and aren't queued.

# No param() block: PowerShell would bind cargo's own -p and swallow `--`.
# Run it with `pwsh -File` (as above), which passes every argument through;
# `& script.ps1` from inside PowerShell drops a bare `--`.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'queue-hold.ps1')

if ($args.Count -gt 0 -and $args[0] -eq '-Status') {
    Show-QueueStatus
    exit 0
}

if ($args.Count -gt 0 -and $args[0] -eq '-Hold') {
    $usage = 'usage: cargo-queue.ps1 -Hold <label> [-Timeout <minutes>] -- <command> [args...]'
    $rest = @($args | Select-Object -Skip 1)
    if ($rest.Count -lt 1 -or $rest[0] -eq '--') { Write-Error $usage; exit 2 }
    $label = $rest[0]
    $timeout = Get-HoldMinutes
    $i = 1
    if ($rest.Count -gt $i + 1 -and $rest[$i] -eq '-Timeout') { $timeout = [double]$rest[$i + 1]; $i += 2 }
    if ($rest.Count -le $i + 1 -or $rest[$i] -ne '--') { Write-Error $usage; exit 2 }
    $cmd = $rest[$i + 1]
    $cmdArgs = @($rest | Select-Object -Skip ($i + 2))
    $hold = $null
    $code = 1
    try {
        $hold = Enter-QueueHold -Label $label -TimeoutMinutes $timeout -Command "$cmd $cmdArgs"
        $env:PLANETSIM_QUEUE_HOLD = $hold.Id
        $global:LASTEXITCODE = 0
        & $cmd @cmdArgs
        $code = if ($?) { $LASTEXITCODE } else { if ($LASTEXITCODE) { $LASTEXITCODE } else { 1 } }
    } finally {
        Remove-Item Env:PLANETSIM_QUEUE_HOLD -ErrorAction SilentlyContinue
        Exit-QueueHold $hold
    }
    exit $code
}

$Brief = $args.Count -gt 0 -and $args[0] -eq '-Brief'
$CargoArgs = @(if ($Brief) { $args | Select-Object -Skip 1 } else { $args })
if (-not $CargoArgs) {
    Write-Error 'usage: cargo-queue.ps1 [-Brief] <cargo args...> | -Status | -Hold <label> [-Timeout <min>] -- <command...>'
    exit 2
}

try {
    Set-QueueJob 'waiting' "$CargoArgs"

    # Inside a hold (the holder's own command calling the queue), run at once:
    # the holder has every slot, and nothing else runs.
    $insideHold = $false
    if ($env:PLANETSIM_QUEUE_HOLD) {
        $h = Get-ActiveHold -Quiet
        $insideHold = $h -and $h.id -eq $env:PLANETSIM_QUEUE_HOLD
    }

    $slots = Get-QueueSlotCount
    $mutexes = @(0..($slots - 1) | ForEach-Object { [System.Threading.Mutex]::new($false, (Get-QueueSlotName $_)) })

    $held = $null
    $waited = $false
    $holdSeen = $null
    $start = Get-Date
    while (-not $insideHold -and $null -eq $held) {
        # A perf hold: wait without taking a slot, and say who holds it.
        $h = Get-ActiveHold
        if ($h) {
            if ($holdSeen -ne $h.id) {
                Write-Host "cargo-queue: queue held for a benchmark by $(Format-QueueHold $h); waiting..."
                $holdSeen = $h.id
                $waited = $true
            }
            Start-Sleep -Milliseconds 1000
            continue
        }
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
                $i = [System.Threading.WaitHandle]::WaitAny([System.Threading.WaitHandle[]]$mutexes, 2000)
                if ($i -ne [System.Threading.WaitHandle]::WaitTimeout) { $held = $mutexes[$i] }
            } catch [System.Threading.AbandonedMutexException] {
                $held = $mutexes[$_.Exception.MutexIndex]
            }
        }
        # A hold taken while we waited goes first: give the slot back to it.
        if ($held -and (Get-ActiveHold -Quiet)) { $held.ReleaseMutex(); $held = $null }
    }
    if ($waited) { Write-Host ("cargo-queue: got a slot after {0:n0} s" -f ((Get-Date) - $start).TotalSeconds) }
    Set-QueueJob 'running' "$CargoArgs"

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
        if ($held) { $held.ReleaseMutex() }
    }
} finally {
    Remove-QueueJob
}
exit $code
