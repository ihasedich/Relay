<div align="center">

<img src="assets/banner.svg" alt="MultiVPN — Unified Linux Kernel WireGuard Client" width="100%" />

<br />
<br />

[![Rust](https://img.shields.io/badge/Rust-2021-F74C00?style=for-the-badge&logo=rust&logoColor=white&labelColor=11131A)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Linux-Kernel_WireGuard-2CC873?style=for-the-badge&logo=linux&logoColor=white&labelColor=11131A)](#architecture)
[![Providers](https://img.shields.io/badge/Mullvad_%2B_PIA-Unified-E6B654?style=for-the-badge&logo=wireguard&logoColor=white&labelColor=11131A)](#features)
[![Split Tunnel](https://img.shields.io/badge/cgroup_v2-Split_Tunneling-449CF8?style=for-the-badge&logo=shield&logoColor=white&labelColor=11131A)](#split-tunneling)

<p>
  <strong>A sleek, obsidian-dark desktop WireGuard client written in Rust</strong><br />
  Sign into <strong>Mullvad VPN</strong> and <strong>Private Internet Access</strong> simultaneously — switch servers across both providers in milliseconds from one unified, minimalist interface.
</p>

<p>
  <a href="#features">Features</a> &nbsp;·&nbsp;
  <a href="#architecture">Architecture</a> &nbsp;·&nbsp;
  <a href="#quick-start">Quick Start</a> &nbsp;·&nbsp;
  <a href="#zero-prompt-background-daemon">Background Daemon</a> &nbsp;·&nbsp;
  <a href="#split-tunneling">Split Tunneling</a> &nbsp;·&nbsp;
  <a href="#cli-reference">CLI</a>
</p>

</div>

---

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Multi-Provider &amp; Multi-Account</h3>
      Sign into <strong>multiple Mullvad accounts</strong> (16-digit account number, WireGuard key rotation, and 1-click device kick) and <strong>multiple PIA accounts</strong> (auto-refreshing 24h tokens + pinned RSA-4096 CA) at the same time. Unauthenticated providers stay completely hidden.
    </td>
    <td width="50%" valign="top">
      <h3>Zero-Dependency Kernel WireGuard</h3>
      Configures Linux kernel WireGuard directly through a pure-Rust Generic Netlink (<code>NETLINK_GENERIC</code>) driver — no <code>wg</code> or <code>wg-quick</code> CLI wrappers required, with sub-second server switching.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Zero-Prompt Background Service</h3>
      1-click <code>systemd</code> daemon installer (<code>multivpn.service</code>) inside <strong>Settings</strong> eliminates repeated <code>pkexec</code> password prompts forever. Automatically falls back to an on-demand <code>pkexec</code> helper if uninstalled.
    </td>
    <td width="50%" valign="top">
      <h3>Easy Split Tunneling</h3>
      Bypass specific apps or IPs/CIDRs with Linux <strong>cgroup v2 + nftables</strong>. Search installed desktop apps or running processes, click <strong>Launch Bypassed</strong>, or toggle exclusions live without dropping your tunnel.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Real Exit IP &amp; Privacy Mode</h3>
      Resolves your actual public exit IP (<code>Out</code>) over the tunnel alongside your local tunnel IP (<code>In</code>) and WireGuard ingress (<code>Entry</code>). One click on the eye icon masks all IPs with crisp dots (<code>•••.•••.•••.•••</code>).
    </td>
    <td width="50%" valign="top">
      <h3>Customizable Obsidian UI</h3>
      Choose between <strong>World Map</strong> (with live pulsing server beacon), <strong>Ambient Glow</strong>, <strong>Topo Grid</strong>, or <strong>Pure Obsidian</strong> backgrounds, 5 accent themes, and per-field Tunnel card toggles.
    </td>
  </tr>
</table>

---

## Architecture

```mermaid
flowchart LR
    GUI["multivpn-app<br/>Obsidian egui Desktop UI<br/>App Scanner &amp; Settings"]
    CORE["multivpn-core<br/>Mullvad + PIA APIs<br/>X25519 · Catalog · Exit IP"]
    IPC["Unix Socket / pkexec<br/>/run/multivpn/daemon.sock"]
    DAEMON["multivpn-tunnel<br/>systemd Daemon (root)"]
    WG["Linux Kernel WireGuard<br/>Pure-Rust Generic Netlink"]
    NFT["nftables + cgroup v2<br/>Kill Switch · Split Tunnel · DNS"]

    GUI --> CORE
    GUI --> IPC
    IPC --> DAEMON
    DAEMON --> WG
    DAEMON --> NFT
```

### Workspace Crates

| Crate | Responsibility |
| :--- | :--- |
| [`crates/multivpn-core`](crates/multivpn-core) | Mullvad & PIA API clients, embedded PIA RSA-4096 CA certificate, X25519 WireGuard crypto, unified `Country → City → Server` catalog, real public exit IP check, and `0600` local state persistence (`~/.config/multivpn/state.json`). |
| [`crates/multivpn-tunnel`](crates/multivpn-tunnel) | Pure-Rust Linux Generic Netlink WireGuard driver, `fwmark 51820` policy routing, `resolvectl` / `/etc/resolv.conf` DNS management, `nftables` kill switch + cgroup v2 split tunneling, and `systemd` daemon + `pkexec` IPC. |
| [`crates/multivpn-app`](crates/multivpn-app) | Responsive obsidian-dark `eframe/egui` desktop GUI, `.desktop` + `/proc` app discovery, custom vector iconography, customizable backgrounds/themes, and CLI entrypoints. |

---

## Quick Start

```bash
# 1. Clone & build the release binary
git clone https://github.com/ihasedich/MultiVPN.git
cd MultiVPN
cargo build --release

# 2. Launch the desktop client
./target/release/multivpn
```

> [!TIP]
> Sign into one or more **Mullvad** or **PIA** accounts in **Accounts**, then head to **Settings → Background Service** and click **Install Background Service** once to remove `pkexec` password prompts permanently.

---

## Zero-Prompt Background Daemon

Linux requires root privileges to manage kernel WireGuard interfaces, routing tables, DNS, and `nftables`. MultiVPN supports two modes seamlessly:

1. **Persistent `systemd` Daemon (Recommended)** — Click **Install Background Service** in **Settings** (or run `sudo ./target/release/multivpn --install-service`). Installs `/etc/systemd/system/multivpn.service` running `multivpn --daemon`, exposing `/run/multivpn/daemon.sock` restricted to your user's group (`0660`). Zero password prompts on launch or reconnect.
2. **On-Demand `pkexec` Fallback** — If the service isn't installed, MultiVPN spawns a session-scoped `pkexec multivpn --tunnel-helper` on first connect and tears it down cleanly on exit.

---

## Split Tunneling

Open the **Split Tunnel** screen from the header branching icon or **Settings**:

- **Bypassed Apps** — Pick any installed desktop app (`.desktop`) or running process in one click, toggle individual apps on/off, or hit **Launch** to start an app directly outside the VPN tunnel.
- **Bypassed IPs / CIDRs** — Add local or remote IPv4 addresses/subnets (e.g., `1.1.1.1`, `192.168.1.0/24`) to route directly over your physical NIC.
- **How it works under the hood** — Excluded processes are placed in `/sys/fs/cgroup/multivpn_exclude`, marked with `fwmark 51820` via `nftables` (`socket cgroupv2 level 1`), policy-routed out the main routing table, and cleanly masqueraded so replies return over your physical interface.

---

## Deep Dive

<details>
<summary><strong>Security &amp; Leak Protection</strong></summary>

- **Policy Routing:** Dedicated routing table (`51820`) with `suppress_prefixlength 0` and `fwmark 51820` bypass for encrypted WireGuard packets and split-tunnel traffic.
- **DNS Leak Protection:** Configures tunnel DNS automatically via `systemd-resolved` (`resolvectl`) with automatic `/etc/resolv.conf` backup and restore fallback.
- **Kill Switch &amp; LAN Access:** Optional `nftables` kill switch blocking all non-tunnel egress with an optional RFC1918 Local Network (LAN) allowlist.
- **IPv6 Leak Blocking:** Automatically blocks IPv6 egress when connected to IPv4-only tunnels (such as PIA).
- **Content-Blocking DNS:** Built-in Mullvad DNS presets (Ads / Trackers / Malware) plus custom DNS server support.
- **WireGuard Export:** Generate and copy standard `wg-quick` `.conf` files for any selected Mullvad or PIA server.

</details>

<details>
<summary><strong>Appearance &amp; Customization</strong></summary>

- **Dashboard Backgrounds:** `World Map` (ear-clipped vector continents + live pulsing server beacon), `Ambient Glow`, `Topo Grid`, and `Pure Obsidian`.
- **Accent Themes:** `Emerald`, `Ocean Blue`, `Mullvad Gold`, `Violet`, and `Crimson`.
- **Tunnel Card Fields:** Independently show or hide Handshake/Uptime, Tunnel `In` IP, Public `Out` IP, WireGuard `Entry` IP, Live RX/TX Speed, and Total Data.
- **Privacy Mode:** Mask all IP addresses across the Dashboard and Accounts screens with vector privacy dots (`●●●.●●●.●●●.●●●`).

</details>

<details id="cli-reference">
<summary><strong>CLI Reference</strong></summary>

```text
USAGE:
  multivpn                     Launch the obsidian desktop UI
  multivpn --list-servers      Fetch & print live Mullvad + PIA relay summary
  multivpn --daemon            Run persistent privileged daemon (systemd)
  multivpn --install-service   Install & enable multivpn.service (root)
  multivpn --uninstall-service Remove multivpn.service (root)
  multivpn --tunnel-helper     Internal ephemeral tunnel helper (root)
```

</details>

---

## Runtime Requirements (Linux)

| Requirement | Purpose |
| :--- | :--- |
| **Linux Kernel** (`CONFIG_WIREGUARD=m\|y`) | Native kernel WireGuard tunnel driver |
| **Unified cgroup v2** (`/sys/fs/cgroup`) | Per-app split tunneling |
| `ip` (`iproute2`) | Interface addressing & policy routing |
| `nft` (`nftables`) | Kill switch, IPv6 leak blocking & split tunneling |
| `pkexec` (`polkit`) & `systemctl` (`systemd`) | 1-click background service installation & fallback elevation |
| `resolvectl` *(optional)* | `systemd-resolved` DNS integration |
