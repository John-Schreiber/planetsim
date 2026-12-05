# Grow the D: build drive (the Dev Drive VHDX) and its volume.
#
#   pwsh scripts/grow-build-drive.ps1 -SizeGB 150      (as administrator)
#
# D: is C:\Users\bzbb4\rusty.vhdx, a ReFS Dev Drive. The file only takes the
# space it has written, so a bigger maximum costs nothing on C: until builds
# fill it. Growing the file needs the disk detached for a moment, so this
# stops sccache and refuses to run while cargo or rustc is running. It then
# raises sccache's size limit to 30% of the drive (or -CacheGB).

param(
    [Parameter(Mandatory = $true)][int]$SizeGB,
    [string]$Vhdx = 'C:\Users\bzbb4\rusty.vhdx',
    [string]$Drive = 'D',
    # sccache's size limit after growing; default 30% of the drive.
    [int]$CacheGB = 0
)

$ErrorActionPreference = 'Stop'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Run this from an administrator PowerShell.' }
if (-not (Test-Path $Vhdx)) { throw "$Vhdx not found" }

$busy = Get-Process cargo, rustc, rust-analyzer -ErrorAction SilentlyContinue
if ($busy) { throw "Stop builds first (and close editors' rust-analyzer): $(($busy | ForEach-Object Name | Sort-Object -Unique) -join ', ')" }

$current = (Get-Partition -DriveLetter $Drive | Get-Disk).Size
if ($SizeGB * 1GB -le $current) { throw ("{0}: is already {1:n0} GB" -f $Drive, ($current / 1GB)) }

sccache --stop-server 2>$null | Out-Null

$mb = $SizeGB * 1024
$script = Join-Path $env:TEMP 'grow-build-drive.txt'
@"
select vdisk file="$Vhdx"
detach vdisk
expand vdisk maximum=$mb
attach vdisk
"@ | Set-Content $script -Encoding ascii
diskpart /s $script
if ($LASTEXITCODE -ne 0) { throw 'diskpart failed (see above); the disk may need re-attaching: diskpart, select vdisk file=..., attach vdisk' }
Remove-Item $script

# The letter comes back on attach; give the volume a moment, then extend it.
Start-Sleep -Seconds 3
Update-HostStorageCache
$max = (Get-PartitionSupportedSize -DriveLetter $Drive).SizeMax
Resize-Partition -DriveLetter $Drive -Size $max

# Grow sccache's limit with the drive: -CacheGB, or 30% of the new size
# (never below the current limit). sccache reads it when its server next
# starts, which the next build does (the server was stopped above).
$config = Join-Path $env:APPDATA 'Mozilla\sccache\config\config'
if (Test-Path $config) {
    $text = Get-Content $config -Raw
    $old = if ($text -match '(?m)^size\s*=\s*(\d+)') { [int64]$Matches[1] } else { 0 }
    $new = if ($CacheGB) { [int64]$CacheGB * 1GB } else { [int64]($max * 0.3) }
    if ($CacheGB -or $new -gt $old) {
        $text = if ($old) { $text -replace '(?m)^size\s*=\s*\d+', "size = $new" } else { $text.TrimEnd() + "`nsize = $new`n" }
        Set-Content $config $text -NoNewline -Encoding utf8NoBOM
        Write-Host ("sccache limit: {0:n1} -> {1:n1} GiB ({2})" -f ($old / 1GB), ($new / 1GB), $config)
    }
} else {
    Write-Warning "sccache config not found at $config; limit unchanged"
}

Get-Volume -DriveLetter $Drive | Format-Table DriveLetter, FileSystemLabel, @{n = 'SizeGB'; e = { [math]::Round($_.Size / 1GB, 1) } }, @{n = 'FreeGB'; e = { [math]::Round($_.SizeRemaining / 1GB, 1) } } -AutoSize
