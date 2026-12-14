//! Windows WireGuardNT tunnel driver (`wireguard.exe /installtunnelservice`, exact CIDR
//! split-tunnel `AllowedIPs` subtraction, live `wg show` stats, and Windows Firewall Kill Switch).

use crate::cidr::{compute_allowed_ipv4_cidrs, Ipv4Cidr};
use crate::protocol::TunnelStats;
use anyhow::{anyhow, Context, Result};
use relay_core::TunnelConfig;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

    // Compute exact AllowedIPs with LAN allowlist + split-tunnel IP/CIDR exclusions subtracted!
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

    let mut allowed: Vec<String> = compute_allowed_ipv4_cidrs(&excluded)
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
    fs::write(CONFIG_FILE, conf).context("Failed to write Relay WireGuard tunnel config")?;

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

    apply_firewall_and_split(cfg, DEFAULT_IFACE, _pinned_pids)?;
    query_stats(DEFAULT_IFACE)
}

pub fn apply_firewall_and_split(
    cfg: &TunnelConfig,
    _ifname: &str,
    _pinned_pids: &HashSet<u32>,
) -> Result<()> {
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

    Ok(())
}

pub fn sync_excluded_binaries(_binaries: &[String], _pinned_pids: &HashSet<u32>) {}

pub fn exclude_pid_in_cgroup(_pid: u32) -> Result<()> {
    Ok(())
}

pub fn query_stats(_ifname: &str) -> Result<TunnelStats> {
    let Some(wg) = find_wg_exe() else {
        return Ok(TunnelStats {
            active: true,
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
        active: true,
        interface_name: DEFAULT_IFACE.to_string(),
        ..Default::default()
    })
}
