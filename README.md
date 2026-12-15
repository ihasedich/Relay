<p align="center">
  <img src="assets/banner.svg" width="100%" alt="Relay">
</p>

<p align="center">
  A native WireGuard client for <strong>Mullvad</strong>, <strong>Private Internet Access</strong> and <strong>Proton VPN</strong>.
</p>

<p align="center">
  <a href="#install"><strong>Install</strong></a> &nbsp;·&nbsp;
  <a href="#first-connection">First connection</a> &nbsp;·&nbsp;
  <a href="#platforms">Platforms</a> &nbsp;·&nbsp;
  <a href="#cli">CLI</a>
</p>

<p align="center">
  <img src="assets/providers.png" width="36%" alt="Choose your VPN: Mullvad, Private Internet Access or Proton VPN">
  &nbsp;&nbsp;
  <img src="assets/servers.png" width="36%" alt="Server browser showing live latency and individual servers in Albania">
</p>

Use your existing VPN accounts in one app. Search by location, compare live ping times across providers or let Relay connect to the fastest server.

## Install

Choose your operating system below to build from source. You’ll need Git and a current stable [Rust toolchain](https://rustup.rs/) with Cargo.

<details>
<summary><strong>Linux</strong> · Ubuntu, Debian, Arch, CachyOS and Fedora</summary>

Install the dependencies for **one** distribution. These instructions use systemd for the background service.

**Ubuntu / Debian**

```bash
sudo apt update
sudo apt install build-essential pkg-config nftables iproute2 iputils-ping \
  libxkbcommon-dev libwayland-dev libgtk-3-dev libxcb-render0-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev
```

**Arch / CachyOS**

```bash
sudo pacman -S --needed base-devel pkgconf nftables iproute2 iputils libxkbcommon wayland gtk3
```

**Fedora**

```bash
sudo dnf install gcc pkgconf-pkg-config nftables iproute iputils \
  libxkbcommon-devel wayland-devel gtk3-devel mesa-libGL-devel
```

**Build, install and launch**

```bash
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --locked --bin relay
sudo install -Dm755 target/release/relay /usr/local/bin/relay
sudo /usr/local/bin/relay --install-service
relay
```

</details>

<details>
<summary><strong>macOS</strong> · Homebrew</summary>

Install `wireguard-go` with Homebrew. Relay needs the background service to connect from a regular user account.

```bash
brew install wireguard-go
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --locked --bin relay
sudo mkdir -p /usr/local/bin
sudo install -m 755 target/release/relay /usr/local/bin/relay
sudo /usr/local/bin/relay --install-service
relay
```

</details>

<details>
<summary><strong>Windows</strong> · PowerShell</summary>

Install the **Desktop development with C++** workload in Visual Studio Build Tools. Then run these commands in PowerShell:

```powershell
winget install --id WireGuard.WireGuard -e
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --locked --bin relay
.\target\release\relay.exe
```

In Relay, open **Settings → General → Background daemon**, select **Install** and approve the administrator prompt.

</details>

Prefer a prebuilt binary? Sign in to GitHub, open a successful **main** run in [GitHub Actions](https://github.com/ihasedich/Relay/actions/workflows/ci.yml) and download the artifact for your platform. Builds expire after 14 days. You still need the tunnel software listed under [Platforms](#platforms) and can install the background service from **Settings → General**.

## First connection

1. **Sign in** with your VPN provider. Add other accounts later in **Settings → Accounts**.
2. **Choose a server.** Select **Fastest** on the VPN screen, or open **Servers** and use the arrows to browse cities and individual servers.
3. **Check the connection.** When the status reads **Secured**, **Exit IP** is the address websites see for traffic routed through the VPN. **Tunnel IP** is your private WireGuard address, not your ISP address.

| Task | Where to find it |
| --- | --- |
| Enable the kill switch or auto-connect | **Settings → General** |
| Choose what bypasses the VPN | **Split** |
| Hide IPs, reduce motion or change the theme | **Settings → Appearance** |
| Diagnose a failed connection | **Settings → General → Logs** |

## Platforms

| System | Tunnel | Background service | Kill switch |
| --- | --- | --- | --- |
| Linux | Kernel WireGuard | `systemd` | `nftables` |
| macOS | `wireguard-go` | `launchd` | `pfctl` |
| Windows | WireGuard for Windows | Task Scheduler | Windows Firewall |

All three platforms support split tunneling by IP address or CIDR range. Linux also supports per-app exclusions through cgroups.

## CLI

Run `relay` to open the desktop app. On Windows, use `.\relay.exe` from the directory containing the executable.

| Command | Action |
| --- | --- |
| `relay --help` | Show available commands. |
| `relay --list-servers` | List Mullvad and PIA servers by country. Proton requires sign-in through the app. |
| `relay --install-service` | Install and start the background service. |
| `relay --uninstall-service` | Remove the background service. |
| `relay --daemon` | Run the background service in the foreground. |

Service commands require administrator privileges. Run the desktop app as your normal user.
