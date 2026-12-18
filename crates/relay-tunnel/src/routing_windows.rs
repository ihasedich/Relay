//! Windows WireGuardNT tunnel driver (`wireguard.exe /installtunnelservice`, exact CIDR
//! split-tunnel `AllowedIPs` subtraction with VPN DNS preservation, live `wg show` stats,
//! IPv6 leak blocking, and Windows Firewall Kill Switch).

use crate::cidr::{compute_allowed_ipv4_cidrs, compute_allowed_ipv4_cidrs_with_included, Ipv4Cidr};
use crate::protocol::TunnelStats;
use anyhow::{anyhow, Context, Result};
use relay_core::TunnelConfig;
use std::collections::HashSet;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

pub const DEFAULT_IFACE: &str = "Relay";
const FW_RULE_PREFIX: &str = "RelayKillSwitch";

fn relay_data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("Relay")
}

fn relay_conf_path() -> PathBuf {
    relay_data_dir().join("Relay.conf")
}

fn find_in_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_wireguard_tool(exe_name: &str) -> Option<PathBuf> {
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(env_key).filter(|v| !v.is_empty()) {
            let candidate = PathBuf::from(base).join("WireGuard").join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for fallback in [r"C:\Program Files\WireGuard", r"C:\Program Files (x86)\WireGuard"] {
        let candidate = Path::new(fallback).join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    find_in_path(exe_name)
}

fn find_wireguard_exe() -> Option<PathBuf> {
    find_wireguard_tool("wireguard.exe")
}

fn find_wg_exe() -> Option<PathBuf> {
    find_wireguard_tool("wg.exe")
}

fn run_cmd_ignore_err(program: &str, args: &[&str]) {
    let _ = Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn clear_firewall_rules() {
    for suffix in ["Block", "BlockNonVpn", "BlockIPv6", "AllowWG"] {
        run_cmd_ignore_err(
            "netsh",
            &[
                "advfirewall",
                "firewall",
                "delete",
                "rule",
                &format!("name={FW_RULE_PREFIX}_{suffix}"),
            ],
        );
    }
}

fn tunnel_service_name(ifname: &str) -> String {
    format!("WireGuardTunnel${ifname}")
}

fn is_windows_tunnel_service_present(ifname: &str) -> bool {
    let svc = tunnel_service_name(ifname);
    Command::new("sc")
        .args(["query", &svc])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn is_windows_tunnel_service_running(ifname: &str) -> bool {
    let svc = tunnel_service_name(ifname);
    let Ok(out) = Command::new("sc").args(["query", &svc]).output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.contains("RUNNING")
}

/// Returns true for RFC1918/CGNAT DNS addresses used internally by Mullvad (`10.64.0.1`,
/// `100.64.0.x`), PIA (`10.0.0.242`), and Proton (`10.2.0.1`). These MUST stay inside
/// `AllowedIPs` even when `allow_lan` excludes `10.0.0.0/8`.
fn is_vpn_internal_dns_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10 || (o[0] == 100 && (o[1] & 0xC0) == 64)
}

pub fn teardown_tunnel(ifname: &str) {
    let name = if ifname.is_empty() || ifname == "relay0" {
        DEFAULT_IFACE
    } else {
        ifname
    };

    clear_firewall_rules();

    if let Some(wg_exe) = find_wireguard_exe() {
        let _ = Command::new(wg_exe)
            .args(["/uninstalltunnelservice", name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        // Wait for Windows SCM to finish stopping/removing WireGuardTunnel$Relay so an
        // immediate reconnect never races with ERROR_SERVICE_MARKED_FOR_DELETE.
        for _ in 0..30 {
            if !is_windows_tunnel_service_present(name) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = fs::remove_file(relay_conf_path());
}

fn build_windows_wg_conf(cfg: &TunnelConfig) -> String {
    let mut addrs = vec![cfg.address_v4.clone()];
    if let Some(v6) = &cfg.address_v6 {
        addrs.push(v6.clone());
    }
    let dns = cfg
        .dns_servers
        .iter()
        .map(|ip| ip.to_string())
        .collect::<Vec<_>>()
        .join(", ");

    let mut conf = String::new();
    conf.push_str("[Interface]\n");
    conf.push_str(&format!("PrivateKey = {}\n", cfg.private_key));
    conf.push_str(&format!("Address = {}\n", addrs.join(", ")));
    if !dns.is_empty() {
        conf.push_str(&format!("DNS = {dns}\n"));
    }
    conf.push_str(&format!("MTU = {}\n\n", cfg.mtu));

    conf.push_str("[Peer]\n");
    conf.push_str(&format!("PublicKey = {}\n", cfg.peer_public_key));
    conf.push_str(&format!(
        "Endpoint = {}:{}\n",
        cfg.endpoint_ip, cfg.endpoint_port
    ));

    // Compute exact AllowedIPs with LAN allowlist + split-tunnel IP/CIDR exclusions subtracted,
    // while ALWAYS preserving VPN internal DNS servers (10.64.0.1, 10.0.0.242, 10.2.0.1, etc.)
    // so `allow_lan` (`10.0.0.0/8`) never blackholes VPN DNS!
    let mut excluded: Vec<Ipv4Cidr> = Vec::new();
    if cfg.allow_lan {
        for lan in [
            "10.0.0.0/8",
            "172.16.0.0/12",
            "192.168.0.0/16",
            "169.254.0.0/16",
        ] {
            if let Some(c) = Ipv4Cidr::parse(lan) {
                excluded.push(c);
            }
        }
    }
    if cfg.split_tunnel_enabled {
        for raw in &cfg.split_tunnel_ips {
            if let Some(c) = Ipv4Cidr::parse(raw) {
                excluded.push(c);
            }
        }
    }

    let must_include_dns: Vec<Ipv4Addr> = cfg
        .dns_servers
        .iter()
        .filter_map(|ip| match ip {
            IpAddr::V4(v4) if is_vpn_internal_dns_v4(*v4) => Some(*v4),
            _ => None,
        })
        .collect();

    let mut allowed: Vec<String> =
        compute_allowed_ipv4_cidrs_with_included(&excluded, &must_include_dns)
            .into_iter()
            .map(|c| c.format())
            .collect();
    if cfg.address_v6.is_some() {
        allowed.push("::/0".to_string());
    }

    conf.push_str(&format!("AllowedIPs = {}\n", allowed.join(", ")));
    if cfg.persistent_keepalive > 0 {
        conf.push_str(&format!(
            "PersistentKeepalive = {}\n",
            cfg.persistent_keepalive
        ));
    }
    conf
}

pub fn bring_up_tunnel(cfg: &TunnelConfig, _pinned_pids: &HashSet<u32>) -> Result<TunnelStats> {
    let wg_exe = find_wireguard_exe().ok_or_else(|| {
        anyhow!(
            "WireGuard for Windows not found. Install it from https://www.wireguard.com/install/ (or `winget install WireGuard.WireGuard`)."
        )
    })?;

    teardown_tunnel(DEFAULT_IFACE);
    let data_dir = relay_data_dir();
    let conf_path = relay_conf_path();
    fs::create_dir_all(&data_dir)
        .with_context(|| format!("Failed to create {}", data_dir.display()))?;

    let conf = build_windows_wg_conf(cfg);
    fs::write(&conf_path, &conf).context("Failed to write Relay WireGuard tunnel config")?;

    let conf_str = conf_path
        .to_str()
        .ok_or_else(|| anyhow!("Relay config path is not valid UTF-8"))?;
    let out = Command::new(&wg_exe)
        .args(["/installtunnelservice", conf_str])
        .output()
        .context("Failed to invoke wireguard.exe /installtunnelservice")?;
    if !out.status.success() {
        return Err(anyhow!(
            "WireGuardNT tunnel service failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    // Wait briefly for WireGuardNT service & adapter to reach RUNNING state
    for _ in 0..25 {
        if is_windows_tunnel_service_running(DEFAULT_IFACE) {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }

    apply_firewall_rules_only(cfg);
    query_stats(DEFAULT_IFACE)
}

fn apply_firewall_rules_only(cfg: &TunnelConfig) {
    clear_firewall_rules();

    // Block public global-unicast IPv6 (`2000::/3`) on IPv4-only tunnels (PIA, Proton, or
    // Mullvad with IPv6 off) so dual-stack sites never bypass the VPN over IPv6 while
    // keeping loopback (`::1`), link-local (`fe80::/10`), and ULA (`fc00::/7`) intact.
    if cfg.block_ipv6 {
        run_cmd_ignore_err(
            "netsh",
            &[
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &format!("name={FW_RULE_PREFIX}_BlockIPv6"),
                "dir=out",
                "action=block",
                "protocol=any",
                "remoteip=2000::/3",
            ],
        );
    }

    // Real outbound IPv4 Kill Switch via exact CIDR complements:
    // Windows Firewall outbound Block always overrides Allow, so we block ONLY packets
    // leaving from non-tunnel local IPs (`localip != tunnel_v4, loopback, 0.0.0.0/8`)
    // destined for non-permitted remote IPs (`remoteip != endpoint, loopback, DHCP, LAN, split`).
    if cfg.kill_switch {
        let mut allowed_locals: Vec<Ipv4Cidr> = vec![
            Ipv4Cidr::parse("127.0.0.0/8").unwrap(),
            Ipv4Cidr::parse("0.0.0.0/8").unwrap(),
        ];
        if let Some(tun_cidr) = Ipv4Cidr::parse(cfg.address_v4.split('/').next().unwrap_or("")) {
            allowed_locals.push(tun_cidr);
        }
        let blocked_locals = compute_allowed_ipv4_cidrs(&allowed_locals)
            .into_iter()
            .map(|c| c.format())
            .collect::<Vec<_>>()
            .join(",");

        let mut allowed_remotes: Vec<Ipv4Cidr> = vec![
            Ipv4Cidr::parse("127.0.0.0/8").unwrap(),
            Ipv4Cidr::parse("255.255.255.255/32").unwrap(),
        ];
        if let IpAddr::V4(ep_v4) = cfg.endpoint_ip {
            if let Some(c) = Ipv4Cidr::parse(&ep_v4.to_string()) {
                allowed_remotes.push(c);
            }
        }
        if cfg.allow_lan {
            for lan in [
                "10.0.0.0/8",
                "172.16.0.0/12",
                "192.168.0.0/16",
                "169.254.0.0/16",
                "224.0.0.0/4",
            ] {
                if let Some(c) = Ipv4Cidr::parse(lan) {
                    allowed_remotes.push(c);
                }
            }
        }
        if cfg.split_tunnel_enabled {
            for raw in &cfg.split_tunnel_ips {
                if let Some(c) = Ipv4Cidr::parse(raw) {
                    allowed_remotes.push(c);
                }
            }
        }
        let blocked_remotes = compute_allowed_ipv4_cidrs(&allowed_remotes)
            .into_iter()
            .map(|c| c.format())
            .collect::<Vec<_>>()
            .join(",");

        if !blocked_locals.is_empty() && !blocked_remotes.is_empty() {
            run_cmd_ignore_err(
                "netsh",
                &[
                    "advfirewall",
                    "firewall",
                    "add",
                    "rule",
                    &format!("name={FW_RULE_PREFIX}_BlockNonVpn"),
                    "dir=out",
                    "action=block",
                    "protocol=any",
                    &format!("localip={blocked_locals}"),
                    &format!("remoteip={blocked_remotes}"),
                ],
            );
        }
    }
}

pub fn apply_firewall_and_split(
    cfg: &TunnelConfig,
    _ifname: &str,
    _pinned_pids: &HashSet<u32>,
) -> Result<()> {
    // If split-tunnel IP exclusions changed while connected, regenerate Relay.conf and
    // reload the WireGuardNT tunnel service so updated AllowedIPs take effect live.
    let desired_conf = build_windows_wg_conf(cfg);
    let existing_conf = fs::read_to_string(relay_conf_path()).unwrap_or_default();
    if !existing_conf.is_empty() && existing_conf != desired_conf {
        let _ = bring_up_tunnel(cfg, _pinned_pids)?;
        return Ok(());
    }

    apply_firewall_rules_only(cfg);
    Ok(())
}

pub fn maintain_tunnel(_cfg: &TunnelConfig, _ifname: &str) {}

/// Recovers any leftover WireGuardNT tunnel or firewall rules left behind after an unclean shutdown.
pub fn cleanup_stale_state() {
    if relay_conf_path().exists() || is_windows_tunnel_service_present(DEFAULT_IFACE) {
        teardown_tunnel(DEFAULT_IFACE);
    }
}

pub fn sync_excluded_binaries(_binaries: &[String], _pinned_pids: &HashSet<u32>) {}

pub fn exclude_pid_in_cgroup(_pid: u32) -> Result<()> {
    Ok(())
}

pub fn query_stats(_ifname: &str) -> Result<TunnelStats> {
    let Some(wg) = find_wg_exe() else {
        let running = is_windows_tunnel_service_running(DEFAULT_IFACE);
        return Ok(TunnelStats {
            active: running,
            interface_name: DEFAULT_IFACE.to_string(),
            ..Default::default()
        });
    };

    let out = Command::new(wg)
        .args(["show", DEFAULT_IFACE, "dump"])
        .output();

    if let Ok(o) = out {
        if o.status.success() {
            let text = String::from_utf8_lossy(&o.stdout);
            let mut rx_bytes = 0u64;
            let mut tx_bytes = 0u64;
            let mut last_hs = 0u64;
            for (idx, line) in text.lines().enumerate() {
                if idx == 0 {
                    continue; // interface line
                }
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() >= 7 {
                    last_hs = last_hs.max(cols[4].parse().unwrap_or(0));
                    rx_bytes = rx_bytes.saturating_add(cols[5].parse().unwrap_or(0));
                    tx_bytes = tx_bytes.saturating_add(cols[6].parse().unwrap_or(0));
                }
            }
            return Ok(TunnelStats {
                active: true,
                interface_name: DEFAULT_IFACE.to_string(),
                rx_bytes,
                tx_bytes,
                last_handshake_epoch_secs: last_hs,
            });
        }
    }

    Ok(TunnelStats {
        active: is_windows_tunnel_service_running(DEFAULT_IFACE),
        interface_name: DEFAULT_IFACE.to_string(),
        ..Default::default()
    })
}
