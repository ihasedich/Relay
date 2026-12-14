<p align="center">
  <img src="assets/banner.svg" alt="Relay — Unified WireGuard Client for Mullvad & PIA" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/ihasedich/Relay/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/ihasedich/Relay/ci.yml?style=flat-square&logo=githubactions&logoColor=white&label=CI&color=2CC873" alt="CI Status" />
  </a>
  <img src="https://img.shields.io/badge/Rust-1.80%2B-F74C00?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/Protocol-WireGuard-88171A?style=flat-square&logo=wireguard&logoColor=white" alt="WireGuard" />
  <img src="https://img.shields.io/badge/Providers-Mullvad%20%2B%20PIA-2CC873?style=flat-square" alt="Providers" />
  <img src="https://img.shields.io/badge/Platforms-Linux%20%7C%20macOS%20%7C%20Windows-449CF8?style=flat-square" alt="Platforms" />
</p>

<p align="center">
  <b>One lightweight, obsidian-dark native desktop client for both Mullvad VPN and Private Internet Access.</b><br/>
  Direct WireGuard tunnels, multi-account management, split tunneling, privacy IP masking, and zero-prompt background daemons on Linux, macOS, and Windows.
</p>

---

## Highlights

<table>
  <tr>
    <td width="50%">
      <b>Unified Multi-Provider Catalog</b><br/>
      Browse, search, favorite, and switch across every Mullvad and PIA WireGuard relay in a single merged Country &rarr; City &rarr; Server tree. Only servers for signed-in providers are shown.
    </td>
    <td width="50%">
      <b>Multi-Account &amp; Device Management</b><br/>
      Sign into multiple Mullvad accounts (with live device list &amp; 1-click device kick when hitting the 5-device cap) and multiple PIA accounts simultaneously.
    </td>
  </tr>
  <tr>
    <td>
      <b>Cross-Platform Native Tunnels</b><br/>
      Kernel Netlink WireGuard on Linux, <code>wireguard-go</code> + pure-Rust UAPI on macOS, and official WireGuardNT on Windows — with instant abortable cancel &amp; automatic PIA gateway failover.
    </td>
    <td>
      <b>Zero-Prompt Background Daemon</b><br/>
      Install the platform daemon once in Settings (<code>systemd</code> / <code>launchd</code> / Windows Task Scheduler) and connect, switch servers, or update split tunneling with zero password prompts.
    </td>
  </tr>
  <tr>
    <td>
      <b>Split Tunneling &amp; Kill Switch</b><br/>
      1-click app picker and IP/CIDR exclusions. Linux uses <code>net_cls</code> cgroup + <code>nftables</code>; macOS uses direct gateway routes + <code>pf</code>; Windows uses exact WireGuardNT CIDR subtraction + Firewall rules.
    </td>
    <td>
      <b>Customizable Obsidian UI</b><br/>
      Choose between World Map, Ambient Glow, Topo Radar, or Pure Obsidian backgrounds, 5 accent themes, customizable telemetry fields, and 1-click dot-masked IP Privacy Mode.
    </td>
  </tr>
</table>

---

## Platform Support Matrix

| Capability | Linux | macOS | Windows |
| :--- | :--- | :--- | :--- |
| **WireGuard Driver** | Kernel Netlink (`relay0`) | `wireguard-go` (`utun*` + pure-Rust UAPI) | WireGuardNT (`wireguard.exe`) |
| **Background Service** | `relay.service` (`systemd`) | `dev.relayvpn.daemon` (`launchd`) | `RelayDaemon` (Task Scheduler) |
| **1-Click Service Elevation** | `pkexec` (Polkit) | `osascript` (Admin dialog) | PowerShell `RunAs` (UAC) |
| **Kill Switch** | `nftables` (`inet relay_ks`) | `pf` anchor (`dev.relayvpn`) | WireGuardNT WFP + `netsh advfirewall` |
| **IP / Subnet Split Tunneling** | `nftables` fwmark + policy routing | Direct gateway `route` + `pf` pass | Exact IPv4 CIDR `AllowedIPs` subtraction |
| **Per-App Split Tunneling** | `net_cls` / `cgroupv2` + live PID watcher | App launcher + IP exclusions | App launcher + IP exclusions |
| **DNS Management** | `resolvectl` / `resolv.conf` backup | `networksetup` backup &amp; restore | WireGuardNT per-interface DNS |

---

## Installation Guides

### Linux

#### 1. Prerequisites
Install Rust (`rustup`) and the required GUI + networking tools for your distro:

<details open>
<summary><b>Arch Linux / CachyOS / EndeavourOS</b></summary>

```bash
sudo pacman -S --needed base-devel pkgconf nftables iproute2 libxkbcommon wayland gtk3
```

</details>

<details>
<summary><b>Ubuntu / Debian / Pop!_OS</b></summary>

```bash
sudo apt update && sudo apt install -y \
  build-essential pkg-config nftables iproute2 \
  libxkbcommon-dev libwayland-dev libgtk-3-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev
```

