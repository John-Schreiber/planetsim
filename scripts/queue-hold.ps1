# Build-queue hold, shared by cargo-queue.ps1 and the bench scripts. Dot-source
# it (`. $PSScriptRoot/queue-hold.ps1`); it defines functions only.
#
# A hold keeps every build slot busy while a benchmark measures, so no build
# from another session or worktree runs and skews the timings. It is taken
# only for perf measurement (frame timings, sim step timings, release perf
# runs), never for tests, checks or builds.
#
# How it works:
# - The hold file (hold.json in Get-QueueDir) says who holds the queue and
#   since when: label, PID, process start time, timeout. New queued jobs
#   read it and wait with one line saying so. It is created with an atomic
#   rename, so two benches can't both take it.
# - A background thread in the holder takes every slot mutex, waiting for
#   the builds already running to finish, and keeps them until the hold ends
#   or times out. Older copies of cargo-queue.ps1 in worktrees don't read
#   the hold file, but they still wait for a slot.
# - Stale holds: a hold whose process is gone, or older than its timeout
#   (PLANETSIM_HOLD_MINUTES, default 30), is ignored and removed by the next
#   job that sees it. The timeout counts from when the hold got every slot. The mutexes free themselves when the holder dies, and
#   the holder thread lets go of them at the timeout, so a crashed or stuck
#   bench never wedges the queue.
# - Inside a hold, PLANETSIM_QUEUE_HOLD is set to the hold's id; a
#   cargo-queue.ps1 run with that id runs cargo at once without a slot, so a
#   bench can still call the queue without waiting for itself.

function Get-QueueDir {
    $d = Join-Path $env:LOCALAPPDATA 'planetsim\cargo-queue'
    if (-not (Test-Path $d)) { New-Item -ItemType Directory -Force $d | Out-Null }
    $d
}

function Get-QueueSlotCount {
    if ($env:PLANETSIM_BUILD_SLOTS) { [int]$env:PLANETSIM_BUILD_SLOTS } else { 2 }
}

function Get-QueueSlotName([int]$i) { "Local\planetsim-cargo-slot-$i" }

function Get-HoldMinutes {
    if ($env:PLANETSIM_HOLD_MINUTES) { [double]$env:PLANETSIM_HOLD_MINUTES } else { 30 }
}

