//! Linux interface lifecycle, policy routing (fwmark 51820), DNS configuration,
//! nftables Kill Switch / IPv6 leak protection / TCP MSS clamping / strict rp_filter support,
//! and net_cls / cgroup v2 Split Tunneling.

use crate::netlink_wg::{configure_wireguard, get_device_stats, WgDeviceParams};
use crate::protocol::TunnelStats;
use anyhow::{anyhow, Context, Result};
use relay_core::crypto::decode_wg_key;
use relay_core::TunnelConfig;
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const DEFAULT_IFACE: &str = "relay0";
const FWMARK: u32 = 51820;
const ROUTE_TABLE: &str = "51820";
const RULE_PREF_DNS: &str = "1000";
const RULE_PREF_SUPPRESS_MAIN: &str = "1010";
const RULE_PREF_TUNNEL: &str = "1020";
const NFT_TABLE: &str = "relay_ks";
const RESOLV_BACKUP_PATH: &str = "/run/relay-resolv.conf.bak";
const RESOLV_SYMLINK_BACKUP_PATH: &str = "/run/relay-resolv.conf.link";
const RESOLV_DESIRED_PATH: &str = "/run/relay-resolv.conf.desired";
const RESOLV_TMP_PATH: &str = "/etc/resolv.conf.relay.tmp";

/// Unique `net_cls.classid` tag (`0x00133701` = 1259265) matched by core `nftables` `meta cgroup`.
/// Built directly into `nf_tables` (`nft_meta`) with zero external kernel module dependency and
/// without disturbing `systemd`'s unified cgroup v2 process hierarchy.
const SPLIT_NET_CLS_CLASSID: u32 = 0x0013_3701;
const SPLIT_CGROUP_NAME: &str = "relay_exclude";
const NET_CLS_SYS_ROOT: &str = "/sys/fs/cgroup/net_cls";
const NET_CLS_FALLBACK_ROOT: &str = "/run/relay/net_cls";
const CGROUP_V2_DIR: &str = "/sys/fs/cgroup/relay_exclude";
const CGROUP_V2_ROOT_PROCS: &str = "/sys/fs/cgroup/cgroup.procs";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitCgroupMode {
    None,
    /// Preferred: Linux `net_cls` cgroup + `meta cgroup 0x00133701` (zero external nft modules).
    NetCls,
    /// Fallback: unified cgroup v2 + `socket cgroupv2 level 1`.
    CgroupV2,
}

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

/// Pure helper determining whether `/etc/resolv.conf` actually routes DNS through
/// `systemd-resolved`'s local stub (`127.0.0.53`).
///
/// On many Linux distros (e.g. Arch/Manjaro/Fedora/Debian with NetworkManager),
/// `systemd-resolved` is running in `foreign` mode while `/etc/resolv.conf` points
/// directly at the LAN router (`192.168.x.1`). In that mode calling `resolvectl dns`
/// alone has NO effect on system DNS resolution and leaks or blocks all DNS queries!
fn uses_systemd_resolved_stub_content(
    resolved_active: bool,
    symlink_target: Option<&str>,
    resolv_conf: &str,
) -> bool {
    if !resolved_active {
        return false;
    }
    if let Some(target) = symlink_target {
        if target.contains("systemd/resolve/stub-resolv.conf") {
            return true;
        }
    }
    resolv_conf.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            return false;
        }
        let mut parts = trimmed.split_whitespace();
        matches!((parts.next(), parts.next()), (Some("nameserver"), Some("127.0.0.53")))
    })
}

fn uses_systemd_resolved_stub() -> bool {
    if !is_systemd_resolved_active() {
        return false;
    }
    let symlink_target = fs::read_link("/etc/resolv.conf")
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    let content = fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    uses_systemd_resolved_stub_content(true, symlink_target.as_deref(), &content)
}

/// Returns true for private/CGNAT DNS addresses used internally by Mullvad (`10.64.0.1`,
/// `100.64.0.x`), PIA (`10.0.0.242`), and Proton (`10.2.0.1`).
fn is_vpn_internal_dns_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10 || (o[0] == 100 && (o[1] & 0xC0) == 64)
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

