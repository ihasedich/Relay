//! Linux interface lifecycle, policy routing (fwmark 51820), DNS configuration,
//! nftables Kill Switch / IPv6 leak protection, and cgroup v2 Split Tunneling.

use crate::netlink_wg::{configure_wireguard, get_device_stats, WgDeviceParams};
use crate::protocol::TunnelStats;
use anyhow::{anyhow, Context, Result};
use multivpn_core::crypto::decode_wg_key;
use multivpn_core::TunnelConfig;
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::process::{Command, Stdio};

pub const DEFAULT_IFACE: &str = "mvpn0";
const FWMARK: u32 = 51820;
const ROUTE_TABLE: &str = "51820";
const NFT_TABLE: &str = "multivpn_ks";
const RESOLV_BACKUP_PATH: &str = "/run/multivpn-resolv.conf.bak";
const SPLIT_CGROUP_NAME: &str = "multivpn_exclude";
const SPLIT_CGROUP_DIR: &str = "/sys/fs/cgroup/multivpn_exclude";
const ROOT_CGROUP_PROCS: &str = "/sys/fs/cgroup/cgroup.procs";

fn run_cmd(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("Failed to execute `{program} {}`", args.join(" ")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(anyhow!(
            "`{program} {}` failed ({}): {}{}",
            args.join(" "),
            out.status,
            stderr.trim(),
            if stdout.trim().is_empty() {
                String::new()
            } else {
                format!(" | {}", stdout.trim())
            }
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

fn is_systemd_resolved_active() -> bool {
    Command::new("resolvectl")
        .arg("status")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn validate_ifname(ifname: &str) -> Result<()> {
    if ifname.is_empty()
        || ifname.len() > 15
        || !ifname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(anyhow!("Invalid interface name: '{ifname}'"));
    }
    Ok(())
}

/// Ensures the unified cgroup v2 directory `/sys/fs/cgroup/multivpn_exclude` exists.
pub fn ensure_split_cgroup() -> bool {
    if !Path::new("/sys/fs/cgroup/cgroup.controllers").exists() {
        return false;
    }
    fs::create_dir_all(SPLIT_CGROUP_DIR).is_ok()
}

/// Moves any processes in `multivpn_exclude` back to the root cgroup and removes the directory.
pub fn cleanup_split_cgroup() {
    let procs_path = Path::new(SPLIT_CGROUP_DIR).join("cgroup.procs");
    if let Ok(contents) = fs::read_to_string(&procs_path) {
        for line in contents.lines() {
            let pid = line.trim();
            if !pid.is_empty() {
                let _ = fs::write(ROOT_CGROUP_PROCS, pid);
            }
        }
    }
    let _ = fs::remove_dir(SPLIT_CGROUP_DIR);
}

/// Moves a single PID into `/sys/fs/cgroup/multivpn_exclude` so it (and any children it spawns)
/// bypass the VPN tunnel.
pub fn exclude_pid_in_cgroup(pid: u32) -> Result<()> {
    if !ensure_split_cgroup() {
        return Err(anyhow!("Linux cgroup v2 is unavailable on /sys/fs/cgroup"));
    }
    let procs_path = Path::new(SPLIT_CGROUP_DIR).join("cgroup.procs");
    fs::write(&procs_path, pid.to_string())
        .with_context(|| format!("Failed to add PID {pid} to {SPLIT_CGROUP_DIR}"))?;
    Ok(())
}

/// Scans `/proc` and ensures all running processes matching `binaries` are in `multivpn_exclude`.
/// Any PID previously in `multivpn_exclude` that is neither matched nor in `pinned_pids` is
/// returned to the root cgroup.
pub fn sync_excluded_binaries(binaries: &[String], pinned_pids: &HashSet<u32>) {
    if binaries.is_empty() && pinned_pids.is_empty() {
        // Move everything back to root cgroup if nothing is excluded
        let procs_path = Path::new(SPLIT_CGROUP_DIR).join("cgroup.procs");
        if let Ok(contents) = fs::read_to_string(&procs_path) {
            for line in contents.lines() {
                let pid = line.trim();
                if !pid.is_empty() {
                    let _ = fs::write(ROOT_CGROUP_PROCS, pid);
                }
            }
        }
        return;
    }

    if !ensure_split_cgroup() {
        return;
    }

    let targets: Vec<String> = binaries
        .iter()
        .map(|b| b.trim().to_ascii_lowercase())
        .filter(|b| !b.is_empty())
        .collect();

    let procs_path = Path::new(SPLIT_CGROUP_DIR).join("cgroup.procs");
    let currently_excluded: HashSet<u32> = fs::read_to_string(&procs_path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .collect();

    let mut matched_pids: HashSet<u32> = HashSet::new();

    if !targets.is_empty() {
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(pid) = name.to_string_lossy().parse::<u32>().ok() else {
                    continue;
                };
                if pid <= 2 {
                    continue;
                }
                let p = entry.path();
                let comm = fs::read_to_string(p.join("comm"))
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                let exe_name = fs::read_link(p.join("exe"))
                    .ok()
                    .and_then(|pb| pb.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()))
                    .unwrap_or_default();

                let is_match = targets.iter().any(|t| {
                    (!comm.is_empty() && (comm == *t || comm.starts_with(t.as_str())))
                        || (!exe_name.is_empty() && exe_name == *t)
                });
                if is_match {
                    matched_pids.insert(pid);
                    if !currently_excluded.contains(&pid) {
                        let _ = fs::write(&procs_path, pid.to_string());
                    }
                }
            }
        }
    }

    // Move back any PID that is no longer excluded and wasn't explicitly launched-excluded
    for pid in currently_excluded {
        if !matched_pids.contains(&pid) && !pinned_pids.contains(&pid) {
            let _ = fs::write(ROOT_CGROUP_PROCS, pid.to_string());
        }
    }
}

/// Validates and splits user-provided excluded IP / CIDR entries into IPv4 and IPv6 lists.
fn parse_excluded_ips(entries: &[String]) -> (Vec<String>, Vec<String>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    for raw in entries {
        let s = raw.trim();
        if s.is_empty() {
            continue;
        }
        if let Some((ip_part, prefix_part)) = s.split_once('/') {
            if let Ok(prefix) = prefix_part.parse::<u8>() {
                if let Ok(ip) = ip_part.parse::<Ipv4Addr>() {
                    if prefix <= 32 {
                        v4.push(format!("{ip}/{prefix}"));
                    }
                } else if let Ok(ip) = ip_part.parse::<Ipv6Addr>() {
                    if prefix <= 128 {
                        v6.push(format!("{ip}/{prefix}"));
                    }
                }
            }
        } else if let Ok(ip) = s.parse::<Ipv4Addr>() {
            v4.push(ip.to_string());
        } else if let Ok(ip) = s.parse::<Ipv6Addr>() {
            v6.push(ip.to_string());
        }
    }
    (v4, v6)
}

/// Tears down any active MultiVPN interface, policy routing rules, DNS overrides,
/// split-tunnel cgroup, and nftables kill-switch table cleanly and idempotently.
pub fn teardown_tunnel(ifname: &str) {
    let iface = if ifname.is_empty() {
        DEFAULT_IFACE
    } else {
        ifname
    };

    // 1. Remove nftables kill-switch / split-tunnel / IPv6 leak rules
    run_cmd_ignore_err("nft", &["delete", "table", "inet", NFT_TABLE]);

    // 2. Return any split-tunneled processes to root cgroup and clean directory
    cleanup_split_cgroup();

    // 3. Restore /etc/resolv.conf if we backed it up (fallback mode)
    if Path::new(RESOLV_BACKUP_PATH).exists() {
        if let Ok(backup) = fs::read(RESOLV_BACKUP_PATH) {
            let _ = fs::write("/etc/resolv.conf", backup);
        }
        let _ = fs::remove_file(RESOLV_BACKUP_PATH);
    }

    // 4. Remove our policy routing rules (loop to clear any stale duplicates)
    let fwmark_str = FWMARK.to_string();
    for _ in 0..4 {
        let rc = Command::new("ip")
            .args(["-4", "rule", "del", "not", "fwmark", &fwmark_str, "table", ROUTE_TABLE])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !rc.map(|s| s.success()).unwrap_or(false) {
            break;
        }
    }
    for _ in 0..4 {
        let rc = Command::new("ip")
            .args(["-4", "rule", "del", "table", "main", "suppress_prefixlength", "0"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !rc.map(|s| s.success()).unwrap_or(false) {
            break;
        }
    }
    for _ in 0..4 {
        let rc = Command::new("ip")
            .args(["-6", "rule", "del", "not", "fwmark", &fwmark_str, "table", ROUTE_TABLE])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !rc.map(|s| s.success()).unwrap_or(false) {
            break;
        }
    }
    for _ in 0..4 {
        let rc = Command::new("ip")
            .args(["-6", "rule", "del", "table", "main", "suppress_prefixlength", "0"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !rc.map(|s| s.success()).unwrap_or(false) {
            break;
        }
    }

    // 5. Delete WireGuard interface (also clears routes on table 51820 & resolvectl link state)
    run_cmd_ignore_err("ip", &["link", "del", "dev", iface]);
}

/// Brings up a full kernel WireGuard tunnel with policy routing, DNS, split tunneling,
/// and optional kill switch. Automatically rolls back on error.
pub fn bring_up_tunnel(cfg: &TunnelConfig, pinned_pids: &HashSet<u32>) -> Result<TunnelStats> {
    let ifname = if cfg.interface_name.is_empty() {
        DEFAULT_IFACE
    } else {
        cfg.interface_name.as_str()
    };
    validate_ifname(ifname)?;

    // Clean any previous tunnel first for seamless provider/server switching.
    teardown_tunnel(ifname);

    match bring_up_inner(cfg, ifname, pinned_pids) {
        Ok(stats) => Ok(stats),
        Err(err) => {
            teardown_tunnel(ifname);
            Err(err)
        }
    }
}

fn bring_up_inner(
    cfg: &TunnelConfig,
    ifname: &str,
    pinned_pids: &HashSet<u32>,
) -> Result<TunnelStats> {
    let private_key = decode_wg_key(&cfg.private_key)?;
    let peer_public_key = decode_wg_key(&cfg.peer_public_key)?;

    // 1. Create kernel WireGuard link (automatically loads wireguard.ko via kernel request_module)
    run_cmd("ip", &["link", "add", "dev", ifname, "type", "wireguard"])
        .context("Failed to create kernel WireGuard interface (check kernel wireguard support)")?;

    // 2. Configure WireGuard keys, endpoint, fwmark, AllowedIPs via pure-Rust Generic Netlink
    configure_wireguard(&WgDeviceParams {
        ifname: ifname.to_string(),
        private_key,
        fwmark: FWMARK,
        peer_public_key,
        endpoint: SocketAddr::new(cfg.endpoint_ip, cfg.endpoint_port),
        persistent_keepalive: cfg.persistent_keepalive,
        allow_ipv6: cfg.address_v6.is_some(),
    })?;

    // 3. Assign tunnel IPv4 & optional IPv6 addresses
    run_cmd("ip", &["-4", "addr", "add", &cfg.address_v4, "dev", ifname])?;
    if let Some(addr_v6) = &cfg.address_v6 {
        run_cmd("ip", &["-6", "addr", "add", addr_v6, "dev", ifname])?;
    }

    // 4. Bring interface up with configured MTU
    let mtu_str = cfg.mtu.to_string();
    run_cmd("ip", &["link", "set", "mtu", &mtu_str, "up", "dev", ifname])?;

    // 5. Configure fwmark policy routing (zero routing loops, preserves LAN & dynamic gateway changes)
    let fwmark_str = FWMARK.to_string();
    run_cmd(
        "ip",
        &["-4", "route", "replace", "0.0.0.0/0", "dev", ifname, "table", ROUTE_TABLE],
    )?;
    run_cmd(
        "ip",
        &["-4", "rule", "add", "not", "fwmark", &fwmark_str, "table", ROUTE_TABLE],
    )?;
    run_cmd(
        "ip",
        &["-4", "rule", "add", "table", "main", "suppress_prefixlength", "0"],
    )?;

    if cfg.address_v6.is_some() {
        run_cmd(
            "ip",
            &["-6", "route", "replace", "::/0", "dev", ifname, "table", ROUTE_TABLE],
        )?;
        run_cmd(
            "ip",
            &["-6", "rule", "add", "not", "fwmark", &fwmark_str, "table", ROUTE_TABLE],
        )?;
        run_cmd(
            "ip",
            &["-6", "rule", "add", "table", "main", "suppress_prefixlength", "0"],
        )?;
    }

    // 6. Configure DNS (prefer systemd-resolved; fallback to /etc/resolv.conf backup)
    if !cfg.dns_servers.is_empty() {
        configure_dns(ifname, &cfg.dns_servers)?;
    }

    // 7. Apply nftables Kill Switch, IPv6 leak protection, and Split Tunneling
    apply_firewall_and_split(cfg, ifname, pinned_pids)?;

    query_stats(ifname)
}

/// Live-updates nftables rules + cgroup PID exclusions without dropping the active tunnel.
pub fn apply_firewall_and_split(
    cfg: &TunnelConfig,
    ifname: &str,
    pinned_pids: &HashSet<u32>,
) -> Result<()> {
    let split_cgroup_ready = if cfg.split_tunnel_enabled {
        let ok = ensure_split_cgroup();
        if ok {
            sync_excluded_binaries(&cfg.split_tunnel_binaries, pinned_pids);
        }
        ok
    } else {
        sync_excluded_binaries(&[], &HashSet::new());
        false
    };

    // Always recreate our table atomically so rule updates are clean and idempotent
    run_cmd_ignore_err("nft", &["delete", "table", "inet", NFT_TABLE]);

    let (excl_v4, excl_v6) = if cfg.split_tunnel_enabled {
        parse_excluded_ips(&cfg.split_tunnel_ips)
    } else {
        (Vec::new(), Vec::new())
    };
    let need_split_rules =
        cfg.split_tunnel_enabled && (split_cgroup_ready || !excl_v4.is_empty() || !excl_v6.is_empty());

    if !cfg.kill_switch && !cfg.block_ipv6 && !need_split_rules {
        return Ok(());
    }

    let tunnel_v4 = cfg
        .address_v4
        .split('/')
        .next()
        .unwrap_or(&cfg.address_v4)
        .trim();

    let ruleset = build_nft_ruleset(
        ifname,
        tunnel_v4,
        cfg.kill_switch,
        cfg.allow_lan,
        cfg.block_ipv6,
        need_split_rules,
        split_cgroup_ready,
        &excl_v4,
        &excl_v6,
    );

    let mut child = Command::new("nft")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to spawn `nft` for firewall / split tunneling")?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(ruleset.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(anyhow!(
            "nftables rule setup failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn build_nft_ruleset(
    ifname: &str,
    tunnel_v4: &str,
    kill_switch: bool,
    allow_lan: bool,
    block_ipv6: bool,
    need_split_rules: bool,
    split_cgroup_ready: bool,
    excl_v4: &[String],
    excl_v6: &[String],
) -> String {
    let mut ruleset = String::new();
    ruleset.push_str(&format!("table inet {NFT_TABLE} {{\n"));

    if need_split_rules {
        // Route hook marks packets from excluded apps/IPs with fwmark 51820, triggering
        // Linux reroute (`ip_route_me_harder`) out the physical gateway instead of mvpn0.
        ruleset.push_str("  chain split_route {\n");
        ruleset.push_str("    type route hook output priority mangle; policy accept;\n");
        if split_cgroup_ready {
            ruleset.push_str(&format!(
                "    socket cgroupv2 level 1 \"{SPLIT_CGROUP_NAME}\" meta mark set {FWMARK}\n"
            ));
        }
        if !excl_v4.is_empty() {
            ruleset.push_str(&format!(
                "    ip daddr {{ {} }} meta mark set {FWMARK}\n",
                excl_v4.join(", ")
            ));
        }
        if !excl_v6.is_empty() && !block_ipv6 {
            ruleset.push_str(&format!(
                "    ip6 daddr {{ {} }} meta mark set {FWMARK}\n",
                excl_v6.join(", ")
            ));
        }
        ruleset.push_str("  }\n");

        // Masquerade any re-routed packet whose socket initially bound the tunnel's 10.x IP
        // so the physical interface transmits with its real LAN source address.
        if tunnel_v4.parse::<Ipv4Addr>().is_ok() {
            ruleset.push_str("  chain split_nat {\n");
            ruleset.push_str("    type nat hook postrouting priority srcnat; policy accept;\n");
            ruleset.push_str(&format!(
                "    ip saddr {tunnel_v4} oifname != \"{ifname}\" oifname != \"lo\" masquerade\n"
            ));
            ruleset.push_str("  }\n");
        }
    }

    if kill_switch {
        ruleset.push_str("  chain output {\n");
        ruleset.push_str("    type filter hook output priority 0; policy drop;\n");
        ruleset.push_str("    oifname \"lo\" accept\n");
        if block_ipv6 {
            // Even when split-tunneling, block IPv6 if IPv6 leak block is active
            ruleset.push_str("    meta nfproto ipv6 oifname != \"lo\" drop\n");
        }
        ruleset.push_str(&format!("    meta mark {FWMARK} accept\n"));
        ruleset.push_str(&format!("    oifname \"{ifname}\" accept\n"));
        // Allow DHCP renewals so underlying physical link stays alive
        ruleset.push_str("    udp sport 68 udp dport 67 accept\n");
        if allow_lan {
            ruleset.push_str(
                "    ip daddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 224.0.0.0/4 } accept\n",
            );
            if !block_ipv6 {
                ruleset.push_str("    ip6 daddr { fe80::/10, fc00::/7, ff02::/16 } accept\n");
            }
        }
        ruleset.push_str("  }\n");
    } else if block_ipv6 {
        ruleset.push_str("  chain output {\n");
        ruleset.push_str("    type filter hook output priority 0; policy accept;\n");
        ruleset.push_str("    oifname \"lo\" accept\n");
        if allow_lan {
            ruleset.push_str("    ip6 daddr { fe80::/10, fc00::/7 } accept\n");
        }
        ruleset.push_str("    meta nfproto ipv6 drop\n");
        ruleset.push_str("  }\n");
    }

    ruleset.push_str("}\n");
    ruleset
}

fn configure_dns(ifname: &str, dns_servers: &[IpAddr]) -> Result<()> {
    if is_systemd_resolved_active() {
        let mut args: Vec<String> = vec!["dns".into(), ifname.into()];
        for ip in dns_servers {
            args.push(ip.to_string());
        }
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        run_cmd("resolvectl", &refs)?;
        run_cmd("resolvectl", &["domain", ifname, "~."])?;
        Ok(())
    } else {
        if !Path::new(RESOLV_BACKUP_PATH).exists() {
            if let Ok(existing) = fs::read("/etc/resolv.conf") {
                let _ = fs::write(RESOLV_BACKUP_PATH, existing);
            }
        }
        let mut content = String::from("# Generated by MultiVPN\n");
        for ip in dns_servers {
            content.push_str(&format!("nameserver {ip}\n"));
        }
        fs::write("/etc/resolv.conf", content)
            .context("Failed to write /etc/resolv.conf for VPN DNS")?;
        Ok(())
    }
}

/// Queries live RX/TX stats for the active WireGuard interface via Netlink.
pub fn query_stats(ifname: &str) -> Result<TunnelStats> {
    let iface = if ifname.is_empty() {
        DEFAULT_IFACE
    } else {
        ifname
    };
    match get_device_stats(iface) {
        Ok(wg) => Ok(TunnelStats {
            active: true,
            interface_name: iface.to_string(),
            rx_bytes: wg.rx_bytes,
            tx_bytes: wg.tx_bytes,
            last_handshake_epoch_secs: wg.last_handshake_epoch_secs,
        }),
        Err(_) => Ok(TunnelStats {
            active: false,
            interface_name: iface.to_string(),
            rx_bytes: 0,
            tx_bytes: 0,
            last_handshake_epoch_secs: 0,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_split_tunnel_nft_ruleset() {
        let ruleset = build_nft_ruleset(
            "mvpn0",
            "10.101.9.157",
            true,
            true,
            true,
            true,
            true,
            &["1.1.1.1".into(), "192.168.50.0/24".into()],
            &[],
        );
        assert!(ruleset.contains("type route hook output priority mangle"));
        assert!(ruleset.contains("socket cgroupv2 level 1 \"multivpn_exclude\" meta mark set 51820"));
        assert!(ruleset.contains("ip daddr { 1.1.1.1, 192.168.50.0/24 } meta mark set 51820"));
        assert!(ruleset.contains("ip saddr 10.101.9.157 oifname != \"mvpn0\" oifname != \"lo\" masquerade"));
    }

    #[test]
    fn parses_valid_and_rejects_malformed_split_ips() {
        let (v4, v6) = parse_excluded_ips(&[
            "8.8.8.8".into(),
            "10.0.0.0/24".into(),
            "not-an-ip".into(),
            "2606:4700::/32".into(),
            "999.999.999.999".into(),
        ]);
        assert_eq!(v4, vec!["8.8.8.8", "10.0.0.0/24"]);
        assert_eq!(v6, vec!["2606:4700::/32"]);
    }
}