# Times are stored as Unix milliseconds: ConvertFrom-Json turns ISO strings
# into DateTimes and loses their kind on the way back.
function Get-NowMs { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
function ConvertFrom-Ms($ms) {
    if ($ms -is [datetime]) { return $ms.ToLocalTime() }
    $n = 0L
    if (-not [long]::TryParse("$ms", [ref]$n)) { return Get-Date }
    [DateTimeOffset]::FromUnixTimeMilliseconds($n).LocalDateTime
}

# Start time of process $Id in Unix ms; 0 when it is alive but the time
# can't be read; $null when there is no such process.
function Get-ProcessStartMs([int]$Id) {
    try {
        $p = Get-Process -Id $Id -ErrorAction Stop
    } catch { return $null }
    try { ([DateTimeOffset]$p.StartTime).ToUnixTimeMilliseconds() } catch { 0 }
}

# True when process $Id is alive and is the same process that started at
# $StartMs (a reused PID has a different start time).
function Test-QueueProcess([int]$Id, $StartMs) {
    $s = Get-ProcessStartMs $Id
    if ($null -eq $s) { return $false }
    $want = 0L
    if ($s -eq 0 -or -not [long]::TryParse("$StartMs", [ref]$want)) { return $true }
    [math]::Abs($s - $want) -lt 2000
}

function Get-HoldPath { Join-Path (Get-QueueDir) 'hold.json' }

# The hold file as an object, or $null when there is none. A file that
# can't be read is reported as held (it may be mid-replace) unless it is
# over a minute old, when it is taken as corrupt and removed.
function Read-QueueHold {
    $path = Get-HoldPath
    if (-not (Test-Path $path)) { return $null }
    try {
        return (Get-Content -Raw $path -ErrorAction Stop | ConvertFrom-Json)
    } catch {
        try {
            $age = (Get-Date) - (Get-Item $path -ErrorAction Stop).LastWriteTime
        } catch { return $null }
        if ($age.TotalSeconds -gt 60) {
            Remove-Item $path -ErrorAction SilentlyContinue
            return $null
        }
        return [pscustomobject]@{ id = 'unreadable'; label = '?'; pid = 0; started = (Get-NowMs); timeout_min = 1; unreadable = $true }
    }
}

# Why hold $h is stale, or $null when it is live.
function Get-HoldStaleReason($h) {
    if ($h.unreadable) { return $null }
    if (-not (Test-QueueProcess $h.pid $h.process_start)) { return "its process $($h.pid) is gone" }
    # The timeout runs from when the hold got every slot (the holder thread
    # lets go then too). Waiting for the running builds may take up to twice
    # as long again.
    $limit = [double]$h.timeout_min
    if ($h.acquired) { $from = $h.acquired } else { $from = $h.started; $limit *= 2 }
    $age = [timespan]::FromMilliseconds((Get-NowMs) - [long]$from)
    if ($age.TotalMinutes -gt $limit) {
        $verb = if ($h.acquired) { 'held' } else { 'waited for slots' }
        return ("{0} {1:n1} min, past its {2} min limit" -f $verb, $age.TotalMinutes, $limit)
    }
    $null
}

# Remove the hold file if it still holds hold $Id.
function Remove-QueueHoldFile([string]$Id) {
    $path = Get-HoldPath
    $h = Read-QueueHold
    if ($h -and $h.id -eq $Id) { Remove-Item $path -ErrorAction SilentlyContinue }
}

# The live hold, or $null. A stale hold is removed, with one line saying why.
function Get-ActiveHold([switch]$Quiet) {
    $h = Read-QueueHold
    if (-not $h) { return $null }
    $why = Get-HoldStaleReason $h
    if ($why) {
        if (-not $Quiet) { Write-Host "cargo-queue: ignoring stale hold '$($h.label)' ($why); removed it" }
        Remove-QueueHoldFile $h.id
        return $null
    }
    $h
}

function Format-QueueHold($h) {
    $since = ConvertFrom-Ms $h.started
    $age = (Get-Date) - $since
    "'{0}' (pid {1}, since {2:HH:mm:ss}, {3:n0} min ago, {4})" -f $h.label, $h.pid, $since, $age.TotalMinutes, $h.state
}

# Jobs register themselves (jobs/<pid>.json) so the status shows the queue.
function Set-QueueJob([string]$State, [string]$Command) {
    $dir = Join-Path (Get-QueueDir) 'jobs'
    if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    $file = Join-Path $dir "$PID.json"
    if (-not $script:QueueJobSince) { $script:QueueJobSince = Get-NowMs }
    [ordered]@{
        pid           = $PID
        process_start = Get-ProcessStartMs $PID
        state         = $State
        since         = $script:QueueJobSince
        cwd           = (Get-Location).Path
        command       = $Command
    } | ConvertTo-Json -Compress | Set-Content -Path $file -ErrorAction SilentlyContinue
}

function Remove-QueueJob {
    Remove-Item (Join-Path (Get-QueueDir) "jobs\$PID.json") -ErrorAction SilentlyContinue
}

function Get-QueueJobs {
    $dir = Join-Path (Get-QueueDir) 'jobs'
    if (-not (Test-Path $dir)) { return @() }
    foreach ($f in Get-ChildItem $dir -Filter '*.json') {
        try { $j = Get-Content -Raw $f.FullName | ConvertFrom-Json } catch { continue }
        if (Test-QueueProcess $j.pid $j.process_start) { $j } else { Remove-Item $f.FullName -ErrorAction SilentlyContinue }
    }
}

# Take the hold: wait for any other live hold, write the hold file, then wait
# until the builds already running finish and every slot is ours. Returns a
# handle for Exit-QueueHold; call that in a finally block.
function Enter-QueueHold([string]$Label, [double]$TimeoutMinutes = (Get-HoldMinutes), [string]$Command = '') {
    $id = [guid]::NewGuid().ToString('N')
    $path = Get-HoldPath
    $tmp = "$path.$id.tmp"
    $rec = [ordered]@{
        id            = $id
        label         = $Label
        pid           = $PID
        process_start = Get-ProcessStartMs $PID
        started       = Get-NowMs
        timeout_min   = $TimeoutMinutes
        state         = 'waiting for running builds'
        cwd           = (Get-Location).Path
        command       = $Command
    }
    $rec | ConvertTo-Json | Set-Content $tmp
    $seen = $null
    while ($true) {
        try {
            [System.IO.File]::Move($tmp, $path)
            break
        } catch {
            $h = Get-ActiveHold
            if ($h) {
                if ($seen -ne $h.id) {
                    Write-Host "cargo-queue: queue already held by $(Format-QueueHold $h); waiting..."
                    $seen = $h.id
                }
                Start-Sleep -Milliseconds 1000
            }
        }
    }

    $ok = $false
    $done = $null
    try {
        $handle = Start-QueueHoldThread $id $Label $TimeoutMinutes $rec $tmp $path
        $done = $handle.Done
        $ok = $true
        $handle
    } finally {
        # Ctrl+C or an error before the caller has the handle: undo here.
        if (-not $ok) {
            if ($done) { [void]$done.Set() }
            Remove-QueueHoldFile $id
            Remove-Item $tmp -ErrorAction SilentlyContinue
        }
    }
}

function Start-QueueHoldThread($id, $Label, $TimeoutMinutes, $rec, $tmp, $path) {
    $n = [math]::Max((Get-QueueSlotCount), 8)   # covers jobs run with a larger PLANETSIM_BUILD_SLOTS
    $names = @(0..($n - 1) | ForEach-Object { Get-QueueSlotName $_ })
    $acquired = [System.Threading.ManualResetEvent]::new($false)
    $done = [System.Threading.ManualResetEvent]::new($false)
    $ps = [powershell]::Create()
    [void]$ps.AddScript({
        param($names, $acquired, $done, $ms)
        $got = [System.Collections.Generic.List[System.Threading.Mutex]]::new()
        try {
            foreach ($name in $names) {
                $m = [System.Threading.Mutex]::new($false, $name)
                try {
                    $i = [System.Threading.WaitHandle]::WaitAny([System.Threading.WaitHandle[]]@($m, $done))
                } catch [System.Threading.AbandonedMutexException] {
                    $i = 0   # the last holder died; the slot is ours
                }
                if ($i -ne 0) { return }   # hold ended before we had every slot
                $got.Add($m)
            }
            [void]$acquired.Set()
            [void]$done.WaitOne([int]$ms)   # false on timeout: let the queue go anyway
        } finally {
            foreach ($m in $got) { $m.ReleaseMutex(); $m.Dispose() }
        }
    }).AddArgument($names).AddArgument($acquired).AddArgument($done).AddArgument([int]($TimeoutMinutes * 60000))
    $async = $ps.BeginInvoke()
    $handle = [pscustomobject]@{
        Id = $id; Label = $Label; Done = $done; Acquired = $acquired; PS = $ps; Async = $async
        Since = Get-Date; AcquiredAt = $null; TimeoutMinutes = $TimeoutMinutes
    }

    $t0 = Get-Date
    $told = $false
    $ok = $false
    try {
        while (-not $acquired.WaitOne(500)) {
            if ($async.IsCompleted) { throw "cargo-queue: hold thread failed: $($ps.Streams.Error)" }
            if (-not $told) {
                $running = @(Get-QueueJobs | Where-Object { $_.state -eq 'running' })
                $what = if ($running) { ($running | ForEach-Object { "pid $($_.pid): cargo $($_.command)" }) -join '; ' } else { 'a build' }
                Write-Host "cargo-queue: hold '$Label': waiting for running builds to finish ($what)..."
                $told = $true
            }
        }
        $ok = $true
    } finally {
        if (-not $ok) { [void]$done.Set() }
    }
    $handle.AcquiredAt = Get-Date
    $rec.state = 'held'
    $rec.acquired = Get-NowMs
    $rec | ConvertTo-Json | Set-Content $tmp
    if ((Read-QueueHold).id -eq $id) { [System.IO.File]::Move($tmp, $path, $true) } else { Remove-Item $tmp -ErrorAction SilentlyContinue }
    if ($told) { Write-Host ("cargo-queue: hold '{0}' taken after {1:n0} s" -f $Label, ((Get-Date) - $t0).TotalSeconds) }
    else { Write-Host "cargo-queue: hold '$Label' taken; builds wait until it ends" }
    $handle
}

function Exit-QueueHold($Handle) {
    if (-not $Handle) { return }
    [void]$Handle.Done.Set()
    [void]$Handle.Async.AsyncWaitHandle.WaitOne(5000)
    $Handle.PS.Dispose()
    Remove-QueueHoldFile $Handle.Id
    Remove-Item "$(Get-HoldPath).$($Handle.Id).tmp" -ErrorAction SilentlyContinue
    $mins = if ($Handle.AcquiredAt) { ((Get-Date) - $Handle.AcquiredAt).TotalMinutes } else { 0 }
    if ($mins -gt $Handle.TimeoutMinutes) {
        Write-Warning ("hold '{0}' held {1:n1} min, past its {2} min timeout; builds may have run during the end of it (set PLANETSIM_HOLD_MINUTES or -Timeout)" -f $Handle.Label, $mins, $Handle.TimeoutMinutes)
    } else {
        Write-Host ("cargo-queue: hold '{0}' released after {1:n0} s" -f $Handle.Label, ((Get-Date) - $Handle.Since).TotalSeconds)
    }
}

function Show-QueueStatus {
    $n = Get-QueueSlotCount
    $h = Read-QueueHold
    if ($h) {
        $why = Get-HoldStaleReason $h
        if ($why) { Write-Host "hold:  stale $(Format-QueueHold $h): $why" }
        else { Write-Host "hold:  $(Format-QueueHold $h)"; if ($h.command) { Write-Host "       running: $($h.command)" } }
    } else {
        Write-Host 'hold:  none'
    }
    $busy = 0
    for ($i = 0; $i -lt $n; $i++) {
        $m = [System.Threading.Mutex]::new($false, (Get-QueueSlotName $i))
        $free = $false
        try { $free = $m.WaitOne(0) } catch [System.Threading.AbandonedMutexException] { $free = $true }
        if ($free) { $m.ReleaseMutex() } else { $busy++ }
        $m.Dispose()
    }
    Write-Host "slots: $busy of $n busy"
    $jobs = @(Get-QueueJobs | Sort-Object since)
    if (-not $jobs) { Write-Host 'jobs:  none queued or running (through this version of the queue)'; return }
    Write-Host 'jobs:'
    foreach ($j in $jobs) {
        $since = ConvertFrom-Ms $j.since
        Write-Host ("  {0,-8} pid {1,-6} since {2:HH:mm:ss}  cargo {3}  ({4})" -f $j.state, $j.pid, $since, $j.command, $j.cwd)
    }
}
