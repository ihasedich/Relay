//! macOS WireGuard tunnel driver (`wireguard-go` utun + UAPI socket + `ifconfig` + `route` +
//! `networksetup` DNS + `pfctl` Kill Switch & IPv6 leak blocking + Wi-Fi gateway roaming).

use crate::protocol::TunnelStats;
use crate::routing::{is_vpn_internal_dns_v4, parse_excluded_ips};
use anyhow::{anyhow, Context, Result};
use relay_core::crypto::decode_wg_key;
use relay_core::TunnelConfig;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, SocketAddr};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

pub const DEFAULT_IFACE: &str = "utun";
const STATE_DIR: &str = "/var/run/relay";
const PERSISTENT_STATE_DIR: &str = "/Library/Application Support/Relay";
const IFACE_FILE: &str = "/var/run/relay/active_iface";
const GW_FILE: &str = "/var/run/relay/orig_gateway";
const ENDPOINT_FILE: &str = "/var/run/relay/active_endpoint";
const PERSISTENT_DNS_BACKUP_FILE: &str = "/Library/Application Support/Relay/orig_dns.json";
const LEGACY_DNS_BACKUP_FILE: &str = "/var/run/relay/orig_dns.json";
const DNS_ROUTES_FILE: &str = "/var/run/relay/dns_routes.json";
const SPLIT_ROUTES_FILE: &str = "/var/run/relay/split_routes.json";
const PF_RULES_FILE: &str = "/var/run/relay/pf.conf";
const PF_TOKEN_FILE: &str = "/var/run/relay/pf_token";
const PF_ANCHOR: &str = "dev.relayvpn";

fn dns_backup_path() -> PathBuf {
    if fs::create_dir_all(PERSISTENT_STATE_DIR).is_ok() {
        return PathBuf::from(PERSISTENT_DNS_BACKUP_FILE);
    }
    PathBuf::from(LEGACY_DNS_BACKUP_FILE)
}

