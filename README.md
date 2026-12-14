# MultiVPN

A sleek, minimalist, obsidian-dark desktop VPN client written in Rust that unifies **Mullvad VPN** and **Private Internet Access (PIA)** into one Mullvad-inspired interface with zero-dependency Linux kernel WireGuard, 1-click split tunneling, and a persistent background daemon.

## Features

- **Multi-Provider & Multi-Account Support**: Sign into multiple Mullvad accounts (16-digit account number, WireGuard device registration, key rotation, and one-click device removal/kick) and multiple PIA accounts (username/password, auto-refreshing 24h tokens, ephemeral WireGuard `/addKey` with pinned RSA-4096 CA) simultaneously. Only authenticated providers appear in your server list.
- **Unified Server Catalog**: Merges all active Mullvad and PIA WireGuard servers into one searchable, collapsible `Country -> City -> Server` hierarchy (`All | Mullvad | PIA`), with favorites and weighted-random country/city selection.
- **Zero-Dependency Kernel WireGuard**: Configures Linux kernel WireGuard directly via a pure-Rust Generic Netlink (`NETLINK_GENERIC`) driver — no `wg` or `wg-quick` CLI tools required.
- **Zero-Prompt Background Daemon (`systemd`)**: Install `multivpn.service` in one click from **Settings → Background Service** (`multivpn --daemon` on `/run/multivpn/daemon.sock`) to eliminate repeated `pkexec` password prompts forever. Falls back automatically to an on-demand `pkexec` helper if the service is not installed.
- **Easy Split Tunneling (Linux cgroup v2 + `nftables`)**:
  - 1-click searchable picker for installed desktop applications (`.desktop`) and running processes
  - **Launch Bypassed** button to start an app directly outside the VPN tunnel
  - Custom process names and IP/CIDR bypass rules, updated live without reconnecting
- **Privacy & Real Exit IP**:
  - Resolves and displays your real public exit IP (`Out`), local WireGuard tunnel IP (`In`), and WireGuard endpoint (`Entry`)
  - **Hide IPs (Privacy Mode)** masks all IP addresses with crisp dots (`●●●.●●●.●●●.●●●`), toggleable from Settings or directly via the eye icon on the Dashboard Tunnel card
- **Customizable Appearance**:
  - 4 obsidian Dashboard backgrounds: **World Map** (with live pulsing server location beacon), **Ambient Glow**, **Topo Grid**, and **Pure Obsidian**
  - 5 accent themes (`Emerald`, `Ocean Blue`, `Mullvad Gold`, `Violet`, `Crimson`)
  - Per-field Tunnel card customization (Handshake/Uptime, In IP, Public Out IP, Entry IP, Live RX/TX Speed, Total Data)
- **Leak Protection**:
  - `fwmark 51820` policy routing (`suppress_prefixlength 0`)
  - Automatic DNS via `systemd-resolved` (`resolvectl`) or `/etc/resolv.conf` backup/restore
  - Optional `nftables` Kill Switch with Local Network (LAN) allowlist
  - Automatic IPv6 leak blocking on IPv4-only tunnels (PIA)
  - Mullvad content-blocking DNS presets (Ads / Trackers / Malware) & custom DNS
- **WireGuard `.conf` Export**: Generate and copy standard `wg-quick` configs for any selected Mullvad or PIA server.

## Workspace Layout

- `crates/multivpn-core` — Mullvad & PIA API clients, embedded PIA CA certificate, X25519 WireGuard crypto, public exit IP resolver, unified server catalog, and `0600` state store (`~/.config/multivpn/state.json`).
- `crates/multivpn-tunnel` — Pure-Rust Linux Generic Netlink WireGuard driver, policy routing, DNS, `nftables` kill switch + cgroup v2 split tunneling, `systemd` background daemon, and `pkexec` helper IPC.
- `crates/multivpn-app` — Obsidian-dark `eframe/egui` desktop GUI, installed-app scanner, and CLI entrypoints.

## Building & Running

```bash
# Build release binary
cargo build --release

# Launch the desktop app
./target/release/multivpn

# Optional: install the persistent systemd daemon from CLI (or 1-click inside Settings)
sudo ./target/release/multivpn --install-service

# List all live Mullvad + PIA servers from the terminal
./target/release/multivpn --list-servers
```

## Runtime Requirements (Linux)

- Linux kernel with WireGuard (`CONFIG_WIREGUARD=m` or `y`) and unified cgroup v2 (`/sys/fs/cgroup`)
- `ip` (`iproute2`), `nft` (`nftables`, for Kill Switch / IPv6 leak protection / Split Tunneling), `pkexec` (`polkit`), `systemctl` (`systemd`, for persistent daemon), and optionally `resolvectl` (`systemd-resolved`)