</details>

<details>
<summary><b>Fedora / Nobara</b></summary>

```bash
sudo dnf install -y \
  gcc pkg-config nftables iproute \
  libxkbcommon-devel wayland-devel gtk3-devel mesa-libGL-devel
```

</details>

#### 2. Build & Run

```bash
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --bin relay
```

Optional: install the binary to `/usr/local/bin` and enable the zero-prompt `systemd` daemon:

```bash
sudo install -Dm755 target/release/relay /usr/local/bin/relay
sudo /usr/local/bin/relay --install-service
relay
```

> **Tip:** You can also install or remove the background service anytime inside **Settings &rarr; Background service** with one click.

---

### macOS

#### 1. Prerequisites
Install [Homebrew](https://brew.sh), `wireguard-go`, and Rust:

```bash
brew install wireguard-go
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

#### 2. Build & Run

```bash
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --bin relay
```

Install to `/usr/local/bin` (or `/opt/homebrew/bin`) and register the `launchd` daemon:

```bash
sudo install -m 755 target/release/relay /usr/local/bin/relay
sudo /usr/local/bin/relay --install-service
relay
```

> **Note:** On first connect without installing the service beforehand, open **Settings &rarr; Background service &rarr; Install background service** (triggers the native macOS administrator prompt once).

---

### Windows

#### 1. Prerequisites
Install the official **WireGuard for Windows** runtime (provides the high-speed WireGuardNT kernel driver) and the **Rust MSVC toolchain**:

```powershell
winget install WireGuard.WireGuard
winget install Rustlang.Rustup
```

*(Ensure the Desktop development with C++ workload / MSVC Build Tools is installed for Cargo.)*

#### 2. Build & Run

```powershell
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --bin relay
.\target\release\relay.exe
```

#### 3. Enable Zero-Prompt Daemon (Recommended)
Either click **Install background service** in **Settings** (triggers UAC once) or run in an elevated PowerShell prompt:

```powershell
.\target\release\relay.exe --install-service
```

---

## Architecture

```mermaid
flowchart LR
    UI["relay-app<br/>Obsidian egui Desktop UI"]
    Core["relay-core<br/>Mullvad & PIA APIs · Crypto · Store"]
    Ctrl["TunnelController<br/>Unix Socket / Localhost IPC"]
    Daemon["relay --daemon<br/>Privileged Background Service"]
    Linux["Linux Driver<br/>Netlink WG · net_cls · nftables"]
    Mac["macOS Driver<br/>wireguard-go UAPI · pfctl · route"]
    Win["Windows Driver<br/>WireGuardNT · CIDR Split · netsh"]

    UI --> Core
    UI --> Ctrl
    Ctrl --> Daemon
    Daemon --> Linux
    Daemon --> Mac
    Daemon --> Win
```

### Workspace Layout

| Crate | Purpose |
| :--- | :--- |
| [`crates/relay-core`](crates/relay-core) | Mullvad v1 API client, PIA v5 serverlist + pinned RSA-4096 CA `/addKey` ephemeral WireGuard registration, Curve25519 keygen, public exit IP lookup, and atomic state storage (`~/.config/relay/state.json` with automatic legacy migration). |
| [`crates/relay-tunnel`](crates/relay-tunnel) | Cross-platform privileged daemon, IPC protocol, Linux Netlink WireGuard + `nftables`/`net_cls` driver, macOS `wireguard-go` UAPI + `pfctl` driver, Windows WireGuardNT + IPv4 CIDR subtraction engine. |
| [`crates/relay-app`](crates/relay-app) | Native `eframe`/`egui` desktop UI with responsive centered layouts, smooth radial shader meshes, abortable connection worker, cross-platform desktop app scanner, and live telemetry. |

---

## CLI Reference

```text
relay                     Launch the desktop UI
relay --list-servers      Fetch & print live Mullvad + PIA relay summary
relay --daemon            Run persistent privileged background daemon
relay --install-service   Install & start the OS background service (root/admin)
relay --uninstall-service Stop & remove the OS background service (root/admin)
relay --tunnel-helper     Internal ephemeral tunnel helper (root/admin)
```

---

## Privacy & Security

- **Zero credential leaks in logs/errors:** PIA ephemeral auth tokens (`?pt=...`) are strictly redacted from all error strings and logs.
- **Pinned PIA Root CA:** PIA WireGuard `:1337/addKey` key registration validates against PIA's pinned RSA-4096 CA certificate.
- **IPv6 Leak Protection:** Automatically blocks non-tunnel IPv6 traffic on IPv4-only gateways (such as PIA) so websites never see your real IPv6 address.
- **Local-only state:** Account tokens and WireGuard private keys are stored locally with owner-only file permissions (`0600` on Unix) and atomic writes.

---

## Development & Testing

```bash
# Run all unit & live API integration tests
cargo test --workspace

# Run offline unit tests only (CIDR math, catalog normalization, nftables ruleset, crypto)
cargo test --workspace --lib

# Release build
cargo build --release
```
