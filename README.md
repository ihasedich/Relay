<p align="center">
  <img src="assets/banner.svg" alt="Relay" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/ihasedich/Relay/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/ihasedich/Relay/ci.yml?style=flat-square&logo=githubactions&logoColor=white&label=CI&color=2CC873" alt="CI" />
  </a>
  <img src="https://img.shields.io/badge/Rust-1.80%2B-F74C00?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/WireGuard-Mullvad%20%7C%20PIA%20%7C%20Proton-8A6EFF?style=flat-square&logo=wireguard&logoColor=white" alt="WireGuard" />
  <img src="https://img.shields.io/badge/Linux%20%7C%20macOS%20%7C%20Windows-449CF8?style=flat-square" alt="Platforms" />
</p>

<p align="center">
  Native WireGuard desktop client for <b>Mullvad</b>, <b>Private Internet Access</b>, and <b>Proton VPN</b>.
</p>

---

## Features

- **Unified server browser** — Mullvad, PIA, and Proton VPN WireGuard relays in one searchable list
- **Live ping & auto-connect** — Real-time server latency badges, ping sorting, and 1-click fastest server connect
- **Multi-account** — Multiple Mullvad (with device kick), PIA, and Proton (SRP + 2FA) accounts
- **Split tunneling & kill switch** — Per-app and IP/CIDR exclusions + IPv6 leak protection
- **Zero-prompt daemon** — 1-click background service (`systemd` / `launchd` / Task Scheduler)
- **Customizable UI** — 5 accent themes, 4 backgrounds, and IP masking

---

## Install

### Linux

<details open>
<summary><b>Dependencies</b></summary>

```bash
# Arch / CachyOS
sudo pacman -S --needed base-devel rust pkgconf nftables iproute2 libxkbcommon wayland gtk3

# Ubuntu / Debian
sudo apt install -y build-essential pkg-config nftables iproute2 \
  libxkbcommon-dev libwayland-dev libgtk-3-dev libxcb-render0-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev

# Fedora
sudo dnf install -y gcc pkg-config nftables iproute \
  libxkbcommon-devel wayland-devel gtk3-devel mesa-libGL-devel
```

</details>

```bash
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --bin relay
sudo install -Dm755 target/release/relay /usr/local/bin/relay
sudo /usr/local/bin/relay --install-service
relay
```

### macOS

```zsh
brew install wireguard-go rust
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --bin relay
sudo mkdir -p /usr/local/bin
sudo install -m 755 target/release/relay /usr/local/bin/relay
sudo /usr/local/bin/relay --install-service
relay
```

### Windows

```powershell
winget install WireGuard.WireGuard Rustlang.Rustup
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --bin relay
.\target\release\relay.exe
```

> Enable the background service in **Settings → General → Background daemon** (or run `relay.exe --install-service` as Administrator).

---

## Platform Backends

| | Linux | macOS | Windows |
| :--- | :--- | :--- | :--- |
| **Tunnel** | Netlink WireGuard (`relay0`) | `wireguard-go` + UAPI | WireGuardNT |
| **Daemon** | `systemd` | `launchd` | Task Scheduler |
| **Kill Switch** | `nftables` | `pfctl` | Windows Firewall |
| **Split Tunnel** | `net_cls` cgroup + IPs | Routes + `pfctl` | CIDR `AllowedIPs` |

---

## CLI

```text
relay                     Launch UI
relay --list-servers      Print live relay summary
relay --daemon            Run privileged background daemon
relay --install-service   Install OS background service
relay --uninstall-service Remove OS background service
```
