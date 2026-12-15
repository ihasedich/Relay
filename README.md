<p align="center">
  <img src="assets/banner.svg" width="100%" alt="Relay">
</p>

<p align="center">
  One native WireGuard client for <strong>Mullvad</strong>, <strong>Private Internet Access</strong> and <strong>Proton VPN</strong>.<br>
  Bring your own accounts, compare server latency and choose which traffic uses the VPN.
</p>

<p align="center">
  <a href="https://rustup.rs/"><img src="https://img.shields.io/badge/Rust-stable-b85022?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Built with stable Rust"></a>
  <a href="https://github.com/ihasedich/Relay/actions/workflows/ci.yml"><img src="https://github.com/ihasedich/Relay/actions/workflows/ci.yml/badge.svg" alt="CI build and tests"></a>
</p>

<p align="center">
  <a href="https://github.com/ihasedich/Relay/releases/latest"><strong>Download</strong></a> &nbsp;·&nbsp;
  <a href="#install">Install</a> &nbsp;·&nbsp;
  <a href="#first-connection">First connection</a> &nbsp;·&nbsp;
  <a href="#build-from-source">Build from source</a> &nbsp;·&nbsp;
  <a href="#cli">CLI</a>
</p>

<p align="center">
  <a href="assets/providers.png"><img src="assets/providers.png" width="40%" alt="Provider selection in Violet: Mullvad, Private Internet Access and Proton VPN"></a>
  &nbsp;&nbsp;
  <a href="assets/servers.png"><img src="assets/servers.png" width="40%" alt="Server browser in Emerald with measured latency and individual server choices"></a>
</p>

## Install

### Prebuilt downloads

No Rust toolchain required. [GitHub Releases](https://github.com/ihasedich/Relay/releases/latest) includes SHA-256 checksums. The builds are not signed with a publisher certificate or notarized.

| Platform | Download | Setup |
| --- | --- | --- |
| Linux · x86-64 | [Tarball](https://github.com/ihasedich/Relay/releases/latest/download/relay-linux-x86_64.tar.gz) | Extract the archive, then follow the commands below. |
| macOS · Apple Silicon | [Relay.app](https://github.com/ihasedich/Relay/releases/latest/download/relay-macos-arm64.zip) | Install `wireguard-go` with Homebrew, unzip and move **Relay** to Applications. |
| Windows · x86-64 | [Executable](https://github.com/ihasedich/Relay/releases/latest/download/relay-windows-x86_64.exe) | Install [WireGuard](https://www.wireguard.com/install/), then save the executable in a permanent location and open it. |

**Linux:** Use a system with kernel WireGuard, `systemd`, `nftables`, `iproute2` and `ping`. From the extracted directory:

```bash
sudo install -Dm755 relay /usr/local/bin/relay
sudo install -Dm644 relay.desktop /usr/local/share/applications/relay.desktop
sudo install -Dm644 relay.svg /usr/local/share/icons/hicolor/scalable/apps/relay.svg
relay
```

## First connection

1. **Install the background service.** Open **Settings → General → Background daemon**, choose **Install** and approve the administrator prompt. Run the app itself as your normal user.
2. **Choose your VPN** and sign in. Add another provider under **Settings → Accounts**.
3. **Pick a location** in **Servers** and press **Connect**, or choose **Fastest** on the VPN screen.
4. **Look for the closed lock** in the center of the VPN screen. The button below changes to **Disconnect**. If the telemetry card is enabled, **Exit IP** is the public address sites see through the VPN and **Tunnel IP** is the private address assigned to your device.

| To change… | Go to |
| --- | --- |
| Kill switch or auto-connect | **Settings → General** |
| Apps or IP ranges that bypass the VPN | **Split** |
| Background, accent color, title bar or motion | **Settings → Appearance** |
| IP addresses, transfer rates or split status shown on the dashboard | **Settings → Appearance → Telemetry card** |
| Account details | **Settings → Accounts** |

The lock logo in the header and provider picker follows your accent color. It’s the **center button** on the VPN screen that shows connection state.

## Platforms

| System | Tunnel | Background service | Kill switch |
| --- | --- | --- | --- |
| Linux | Kernel WireGuard | `systemd` | `nftables` |
| macOS | `wireguard-go` | `launchd` | `pfctl` |
| Windows | WireGuard for Windows | Task Scheduler | Windows Firewall |

All three platforms support split tunneling by IP address or CIDR range. Linux also supports per-app exclusions through cgroups.

## Build from source

**Building from source requires Git and stable Rust with Cargo.** Open your platform below for the prerequisites and build commands. If you already manage Rust with `rustup`, run `rustup update stable` and skip the package manager’s Rust install.

<details>
<summary><strong>Linux</strong> · Ubuntu, Debian, Arch, CachyOS and Fedora</summary>

Install the dependencies for **one** distribution. On Ubuntu, Debian and Fedora, install [stable Rust with rustup](https://rustup.rs/) before building. Arch and CachyOS include Rust in the command below. These instructions use systemd for the background service.

**Ubuntu / Debian**

```bash
sudo apt update
sudo apt install git build-essential pkg-config nftables iproute2 iputils-ping \
  libxkbcommon-dev libwayland-dev libgtk-3-dev libxcb-render0-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev
```

**Arch / CachyOS**

```bash
sudo pacman -S --needed base-devel rust git pkgconf nftables iproute2 iputils \
  libxkbcommon wayland gtk3
```

**Fedora**

```bash
sudo dnf install git gcc pkgconf-pkg-config nftables iproute iputils \
  libxkbcommon-devel wayland-devel gtk3-devel mesa-libGL-devel
```

**Build, install and launch**

```bash
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --locked --bin relay
sudo install -Dm755 target/release/relay /usr/local/bin/relay
sudo install -Dm644 assets/relay.desktop /usr/local/share/applications/relay.desktop
sudo install -Dm644 assets/relay.svg /usr/local/share/icons/hicolor/scalable/apps/relay.svg
sudo /usr/local/bin/relay --install-service
relay
```

</details>

<details>
<summary><strong>macOS</strong> · Homebrew</summary>

**1. Install the build tools.** You need the Xcode Command Line Tools (including Git), [Homebrew](https://brew.sh/), Rust with Cargo and `wireguard-go`. If the Command Line Tools are missing, run `xcode-select --install` and finish the installer before continuing.

```bash
brew install wireguard-go rust
rustc --version
cargo --version
```

**2. Build and launch Relay.** The commands create `/usr/local/bin` if needed and install the background service required to connect as a regular user.

```zsh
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

Install the **Desktop development with C++** workload in Visual Studio Build Tools. Then install Git, Rust with Cargo and WireGuard in PowerShell:

```powershell
winget install --id Git.Git -e
winget install --id Rustlang.Rustup -e
winget install --id WireGuard.WireGuard -e
```

Reopen PowerShell so `git` and `cargo` are on your path, then build and launch Relay:

```powershell
git clone https://github.com/ihasedich/Relay.git
cd Relay
cargo build --release --locked --bin relay
.\target\release\relay.exe
```

In Relay, open **Settings → General → Background daemon**, select **Install** and approve the administrator prompt.

</details>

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
