# One-time: give agents their own login on the Linux build box, so the
# cross-platform check (crossplatform.ps1) runs unattended without the
# owner's 1Password key. Run it yourself, in a terminal, once the box is up
# and 1Password is unlocked; it asks for your sudo password on the box.
#
#   pwsh scripts/setup-linux-builder.ps1 [-LinuxHost debian.schreiberia.org]
#
# It copies setup-linux-builder.sh over with your key and runs it with sudo:
# a user `planetsim` (no sudo, no docker), the agent's public key
# (~/.ssh/planetsim-builder.pub) restricted to commands, and Rust at the
# same version as here. Agents then reach it as the `planetsim-linux` host
# in ~/.ssh/config, which uses only the agent key.
param([string]$LinuxHost = "debian.schreiberia.org")
$ErrorActionPreference = "Stop"
$ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe"
$scp = "$env:SystemRoot\System32\OpenSSH\scp.exe"
$pub = (Get-Content (Join-Path $HOME ".ssh/planetsim-builder.pub") -Raw).Trim()
$rust = ((rustc --version) -split ' ')[1]
& $scp -q (Join-Path $PSScriptRoot "setup-linux-builder.sh") "${LinuxHost}:/tmp/setup-linux-builder.sh"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
& $ssh -t $LinuxHost "sudo bash /tmp/setup-linux-builder.sh '$pub' $rust; rm -f /tmp/setup-linux-builder.sh"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# Check the agent's own login works (no 1Password involved).
& $ssh -o BatchMode=yes planetsim-linux 'echo agent login ok: $(whoami)@$(hostname); ~/.cargo/bin/rustc --version'
