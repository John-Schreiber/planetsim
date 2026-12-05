#!/usr/bin/env bash
# One-time setup of the Linux build box for agents (run as root, via
# setup-linux-builder.ps1). Creates an unprivileged user `planetsim` that
# only the agent key (~/.ssh/planetsim-builder on Windows) can log in as,
# so unattended Linux checks don't need the owner's key or 1Password.
#
#   sudo bash setup-linux-builder.sh "<public key line>" <rust version>
#
# The user has no sudo and is NOT in the docker group (that group is
# root-equivalent). The key is `restrict`ed: commands only, no port, agent
# or X11 forwarding, no pty. Rust is installed for that user alone, pinned
# to the Windows toolchain's version so both sides build with the same
# compiler. Safe to re-run. To undo: `sudo userdel -r planetsim`.
set -euo pipefail
key="$1"
rust="${2:-stable}"
user=planetsim

if ! id "$user" >/dev/null 2>&1; then
    adduser --disabled-password --gecos "planetsim agent builds" "$user"
fi
home=$(getent passwd "$user" | cut -d: -f6)
install -d -m 700 -o "$user" -g "$user" "$home/.ssh"
line="restrict $key"
touch "$home/.ssh/authorized_keys"
grep -qxF "$line" "$home/.ssh/authorized_keys" || echo "$line" >> "$home/.ssh/authorized_keys"
chown "$user:$user" "$home/.ssh/authorized_keys"
chmod 600 "$home/.ssh/authorized_keys"

sudo -u "$user" -H bash -c "
    set -e
    if [ ! -x \"\$HOME/.cargo/bin/rustup\" ]; then
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain '$rust'
    else
        \"\$HOME/.cargo/bin/rustup\" toolchain install '$rust' --profile minimal
        \"\$HOME/.cargo/bin/rustup\" default '$rust'
    fi
    \"\$HOME/.cargo/bin/rustc\" --version
"
echo "ready: ssh $user@$(hostname -f) works with the planetsim-builder key"