/// Locates or mounts a `net_cls` cgroup root, returning `(root_dir, exclude_dir)`.
fn resolve_net_cls_dirs() -> Option<(PathBuf, PathBuf)> {
    // 1. Check standard system mount (`/sys/fs/cgroup/net_cls`)
    let sys_root = PathBuf::from(NET_CLS_SYS_ROOT);
    if sys_root.join("net_cls.classid").exists() {
        return Some((sys_root.clone(), sys_root.join(SPLIT_CGROUP_NAME)));
    }

    // 2. Check our dedicated fallback mount (`/run/relay/net_cls`)
    let run_root = PathBuf::from(NET_CLS_FALLBACK_ROOT);
    if run_root.join("net_cls.classid").exists() {
        return Some((run_root.clone(), run_root.join(SPLIT_CGROUP_NAME)));
    }

    // 3. Try mounting `net_cls` at `/run/relay/net_cls`
    if fs::create_dir_all(&run_root).is_ok() {
        let mounted = Command::new("mount")
            .args([
                "-t",
                "cgroup",
                "-o",
                "net_cls",
                "net_cls",
                NET_CLS_FALLBACK_ROOT,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if mounted && run_root.join("net_cls.classid").exists() {
            return Some((run_root.clone(), run_root.join(SPLIT_CGROUP_NAME)));
        }
    }

    None
}

/// Ensures the split-tunnel cgroup exists and returns which backend is active.
/// Prefers `net_cls` (works everywhere with `CONFIG_CGROUP_NET_CLASSID=y`, zero `nft_socket` module).
pub fn ensure_split_cgroup() -> SplitCgroupMode {
    if let Some((_root, excl_dir)) = resolve_net_cls_dirs() {
        if fs::create_dir_all(&excl_dir).is_ok() {
            let classid_path = excl_dir.join("net_cls.classid");
            if fs::write(&classid_path, SPLIT_NET_CLS_CLASSID.to_string()).is_ok() {
                return SplitCgroupMode::NetCls;
            }
        }
    }

    if Path::new("/sys/fs/cgroup/cgroup.controllers").exists()
        && fs::create_dir_all(CGROUP_V2_DIR).is_ok()
    {
        return SplitCgroupMode::CgroupV2;
    }

    SplitCgroupMode::None
}

fn active_cgroup_paths(mode: SplitCgroupMode) -> Option<(PathBuf, PathBuf)> {
    match mode {
        SplitCgroupMode::NetCls => {
            let (root, excl) = resolve_net_cls_dirs()?;
            Some((root.join("cgroup.procs"), excl.join("cgroup.procs")))
        }
        SplitCgroupMode::CgroupV2 => Some((
            PathBuf::from(CGROUP_V2_ROOT_PROCS),
            Path::new(CGROUP_V2_DIR).join("cgroup.procs"),
        )),
        SplitCgroupMode::None => None,
    }
}

/// Returns any excluded processes back to the root cgroup and cleans up our exclusion directories.
pub fn cleanup_split_cgroup() {
    for root_str in [NET_CLS_SYS_ROOT, NET_CLS_FALLBACK_ROOT] {
        let root = Path::new(root_str);
        let excl = root.join(SPLIT_CGROUP_NAME);
        let excl_procs = excl.join("cgroup.procs");
        let root_procs = root.join("cgroup.procs");
        if let Ok(contents) = fs::read_to_string(&excl_procs) {
            for line in contents.lines() {
                let pid = line.trim();
                if !pid.is_empty() {
                    let _ = fs::write(&root_procs, pid);
                }
            }
        }
        let _ = fs::remove_dir(&excl);
    }

    let v2_procs = Path::new(CGROUP_V2_DIR).join("cgroup.procs");
    if let Ok(contents) = fs::read_to_string(&v2_procs) {
        for line in contents.lines() {
            let pid = line.trim();
            if !pid.is_empty() {
                let _ = fs::write(CGROUP_V2_ROOT_PROCS, pid);
            }
        }
    }
    let _ = fs::remove_dir(CGROUP_V2_DIR);
}

/// Moves a single PID into the active split-tunnel exclusion cgroup so it (and any children it spawns)
/// bypass the VPN tunnel.
pub fn exclude_pid_in_cgroup(pid: u32) -> Result<()> {
    let mode = ensure_split_cgroup();
    let Some((_root_procs, excl_procs)) = active_cgroup_paths(mode) else {
        return Err(anyhow!(
            "Linux split-tunnel cgroup (net_cls / cgroup v2) is unavailable"
        ));
    };
    fs::write(&excl_procs, pid.to_string())
        .with_context(|| format!("Failed to add PID {pid} to {}", excl_procs.display()))?;
    Ok(())
}

/// Scans `/proc` and ensures all running processes matching `binaries` are in the exclusion cgroup.
/// Any PID previously excluded that is neither matched nor in `pinned_pids` is returned to root.
pub fn sync_excluded_binaries(binaries: &[String], pinned_pids: &HashSet<u32>) {
    if binaries.is_empty() && pinned_pids.is_empty() {
        for mode in [SplitCgroupMode::NetCls, SplitCgroupMode::CgroupV2] {
            if let Some((root_procs, excl_procs)) = active_cgroup_paths(mode) {
                if let Ok(contents) = fs::read_to_string(&excl_procs) {
                    for line in contents.lines() {
                        let pid = line.trim();
                        if !pid.is_empty() {
                            let _ = fs::write(&root_procs, pid);
                        }
                    }
                }
            }
        }
        return;
    }

    let mode = ensure_split_cgroup();
    let Some((root_procs, excl_procs)) = active_cgroup_paths(mode) else {
        return;
    };

    let targets: Vec<String> = binaries
        .iter()
        .map(|b| b.trim().to_ascii_lowercase())
        .filter(|b| !b.is_empty())
        .collect();

    let currently_excluded: HashSet<u32> = fs::read_to_string(&excl_procs)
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
                        let _ = fs::write(&excl_procs, pid.to_string());
                    }
                }
            }
        }
    }

    // Move back any PID that is no longer excluded and wasn't explicitly launched-excluded
    for pid in currently_excluded {
        if !matched_pids.contains(&pid) && !pinned_pids.contains(&pid) {
            let _ = fs::write(&root_procs, pid.to_string());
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

fn delete_rules_at_pref(family: &str, pref: &str) {
    for _ in 0..8 {
        let rc = Command::new("ip")
            .args([family, "rule", "del", "pref", pref])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !rc.map(|s| s.success()).unwrap_or(false) {
            break;
        }
    }
}

fn write_resolv_conf_atomic(content: &str) -> Result<()> {
    fs::write(RESOLV_TMP_PATH, content)
        .with_context(|| format!("Failed to write {RESOLV_TMP_PATH}"))?;
    fs::rename(RESOLV_TMP_PATH, "/etc/resolv.conf").with_context(|| {
        let _ = fs::remove_file(RESOLV_TMP_PATH);
        "Failed to atomically replace /etc/resolv.conf for VPN DNS"
    })?;
    Ok(())
}

fn restore_resolv_conf() {
    let _ = fs::remove_file(RESOLV_DESIRED_PATH);
    let _ = fs::remove_file(RESOLV_TMP_PATH);

    if Path::new(RESOLV_SYMLINK_BACKUP_PATH).exists() {
        if let Ok(target) = fs::read_to_string(RESOLV_SYMLINK_BACKUP_PATH) {
            let target = target.trim();
            if !target.is_empty() {
                let _ = fs::remove_file("/etc/resolv.conf");
                let _ = std::os::unix::fs::symlink(target, "/etc/resolv.conf");
            }
        }
        let _ = fs::remove_file(RESOLV_SYMLINK_BACKUP_PATH);
        let _ = fs::remove_file(RESOLV_BACKUP_PATH);
    } else if Path::new(RESOLV_BACKUP_PATH).exists() {
        if let Ok(backup) = fs::read(RESOLV_BACKUP_PATH) {
            let _ = fs::write("/etc/resolv.conf", backup);
        }
        let _ = fs::remove_file(RESOLV_BACKUP_PATH);
    }
}

/// Tears down any active Relay interface, policy routing rules, DNS overrides,
/// split-tunnel cgroup, and nftables kill-switch table cleanly and idempotently.
pub fn teardown_tunnel(ifname: &str) {
    let iface = if ifname.is_empty() {
        DEFAULT_IFACE
    } else {
        ifname
    };

    run_cmd_ignore_err("nft", &["delete", "table", "inet", NFT_TABLE]);
    cleanup_split_cgroup();
    restore_resolv_conf();

    // Remove prioritized policy routing rules (v4 & v6)
    for fam in ["-4", "-6"] {
        delete_rules_at_pref(fam, RULE_PREF_DNS);
        delete_rules_at_pref(fam, RULE_PREF_SUPPRESS_MAIN);
        delete_rules_at_pref(fam, RULE_PREF_TUNNEL);
    }

    // Also remove any legacy unprioritized rules left by an older daemon version
    let fwmark_str = FWMARK.to_string();
    for fam in ["-4", "-6"] {
        for _ in 0..4 {
            let rc = Command::new("ip")
                .args([fam, "rule", "del", "not", "fwmark", &fwmark_str, "table", ROUTE_TABLE])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if !rc.map(|s| s.success()).unwrap_or(false) {
                break;
            }
        }
        for _ in 0..4 {
            let rc = Command::new("ip")
                .args([fam, "rule", "del", "table", "main", "suppress_prefixlength", "0"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if !rc.map(|s| s.success()).unwrap_or(false) {
                break;
            }
        }
    }

    run_cmd_ignore_err("ip", &["link", "del", "dev", iface]);
    run_cmd_ignore_err("resolvectl", &["flush-caches"]);
}

/// Brings up a full kernel WireGuard tunnel with policy routing, DNS, split tunneling,
/// strict `rp_filter` support, TCP MSS clamping, and optional kill switch.
/// Automatically rolls back on error.
pub fn bring_up_tunnel(cfg: &TunnelConfig, pinned_pids: &HashSet<u32>) -> Result<TunnelStats> {
    let ifname = if cfg.interface_name.is_empty() {
        DEFAULT_IFACE
    } else {
        cfg.interface_name.as_str()
    };
    validate_ifname(ifname)?;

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

    // Required for policy routing with `not fwmark` on Linux systems with strict `rp_filter=1`.
    let _ = fs::write("/proc/sys/net/ipv4/conf/all/src_valid_mark", "1\n");

    run_cmd("ip", &["link", "add", "dev", ifname, "type", "wireguard"])
        .context("Failed to create kernel WireGuard interface (check kernel wireguard support)")?;

    configure_wireguard(&WgDeviceParams {
        ifname: ifname.to_string(),
        private_key,
        fwmark: FWMARK,
        peer_public_key,
        endpoint: SocketAddr::new(cfg.endpoint_ip, cfg.endpoint_port),
        persistent_keepalive: cfg.persistent_keepalive,
        allow_ipv6: cfg.address_v6.is_some(),
    })?;

    run_cmd("ip", &["-4", "addr", "add", &cfg.address_v4, "dev", ifname])?;
    if let Some(addr_v6) = &cfg.address_v6 {
        run_cmd("ip", &["-6", "addr", "add", addr_v6, "dev", ifname])?;
    }

    let mtu_str = cfg.mtu.to_string();
    run_cmd("ip", &["link", "set", "mtu", &mtu_str, "up", "dev", ifname])?;

    let fwmark_str = FWMARK.to_string();
    run_cmd(
        "ip",
        &["-4", "route", "replace", "0.0.0.0/0", "dev", ifname, "table", ROUTE_TABLE],
    )?;
    run_cmd(
        "ip",
        &[
            "-4", "rule", "add", "not", "fwmark", &fwmark_str, "table", ROUTE_TABLE, "pref",
            RULE_PREF_TUNNEL,
        ],
    )?;
    run_cmd(
        "ip",
        &[
            "-4", "rule", "add", "table", "main", "suppress_prefixlength", "0", "pref",
            RULE_PREF_SUPPRESS_MAIN,
        ],
    )?;

    // Ensure VPN internal DNS servers (10.64.0.1, 10.0.0.242, 10.2.0.1, etc.) ALWAYS route
    // through `relay0` (pref 1000) even if the user's local LAN is `10.0.0.0/24` in `table main`!
    for ip in &cfg.dns_servers {
        match ip {
            IpAddr::V4(v4) if is_vpn_internal_dns_v4(*v4) => {
                let cidr = format!("{v4}/32");
                let _ = run_cmd(
                    "ip",
                    &["-4", "rule", "add", "to", &cidr, "table", ROUTE_TABLE, "pref", RULE_PREF_DNS],
                );
            }
            IpAddr::V6(v6) if cfg.address_v6.is_some() => {
                let cidr = format!("{v6}/128");
                let _ = run_cmd(
                    "ip",
                    &["-6", "rule", "add", "to", &cidr, "table", ROUTE_TABLE, "pref", RULE_PREF_DNS],
                );
            }
            _ => {}
        }
    }

    if cfg.address_v6.is_some() {
        run_cmd(
            "ip",
            &["-6", "route", "replace", "::/0", "dev", ifname, "table", ROUTE_TABLE],
        )?;
        run_cmd(
            "ip",
            &[
                "-6", "rule", "add", "not", "fwmark", &fwmark_str, "table", ROUTE_TABLE, "pref",
                RULE_PREF_TUNNEL,
            ],
        )?;
        run_cmd(
            "ip",
            &[
                "-6", "rule", "add", "table", "main", "suppress_prefixlength", "0", "pref",
                RULE_PREF_SUPPRESS_MAIN,
            ],
        )?;
    }

    if !cfg.dns_servers.is_empty() {
        configure_dns(ifname, &cfg.dns_servers)?;
    }

    apply_firewall_and_split(cfg, ifname, pinned_pids)?;

    query_stats(ifname)
}

fn apply_nft_ruleset(ruleset: &str) -> Result<()> {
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

/// Live-updates nftables rules + cgroup PID exclusions atomically without dropping the active tunnel.
pub fn apply_firewall_and_split(
    cfg: &TunnelConfig,
    ifname: &str,
    pinned_pids: &HashSet<u32>,
) -> Result<()> {
    let split_mode = if cfg.split_tunnel_enabled {
        let mode = ensure_split_cgroup();
        if mode != SplitCgroupMode::None {
            sync_excluded_binaries(&cfg.split_tunnel_binaries, pinned_pids);
        }
        mode
    } else {
        sync_excluded_binaries(&[], &HashSet::new());
        SplitCgroupMode::None
    };

    let (excl_v4, excl_v6) = if cfg.split_tunnel_enabled {
        parse_excluded_ips(&cfg.split_tunnel_ips)
    } else {
        (Vec::new(), Vec::new())
    };
    let need_split_rules = cfg.split_tunnel_enabled
        && (split_mode != SplitCgroupMode::None || !excl_v4.is_empty() || !excl_v6.is_empty());

    let tunnel_v4 = cfg
        .address_v4
        .split('/')
        .next()
        .unwrap_or(&cfg.address_v4)
        .trim();

    let vpn_dns_v4: Vec<String> = cfg
        .dns_servers
        .iter()
        .filter_map(|ip| match ip {
            IpAddr::V4(v4) if is_vpn_internal_dns_v4(*v4) => Some(v4.to_string()),
            _ => None,
        })
        .collect();

    let endpoint = SocketAddr::new(cfg.endpoint_ip, cfg.endpoint_port);

    // 1. Try full ruleset (rp_filter mark restore + TCP MSS clamping + split + kill switch)
    let ruleset = build_nft_ruleset(
        ifname,
        tunnel_v4,
        Some(endpoint),
        &vpn_dns_v4,
        cfg.kill_switch,
        cfg.allow_lan,
        cfg.block_ipv6,
        need_split_rules,
        split_mode,
        &excl_v4,
        &excl_v6,
        true,
    );

    if let Err(err) = apply_nft_ruleset(&ruleset) {
        // 2. Fallback without cgroup matcher if kernel lacks net_cls/nft_socket
        if split_mode != SplitCgroupMode::None {
            let need_ip_split =
                cfg.split_tunnel_enabled && (!excl_v4.is_empty() || !excl_v6.is_empty());
            let fallback_no_cg = build_nft_ruleset(
                ifname,
                tunnel_v4,
                Some(endpoint),
                &vpn_dns_v4,
                cfg.kill_switch,
                cfg.allow_lan,
                cfg.block_ipv6,
                need_ip_split,
                SplitCgroupMode::None,
                &excl_v4,
                &excl_v6,
                true,
            );
            if apply_nft_ruleset(&fallback_no_cg).is_ok() {
                return Ok(());
            }
        }

        // 3. Minimal fallback without conntrack/MSS hooks for stripped-down kernels
        let need_ip_split =
            cfg.split_tunnel_enabled && (!excl_v4.is_empty() || !excl_v6.is_empty());
        if !cfg.kill_switch && !cfg.block_ipv6 && !need_ip_split {
            run_cmd_ignore_err("nft", &["delete", "table", "inet", NFT_TABLE]);
            return Ok(());
        }
        let minimal = build_nft_ruleset(
            ifname,
            tunnel_v4,
            None,
            &vpn_dns_v4,
            cfg.kill_switch,
            cfg.allow_lan,
            cfg.block_ipv6,
            need_ip_split,
            SplitCgroupMode::None,
            &excl_v4,
            &excl_v6,
            false,
        );
        return apply_nft_ruleset(&minimal).with_context(|| {
            format!("Fallback nftables setup also failed after initial error ({err})")
        });
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn build_nft_ruleset(
    ifname: &str,
    tunnel_v4: &str,
    endpoint: Option<SocketAddr>,
    vpn_dns_v4: &[String],
    kill_switch: bool,
    allow_lan: bool,
    block_ipv6: bool,
    need_split_rules: bool,
    split_mode: SplitCgroupMode,
    excl_v4: &[String],
    excl_v6: &[String],
    include_quality_hooks: bool,
) -> String {
    let mut ruleset = String::new();
    // Atomic table replacement (zero kill-switch gap during live split-tunnel updates)
    ruleset.push_str(&format!("table inet {NFT_TABLE} {{}}\n"));
    ruleset.push_str(&format!("delete table inet {NFT_TABLE}\n"));
    ruleset.push_str(&format!("table inet {NFT_TABLE} {{\n"));

    if include_quality_hooks {
        // Restore fwmark on incoming WireGuard UDP & split-tunnel return packets before
        // route lookup so strict `rp_filter=1` never drops return packets as martians.
        ruleset.push_str("  chain rp_in {\n");
        ruleset.push_str("    type filter hook prerouting priority mangle; policy accept;\n");
        if let Some(ep) = endpoint {
            match ep.ip() {
                IpAddr::V4(v4) => {
                    ruleset.push_str(&format!(
                        "    ip saddr {v4} udp sport {} meta mark set {FWMARK}\n",
                        ep.port()
                    ));
                }
                IpAddr::V6(v6) => {
                    ruleset.push_str(&format!(
                        "    ip6 saddr {v6} udp sport {} meta mark set {FWMARK}\n",
                        ep.port()
                    ));
                }
            }
        }
        ruleset.push_str(&format!("    ct mark {FWMARK} meta mark set {FWMARK}\n"));
        ruleset.push_str("  }\n");

        // Save fwmark to conntrack for return-path RPF + clamp TCP MSS to route MTU to
        // eliminate PMTU blackholing on PPPoE, DS-Lite, LTE/5G, and constrained links.
        ruleset.push_str("  chain tunnel_post {\n");
        ruleset.push_str("    type filter hook postrouting priority mangle; policy accept;\n");
        ruleset.push_str(&format!("    meta mark {FWMARK} ct mark set {FWMARK}\n"));
        ruleset.push_str(&format!(
            "    oifname \"{ifname}\" tcp flags syn / syn,rst tcp option maxseg size set rt mtu\n"
        ));
        ruleset.push_str("  }\n");
    }

    if need_split_rules {
        ruleset.push_str("  chain split_route {\n");
        ruleset.push_str("    type route hook output priority mangle; policy accept;\n");
        // Keep VPN-internal DNS reachable through the tunnel even for split-tunneled apps
        // on systems where `/etc/resolv.conf` points directly to the VPN DNS server.
        if !vpn_dns_v4.is_empty() {
            ruleset.push_str(&format!(
                "    ip daddr {{ {} }} accept\n",
                vpn_dns_v4.join(", ")
            ));
        }
        match split_mode {
            SplitCgroupMode::NetCls => {
                ruleset.push_str(&format!(
                    "    meta cgroup 0x{SPLIT_NET_CLS_CLASSID:08x} meta mark set {FWMARK}\n"
                ));
            }
            SplitCgroupMode::CgroupV2 => {
                ruleset.push_str(&format!(
                    "    socket cgroupv2 level 1 \"{SPLIT_CGROUP_NAME}\" meta mark set {FWMARK}\n"
                ));
            }
            SplitCgroupMode::None => {}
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
            ruleset.push_str("    meta nfproto ipv6 oifname != \"lo\" drop\n");
        }
        ruleset.push_str(&format!("    meta mark {FWMARK} accept\n"));
        ruleset.push_str(&format!("    oifname \"{ifname}\" accept\n"));
        ruleset.push_str("    udp sport 68 udp dport 67 accept\n");
        if !block_ipv6 {
            ruleset.push_str("    udp sport 546 udp dport 547 accept\n");
            ruleset.push_str("    icmpv6 type { nd-router-solicit, nd-router-advert, nd-neighbor-solicit, nd-neighbor-advert } accept\n");
        }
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
    let resolved_active = is_systemd_resolved_active();
    let stub_active = uses_systemd_resolved_stub();

    if resolved_active {
        let mut args: Vec<String> = vec!["dns".into(), ifname.into()];
        for ip in dns_servers {
            args.push(ip.to_string());
        }
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        if stub_active {
            run_cmd("resolvectl", &refs)?;
            run_cmd_ignore_err("resolvectl", &["default-route", ifname, "true"]);
            run_cmd("resolvectl", &["domain", ifname, "~."])?;
            run_cmd_ignore_err("resolvectl", &["flush-caches"]);
            let _ = fs::remove_file(RESOLV_DESIRED_PATH);
            return Ok(());
        } else {
            // Best-effort update resolved too, while managing `/etc/resolv.conf` directly below
            run_cmd_ignore_err("resolvectl", &refs);
            run_cmd_ignore_err("resolvectl", &["default-route", ifname, "true"]);
            run_cmd_ignore_err("resolvectl", &["domain", ifname, "~."]);
            run_cmd_ignore_err("resolvectl", &["flush-caches"]);
        }
    }

    // Back up `/etc/resolv.conf` (preserving symlink target if it was a symlink)
    if !Path::new(RESOLV_BACKUP_PATH).exists() && !Path::new(RESOLV_SYMLINK_BACKUP_PATH).exists() {
        if let Ok(link_target) = fs::read_link("/etc/resolv.conf") {
            let _ = fs::write(
                RESOLV_SYMLINK_BACKUP_PATH,
                link_target.to_string_lossy().as_bytes(),
            );
        } else if let Ok(existing) = fs::read("/etc/resolv.conf") {
            let _ = fs::write(RESOLV_BACKUP_PATH, existing);
        }
    }

    let mut content = String::from("# Generated by Relay\n");
    for ip in dns_servers {
        content.push_str(&format!("nameserver {ip}\n"));
    }
    write_resolv_conf_atomic(&content)?;
    let _ = fs::write(RESOLV_DESIRED_PATH, &content);
    Ok(())
}

/// Periodic tunnel maintenance on Linux:
/// Guards `/etc/resolv.conf` against NetworkManager / DHCP overwrites on non-stub systems
/// so DNS never silently breaks or leaks mid-session.
pub fn maintain_tunnel(_cfg: &TunnelConfig, _ifname: &str) {
    if let Ok(desired) = fs::read_to_string(RESOLV_DESIRED_PATH) {
        if !desired.is_empty() {
            let current = fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
            if current != desired {
                let _ = write_resolv_conf_atomic(&desired);
            }
        }
    }
}

/// Recovers stale DNS, interface, or kill-switch state left behind by an unclean shutdown
/// (e.g. power loss or `SIGKILL` of the daemon).
pub fn cleanup_stale_state() {
    let has_stale_dns = Path::new(RESOLV_DESIRED_PATH).exists()
        || Path::new(RESOLV_BACKUP_PATH).exists()
        || Path::new(RESOLV_SYMLINK_BACKUP_PATH).exists();
    let has_stale_iface = Path::new(&format!("/sys/class/net/{DEFAULT_IFACE}")).exists();
    let has_stale_nft = Command::new("nft")
        .args(["list", "table", "inet", NFT_TABLE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|st| st.success())
        .unwrap_or(false);

    if has_stale_dns || has_stale_iface || has_stale_nft {
        teardown_tunnel(DEFAULT_IFACE);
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
    fn generates_valid_split_tunnel_nft_ruleset_net_cls() {
        let ep = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(193, 138, 218, 74)), 51820);
        let ruleset = build_nft_ruleset(
            "relay0",
            "10.101.9.157",
            Some(ep),
            &["10.64.0.1".into()],
            true,
            true,
            true,
            true,
            SplitCgroupMode::NetCls,
            &["1.1.1.1".into(), "192.168.50.0/24".into()],
            &[],
            true,
        );
        assert!(ruleset.contains("table inet relay_ks {}\ndelete table inet relay_ks"));
        assert!(ruleset.contains("ip saddr 193.138.218.74 udp sport 51820 meta mark set 51820"));
        assert!(ruleset.contains("ct mark 51820 meta mark set 51820"));
        assert!(ruleset.contains("oifname \"relay0\" tcp flags syn / syn,rst tcp option maxseg size set rt mtu"));
        assert!(ruleset.contains("type route hook output priority mangle"));
        assert!(ruleset.contains("ip daddr { 10.64.0.1 } accept"));
        assert!(ruleset.contains("meta cgroup 0x00133701 meta mark set 51820"));
        assert!(ruleset.contains("ip daddr { 1.1.1.1, 192.168.50.0/24 } meta mark set 51820"));
        assert!(ruleset.contains("ip saddr 10.101.9.157 oifname != \"relay0\" oifname != \"lo\" masquerade"));
    }

    #[test]
    fn detects_systemd_resolved_foreign_vs_stub_mode() {
        // NetworkManager writing /etc/resolv.conf directly while systemd-resolved is in foreign mode
        assert!(!uses_systemd_resolved_stub_content(
            true,
            None,
            "# Generated by NetworkManager\nnameserver 192.168.70.1\n"
        ));
        // Commented-out 127.0.0.53 should NOT count as stub mode
        assert!(!uses_systemd_resolved_stub_content(
            true,
            None,
            "# nameserver 127.0.0.53\nnameserver 1.1.1.1\n"
        ));
        // Actual stub mode via nameserver 127.0.0.53
        assert!(uses_systemd_resolved_stub_content(
            true,
            None,
            "nameserver 127.0.0.53\noptions edns0 trust-ad\n"
        ));
        // Actual stub mode via systemd stub-resolv.conf symlink
        assert!(uses_systemd_resolved_stub_content(
            true,
            Some("/run/systemd/resolve/stub-resolv.conf"),
            ""
        ));
        // Resolved inactive -> always false
        assert!(!uses_systemd_resolved_stub_content(
            false,
            Some("/run/systemd/resolve/stub-resolv.conf"),
            "nameserver 127.0.0.53\n"
        ));
    }

    #[test]
    fn parses_valid_and_rejects_malformed_split_ips() {
        let (v4, v6) = parse_excluded_ips(&[
            "1.1.1.1".into(),
            "10.0.0.0/24".into(),
            "not-an-ip".into(),
            "999.1.1.1".into(),
            "1.2.3.4/99".into(),
            "2606:4700:4700::1111".into(),
        ]);
        assert_eq!(v4, vec!["1.1.1.1", "10.0.0.0/24"]);
        assert_eq!(v6, vec!["2606:4700:4700::1111"]);
    }
}
