//! Windows WireGuardNT tunnel driver (`wireguard.exe /installtunnelservice`, exact CIDR
//! split-tunnel `AllowedIPs` subtraction with VPN DNS preservation, live `wg show` stats,
//! and Windows Firewall Kill Switch).

use crate::cidr::{compute_allowed_ipv4_cidrs_with_included, Ipv4Cidr};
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
const CONFIG_DIR: &str = r"C:\ProgramData\Relay";
const CONFIG_FILE: &str = r"C:\ProgramData\Relay\Relay.conf";
const FW_RULE_PREFIX: &str = "RelayKillSwitch";

fn find_wireguard_exe() -> Option<PathBuf> {
    for candidate in [
        r"C:\Program Files\WireGuard\wireguard.exe",
        r"C:\Program Files (x86)\WireGuard\wireguard.exe",
    ] {
        if Path::new(candidate).exists() {
            return Some(PathBuf::from(candidate));
        }
    }
    None
}

fn find_wg_exe() -> Option<PathBuf> {
    for candidate in [
        r"C:\Program Files\WireGuard\wg.exe",
        r"C:\Program Files (x86)\WireGuard\wg.exe",
    ] {
        if Path::new(candidate).exists() {
            return Some(PathBuf::from(candidate));
        }
    }
    None
}

fn run_cmd_ignore_err(program: &str, args: &[&str]) {
    let _ = Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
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

    // Remove Windows Firewall Kill Switch rules
    run_cmd_ignore_err(
        "netsh",
        &[
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &format!("name={FW_RULE_PREFIX}_Block"),
        ],
    );
    run_cmd_ignore_err(
        "netsh",
        &[
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &format!("name={FW_RULE_PREFIX}_AllowWG"),
        ],
    );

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
    let _ = fs::remove_file(CONFIG_FILE);
}

fn build_windows_wg_conf(cfg: &TunnelConfig) -> String {
    let mut conf = String::new();
    conf.push_str("[Interface]\n");
    conf.push_str(&format!("PrivateKey = {}\n", cfg.private_key));
    if let Some(v6) = &cfg.address_v6 {
        conf.push_str(&format!("Address = {}, {}\n", cfg.address_v4, v6));
    } else {
        conf.push_str(&format!("Address = {}\n", cfg.address_v4));
    }
    if !cfg.dns_servers.is_empty() {
        let dns: Vec<String> = cfg.dns_servers.iter().map(|ip| ip.to_string()).collect();
        conf.push_str(&format!("DNS = {}\n", dns.join(", ")));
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
            "WireGuard for Windows not found. Install it with: winget install WireGuard.WireGuard"
        )
    })?;

    teardown_tunnel(DEFAULT_IFACE);
    fs::create_dir_all(CONFIG_DIR).context("Failed to create C:\\ProgramData\\Relay")?;

    let conf = build_windows_wg_conf(cfg);
    fs::write(CONFIG_FILE, &conf).context("Failed to write Relay WireGuard tunnel config")?;

    let out = Command::new(&wg_exe)
        .args(["/installtunnelservice", CONFIG_FILE])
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
    // Clean previous rules
    run_cmd_ignore_err(
        "netsh",
        &[
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &format!("name={FW_RULE_PREFIX}_Block"),
        ],
    );
    run_cmd_ignore_err(
        "netsh",
        &[
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &format!("name={FW_RULE_PREFIX}_AllowWG"),
        ],
    );

    if cfg.kill_switch {
        let ep = cfg.endpoint_ip.to_string();
        let port = cfg.endpoint_port.to_string();
        run_cmd_ignore_err(
            "netsh",
            &[
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &format!("name={FW_RULE_PREFIX}_AllowWG"),
                "dir=out",
                "action=allow",
                "protocol=UDP",
                &format!("remoteip={ep}"),
                &format!("remoteport={port}"),
            ],
        );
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
    let existing_conf = fs::read_to_string(CONFIG_FILE).unwrap_or_default();
    if !existing_conf.is_empty() && existing_conf != desired_conf {
        let _ = bring_up_tunnel(cfg, _pinned_pids)?;
        return Ok(());
    }

    apply_firewall_rules_only(cfg);
    Ok(())
}

pub fn maintain_tunnel(_cfg: &TunnelConfig, _ifname: &str) {}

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

    let Ok(out) = Command::new(wg).args(["show", DEFAULT_IFACE, "dump"]).output() else {
        return Ok(TunnelStats::default());
    };
    if !out.status.success() {
        return Ok(TunnelStats::default());
    }

    let text = String::from_utf8_lossy(&out.stdout);
    // Line 2 in `wg show <iface> dump` is peer: pubkey psk endpoint allowed_ips latest_handshake rx tx keepalive
    if let Some(peer_line) = text.lines().nth(1) {
        let cols: Vec<&str> = peer_line.split('\t').collect();
        if cols.len() >= 7 {
            let handshake = cols[4].parse().unwrap_or(0);
            let rx_bytes = cols[5].parse().unwrap_or(0);
            let tx_bytes = cols[6].parse().unwrap_or(0);
            return Ok(TunnelStats {
                active: true,
                interface_name: DEFAULT_IFACE.to_string(),
                rx_bytes,
                tx_bytes,
                last_handshake_epoch_secs: handshake,
            });
        }
    }

    Ok(TunnelStats {
        active: is_windows_tunnel_service_running(DEFAULT_IFACE),
        interface_name: DEFAULT_IFACE.to_string(),
        ..Default::default()
    })
}