fn run_cmd(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("Failed to execute `{program} {}`", args.join(" ")))?;
    if !out.status.success() {
        return Err(anyhow!(
            "`{program} {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_cmd_ignore_err(program: &str, args: &[&str]) {
    let _ = Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn find_wireguard_go() -> Option<PathBuf> {
    for candidate in [
        "/opt/homebrew/bin/wireguard-go",
        "/usr/local/bin/wireguard-go",
        "/opt/local/bin/wireguard-go",
        "/run/current-system/sw/bin/wireguard-go",
        "/usr/bin/wireguard-go",
    ] {
        if Path::new(candidate).exists() {
            return Some(PathBuf::from(candidate));
        }
    }
    Command::new("which")
        .arg("wireguard-go")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
}

fn current_default_gateway() -> Option<String> {
    let out = run_cmd("route", &["-n", "get", "default"]).ok()?;
    let mut iface = None;
    let mut gw = None;
    for line in out.lines() {
        let t = line.trim();
        if let Some(val) = t.strip_prefix("gateway:") {
            let val = val.trim();
            if !val.is_empty() {
                gw = Some(val.to_string());
            }
        } else if let Some(val) = t.strip_prefix("interface:") {
            let val = val.trim();
            if !val.is_empty() {
                iface = Some(val.to_string());
            }
        }
    }
    if iface.as_deref().is_some_and(|i| i.starts_with("utun")) {
        return None;
    }
    gw
}

fn active_network_services() -> Vec<String> {
    let Ok(out) = run_cmd("networksetup", &["-listallnetworkservices"]) else {
        return Vec::new();
    };
    out.lines()
        .skip(1)
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('*'))
        .map(|l| l.to_string())
        .collect()
}

fn hex_key(bytes: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn uapi_request(ifname: &str, payload: &str) -> Result<String> {
    let sock_path = format!("/var/run/wireguard/{ifname}.sock");
    let mut stream = UnixStream::connect(&sock_path)
        .with_context(|| format!("Failed to connect to WireGuard UAPI socket {sock_path}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    stream.write_all(payload.as_bytes())?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\n" {
            break;
        }
        resp.push_str(&line);
    }
    Ok(resp)
}

fn iface_exists(name: &str) -> bool {
    Command::new("ifconfig")
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn pick_free_utun() -> String {
    for idx in 10..64 {
        let name = format!("utun{idx}");
        let sock = format!("/var/run/wireguard/{name}.sock");
        if !Path::new(&sock).exists() && !iface_exists(&name) {
            return name;
        }
    }
    "utun31".to_string()
}

fn remove_saved_split_routes() {
    if let Ok(raw) = fs::read_to_string(SPLIT_ROUTES_FILE) {
        if let Ok(saved) = serde_json::from_str::<Vec<String>>(&raw) {
            for s in saved {
                if s.contains('/') {
                    run_cmd_ignore_err("route", &["-n", "delete", "-net", &s]);
                } else {
                    run_cmd_ignore_err("route", &["-n", "delete", "-host", &s]);
                }
            }
        }
        let _ = fs::remove_file(SPLIT_ROUTES_FILE);
    }
}

pub fn teardown_tunnel(_ifname: &str) {
    // 1. Flush pf anchor, restore stock /etc/pf.conf, and release our pfctl -E reference token
    run_cmd_ignore_err("pfctl", &["-a", PF_ANCHOR, "-F", "all"]);
    if Path::new(PF_RULES_FILE).exists() {
        let _ = fs::remove_file(PF_RULES_FILE);
        run_cmd_ignore_err("pfctl", &["-f", "/etc/pf.conf"]);
    }
    if let Ok(token) = fs::read_to_string(PF_TOKEN_FILE) {
        let token = token.trim();
        if !token.is_empty() {
            run_cmd_ignore_err("pfctl", &["-X", token]);
        }
        let _ = fs::remove_file(PF_TOKEN_FILE);
    }

    // 2. Restore DNS on network services (check persistent backup first, then legacy /var/run)
    for backup_file in [PERSISTENT_DNS_BACKUP_FILE, LEGACY_DNS_BACKUP_FILE] {
        if let Ok(raw) = fs::read_to_string(backup_file) {
            if let Ok(saved) = serde_json::from_str::<Vec<(String, Vec<String>)>>(&raw) {
                for (svc, servers) in saved {
                    if servers.is_empty() {
                        run_cmd_ignore_err("networksetup", &["-setdnsservers", &svc, "Empty"]);
                    } else {
                        let mut args = vec!["-setdnsservers".to_string(), svc];
                        args.extend(servers);
                        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                        run_cmd_ignore_err("networksetup", &refs);
                    }
                }
            }
            let _ = fs::remove_file(backup_file);
        }
    }

    // 3. Remove split routes, DNS host routes, default half-routes, endpoint host route, & utun
    remove_saved_split_routes();

    if let Ok(raw) = fs::read_to_string(DNS_ROUTES_FILE) {
        if let Ok(saved) = serde_json::from_str::<Vec<String>>(&raw) {
            for ip in saved {
                run_cmd_ignore_err("route", &["-n", "delete", "-host", &ip]);
            }
        }
        let _ = fs::remove_file(DNS_ROUTES_FILE);
    }

    run_cmd_ignore_err("route", &["-n", "delete", "-net", "0.0.0.0/1"]);
    run_cmd_ignore_err("route", &["-n", "delete", "-net", "128.0.0.0/1"]);
    run_cmd_ignore_err("route", &["-n", "delete", "-inet6", "::/1"]);
    run_cmd_ignore_err("route", &["-n", "delete", "-inet6", "8000::/1"]);

    if let Ok(ep) = fs::read_to_string(ENDPOINT_FILE) {
        let ep = ep.trim();
        if !ep.is_empty() {
            run_cmd_ignore_err("route", &["-n", "delete", "-host", ep]);
        }
        let _ = fs::remove_file(ENDPOINT_FILE);
    }

    if let Ok(iface) = fs::read_to_string(IFACE_FILE) {
        let iface = iface.trim();
        if !iface.is_empty() {
            let sock = format!("/var/run/wireguard/{iface}.sock");
            let _ = fs::remove_file(&sock);
            run_cmd_ignore_err("ifconfig", &[iface, "down"]);
        }
        let _ = fs::remove_file(IFACE_FILE);
    }
    let _ = fs::remove_file(GW_FILE);
}

pub fn bring_up_tunnel(cfg: &TunnelConfig, pinned_pids: &HashSet<u32>) -> Result<TunnelStats> {
    teardown_tunnel(DEFAULT_IFACE);
    match bring_up_inner(cfg, pinned_pids) {
        Ok(stats) => Ok(stats),
        Err(err) => {
            teardown_tunnel(DEFAULT_IFACE);
            Err(err)
        }
    }
}

fn bring_up_inner(cfg: &TunnelConfig, pinned_pids: &HashSet<u32>) -> Result<TunnelStats> {
    fs::create_dir_all(STATE_DIR)?;

    let wg_go = find_wireguard_go().ok_or_else(|| {
        anyhow!("`wireguard-go` not found. Install it with: brew install wireguard-go")
    })?;

    let orig_gw = current_default_gateway()
        .ok_or_else(|| anyhow!("Could not determine macOS default gateway"))?;
    let _ = fs::write(GW_FILE, &orig_gw);

    let utun = pick_free_utun();
    let _ = fs::write(IFACE_FILE, &utun);

    // 1. Spawn wireguard-go daemon for utun
    let wg_out = Command::new(&wg_go)
        .arg(&utun)
        .output()
        .context("Failed to start wireguard-go")?;
    if !wg_out.status.success() {
        let stderr = String::from_utf8_lossy(&wg_out.stderr).trim().to_string();
        return Err(anyhow!(
            "wireguard-go failed to create {utun}{}",
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        ));
    }

    // Wait briefly for UAPI socket to appear
    let sock_path = format!("/var/run/wireguard/{utun}.sock");
    for _ in 0..40 {
        if Path::new(&sock_path).exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }

    // 2. Configure WireGuard via UAPI socket (pure Rust, zero `wg` CLI required!)
    let priv_key = decode_wg_key(&cfg.private_key)?;
    let peer_key = decode_wg_key(&cfg.peer_public_key)?;
    let endpoint = SocketAddr::new(cfg.endpoint_ip, cfg.endpoint_port);
    let mut uapi = format!(
        "set=1\nprivate_key={}\nreplace_peers=true\npublic_key={}\nendpoint={endpoint}\nallowed_ip=0.0.0.0/0\n",
        hex_key(&priv_key),
        hex_key(&peer_key),
    );
    if cfg.address_v6.is_some() {
        uapi.push_str("allowed_ip=::/0\n");
    }
    if cfg.persistent_keepalive > 0 {
        let _ = writeln!(uapi, "persistent_keepalive_interval={}", cfg.persistent_keepalive);
    }
    uapi.push('\n');

    let resp = uapi_request(&utun, &uapi)?;
    if !resp.contains("errno=0") {
        return Err(anyhow!("WireGuard UAPI configuration error: {}", resp.trim()));
    }

    // 3. Configure utun IP & MTU
    let local_v4 = cfg
        .address_v4
        .split('/')
        .next()
        .unwrap_or(&cfg.address_v4)
        .trim();
    run_cmd(
        "ifconfig",
        &[&utun, "inet", local_v4, local_v4, "mtu", &cfg.mtu.to_string(), "up"],
    )?;

    if let Some(v6) = &cfg.address_v6 {
        let local_v6 = v6.split('/').next().unwrap_or(v6).trim();
        let _ = run_cmd("ifconfig", &[&utun, "inet6", local_v6, "prefixlen", "128", "alias"]);
    }

    // 4. Pin WireGuard endpoint host route via original gateway, then route 0/1 + 128/1 via utun
    let ep_str = cfg.endpoint_ip.to_string();
    let _ = fs::write(ENDPOINT_FILE, &ep_str);
    if run_cmd("route", &["-n", "add", "-host", &ep_str, &orig_gw]).is_err() {
        let _ = run_cmd("route", &["-n", "change", "-host", &ep_str, &orig_gw]);
    }
    run_cmd("route", &["-n", "add", "-net", "0.0.0.0/1", "-interface", &utun])?;
    run_cmd("route", &["-n", "add", "-net", "128.0.0.0/1", "-interface", &utun])?;
    if cfg.address_v6.is_some() {
        let _ = run_cmd("route", &["-n", "add", "-inet6", "::/1", "-interface", &utun]);
        let _ = run_cmd("route", &["-n", "add", "-inet6", "8000::/1", "-interface", &utun]);
    }

    // Pin VPN internal DNS servers explicitly through `utun` so a local `10.0.0.0/24` LAN
    // never hijacks 10.64.0.1 / 10.0.0.242 / 10.2.0.1 away from our /1 tunnel routes.
    let mut dns_routes = Vec::new();
    for ip in &cfg.dns_servers {
        if let IpAddr::V4(v4) = ip {
            if is_vpn_internal_dns_v4(*v4) {
                let ip_s = v4.to_string();
                if run_cmd("route", &["-n", "add", "-host", &ip_s, "-interface", &utun]).is_err() {
                    let _ = run_cmd("route", &["-n", "change", "-host", &ip_s, "-interface", &utun]);
                }
                dns_routes.push(ip_s);
            }
        }
    }
    if let Ok(json) = serde_json::to_string(&dns_routes) {
        let _ = fs::write(DNS_ROUTES_FILE, json);
    }

    // 5. Configure DNS on active macOS network services
    if !cfg.dns_servers.is_empty() {
        configure_dns_macos(&cfg.dns_servers);
    }

    // 6. Apply pf kill switch + IP split-tunnel bypass routes
    apply_firewall_and_split(cfg, &utun, pinned_pids)?;

    query_stats(&utun)
}

fn configure_dns_macos(dns_servers: &[IpAddr]) {
    let services = active_network_services();
    let mut backup: Vec<(String, Vec<String>)> = Vec::new();
    let dns_strs: Vec<String> = dns_servers.iter().map(|ip| ip.to_string()).collect();

    for svc in services {
        let existing = run_cmd("networksetup", &["-getdnsservers", &svc])
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.trim().parse::<IpAddr>().ok().map(|ip| ip.to_string()))
            .collect();
        backup.push((svc.clone(), existing));

        let mut args = vec!["-setdnsservers".to_string(), svc];
        args.extend(dns_strs.clone());
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        run_cmd_ignore_err("networksetup", &refs);
    }

    if let Ok(json) = serde_json::to_string(&backup) {
        let _ = fs::write(dns_backup_path(), json);
    }
}

pub fn apply_firewall_and_split(
    cfg: &TunnelConfig,
    ifname: &str,
    _pinned_pids: &HashSet<u32>,
) -> Result<()> {
    let utun = fs::read_to_string(IFACE_FILE)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ifname.to_string());

    // Replace previous split-tunnel routes cleanly
    remove_saved_split_routes();

    let (excl_v4, excl_v6) = if cfg.split_tunnel_enabled {
        parse_excluded_ips(&cfg.split_tunnel_ips)
    } else {
        (Vec::new(), Vec::new())
    };

    if cfg.split_tunnel_enabled {
        if let Ok(gw) = fs::read_to_string(GW_FILE) {
            let gw = gw.trim();
            let mut added = Vec::new();
            for s in &excl_v4 {
                let ok = if s.contains('/') {
                    run_cmd("route", &["-n", "add", "-net", s, gw]).is_ok()
                } else {
                    run_cmd("route", &["-n", "add", "-host", s, gw]).is_ok()
                };
                if ok {
                    added.push(s.clone());
                }
            }
            if let Ok(json) = serde_json::to_string(&added) {
                let _ = fs::write(SPLIT_ROUTES_FILE, json);
            }
        }
    }

    run_cmd_ignore_err("pfctl", &["-a", PF_ANCHOR, "-F", "all"]);
    if !cfg.kill_switch && !cfg.block_ipv6 {
        if Path::new(PF_RULES_FILE).exists() {
            let _ = fs::remove_file(PF_RULES_FILE);
            run_cmd_ignore_err("pfctl", &["-f", "/etc/pf.conf"]);
        }
        return Ok(());
    }

    let mut pf = String::with_capacity(512);
    if cfg.kill_switch {
        pf.push_str("pass quick on lo0 all\n");
        let _ = writeln!(pf, "pass quick on {utun} all");
        pf.push_str("pass out quick proto udp from any port 68 to any port 67\n");
        if !cfg.block_ipv6 {
            pf.push_str("pass out quick inet6 proto udp from any port 546 to any port 547\n");
            pf.push_str("pass out quick inet6 proto icmp6 all\n");
        }
        let _ = writeln!(
            pf,
            "pass out quick proto udp to {} port {}",
            cfg.endpoint_ip, cfg.endpoint_port
        );
        if cfg.allow_lan {
            pf.push_str("pass quick to { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16 }\n");
            if !cfg.block_ipv6 {
                pf.push_str("pass quick inet6 to { fe80::/10, fc00::/7 }\n");
            }
        }
        if cfg.split_tunnel_enabled {
            for s in &excl_v4 {
                let _ = writeln!(pf, "pass out quick to {s}");
            }
            if !cfg.block_ipv6 {
                for s in &excl_v6 {
                    let _ = writeln!(pf, "pass out quick inet6 to {s}");
                }
            }
        }
        pf.push_str("block drop out all\n");
    } else if cfg.block_ipv6 {
        pf.push_str("pass quick on lo0 all\n");
        if cfg.endpoint_ip.is_ipv6() {
            let _ = writeln!(
                pf,
                "pass out quick inet6 proto udp to {} port {}",
                cfg.endpoint_ip, cfg.endpoint_port
            );
        }
        if cfg.allow_lan {
            pf.push_str("pass quick inet6 to { fe80::/10, fc00::/7 }\n");
        }
        pf.push_str("block drop out inet6 all\n");
    }

    // Write the anchor rules and explicitly hook `anchor "dev.relayvpn"` on top of stock
    // `/etc/pf.conf` — stock macOS `/etc/pf.conf` does NOT evaluate custom anchors otherwise.
    fs::write(PF_RULES_FILE, pf.as_bytes()).context("Failed to write macOS pf anchor rules")?;
    let base_pf = fs::read_to_string("/etc/pf.conf").unwrap_or_default();
    let combined = format!(
        "{base_pf}\nanchor \"{PF_ANCHOR}\"\nload anchor \"{PF_ANCHOR}\" from \"{PF_RULES_FILE}\"\n"
    );

    let mut child = Command::new("pfctl")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to spawn pfctl")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(combined.as_bytes())?;
    }
    let out = child.wait_with_output().context("Failed waiting for pfctl")?;
    if !out.status.success() {
        return Err(anyhow!(
            "pfctl failed to load firewall rules: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    // Enable pf with a reference-counted token if we don't already hold one.
    if !Path::new(PF_TOKEN_FILE).exists() {
        if let Ok(out) = Command::new("pfctl").arg("-E").output() {
            let text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            for line in text.lines() {
                if let Some(tok) = line.split("Token :").nth(1) {
                    let tok = tok.trim();
                    if !tok.is_empty() {
                        let _ = fs::write(PF_TOKEN_FILE, tok);
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

fn reapply_dns_macos(dns_servers: &[IpAddr]) {
    if dns_servers.is_empty() {
        return;
    }
    let dns_strs: Vec<String> = dns_servers.iter().map(|ip| ip.to_string()).collect();
    for svc in active_network_services() {
        let mut args = vec!["-setdnsservers".to_string(), svc];
        args.extend(dns_strs.clone());
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        run_cmd_ignore_err("networksetup", &refs);
    }
}

/// Detects Wi-Fi / Ethernet default-gateway changes (e.g. roaming or wake from sleep),
/// re-pins the WireGuard endpoint host route to the new physical gateway, and re-applies
/// VPN DNS in case DHCP reset `networksetup` servers on wake.
pub fn maintain_tunnel(cfg: &TunnelConfig, _ifname: &str) {
    let Some(new_gw) = current_default_gateway() else {
        return;
    };
    let old_gw = fs::read_to_string(GW_FILE)
        .ok()
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if new_gw.is_empty() || new_gw == old_gw {
        return;
    }

    let ep_str = cfg.endpoint_ip.to_string();
    if run_cmd("route", &["-n", "change", "-host", &ep_str, &new_gw]).is_err() {
        let _ = run_cmd("route", &["-n", "add", "-host", &ep_str, &new_gw]);
    }
    let _ = fs::write(GW_FILE, &new_gw);
    reapply_dns_macos(&cfg.dns_servers);
}

/// Recovers any leftover utun, pf rules, or DNS overrides left behind by an unclean daemon exit.
pub fn cleanup_stale_state() {
    if Path::new(IFACE_FILE).exists()
        || Path::new(PERSISTENT_DNS_BACKUP_FILE).exists()
        || Path::new(LEGACY_DNS_BACKUP_FILE).exists()
        || Path::new(PF_RULES_FILE).exists()
        || Path::new(PF_TOKEN_FILE).exists()
    {
        teardown_tunnel(DEFAULT_IFACE);
    }
}

pub fn sync_excluded_binaries(_binaries: &[String], _pinned_pids: &HashSet<u32>) {}

pub fn exclude_pid_in_cgroup(_pid: u32) -> Result<()> {
    Ok(())
}

pub fn query_stats(ifname: &str) -> Result<TunnelStats> {
    let utun = fs::read_to_string(IFACE_FILE)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ifname.to_string());

    let Ok(resp) = uapi_request(&utun, "get=1\n\n") else {
        return Ok(TunnelStats::default());
    };
    let mut rx_bytes = 0u64;
    let mut tx_bytes = 0u64;
    let mut handshake = 0u64;
    for line in resp.lines() {
        if let Some(v) = line.strip_prefix("rx_bytes=") {
            rx_bytes = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("tx_bytes=") {
            tx_bytes = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("last_handshake_time_sec=") {
            handshake = v.trim().parse().unwrap_or(0);
        }
    }
    Ok(TunnelStats {
        active: true,
        interface_name: utun,
        rx_bytes,
        tx_bytes,
        last_handshake_epoch_secs: handshake,
    })
}
