//! Platform-dispatched tunnel routing, firewall, DNS, and split-tunnel backend.

use std::net::{Ipv4Addr, Ipv6Addr};

/// Returns true for private/CGNAT DNS addresses used internally by Mullvad (`10.64.0.1`,
/// `100.64.0.x`), PIA (`10.0.0.242`), and Proton (`10.2.0.1`). These must always route
/// through the VPN tunnel even when LAN access (`10.0.0.0/8`) or split tunneling is active.
pub(crate) const fn is_vpn_internal_dns_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10 || (o[0] == 100 && (o[1] & 0xC0) == 64)
}

/// Validates and splits user-provided excluded IP / CIDR entries into canonical IPv4 and IPv6
/// strings, rejecting malformed or unsafe input before it reaches firewall/route commands.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn parse_excluded_ips(entries: &[String]) -> (Vec<String>, Vec<String>) {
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

#[cfg(target_os = "linux")]
pub use crate::routing_linux::{
    apply_firewall_and_split, bring_up_tunnel, cleanup_stale_state, exclude_pid_in_cgroup,
    maintain_tunnel, query_stats, sync_excluded_binaries, teardown_tunnel, DEFAULT_IFACE,
};

#[cfg(target_os = "macos")]
pub use crate::routing_macos::{
    apply_firewall_and_split, bring_up_tunnel, cleanup_stale_state, exclude_pid_in_cgroup,
    maintain_tunnel, query_stats, sync_excluded_binaries, teardown_tunnel, DEFAULT_IFACE,
};

#[cfg(target_os = "windows")]
pub use crate::routing_windows::{
    apply_firewall_and_split, bring_up_tunnel, cleanup_stale_state, exclude_pid_in_cgroup,
    maintain_tunnel, query_stats, sync_excluded_binaries, teardown_tunnel, DEFAULT_IFACE,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_vpn_internal_dns_ranges() {
        assert!(is_vpn_internal_dns_v4(Ipv4Addr::new(10, 64, 0, 1)));
        assert!(is_vpn_internal_dns_v4(Ipv4Addr::new(10, 2, 0, 1)));
        assert!(is_vpn_internal_dns_v4(Ipv4Addr::new(100, 64, 0, 7)));
        assert!(!is_vpn_internal_dns_v4(Ipv4Addr::new(1, 1, 1, 1)));
        assert!(!is_vpn_internal_dns_v4(Ipv4Addr::new(192, 168, 1, 1)));
    }

    #[test]
    fn parses_valid_and_rejects_malformed_split_ips() {
        let (v4, v6) = parse_excluded_ips(&[
            "1.1.1.1".into(),
            "10.0.0.0/24".into(),
            "not-an-ip".into(),
            "999.1.1.1".into(),
            "1.2.3.4/99".into(),
            "1.2.3.4; block drop all".into(),
            "2606:4700:4700::1111".into(),
        ]);
        assert_eq!(v4, vec!["1.1.1.1", "10.0.0.0/24"]);
        assert_eq!(v6, vec!["2606:4700:4700::1111"]);
    }
}
