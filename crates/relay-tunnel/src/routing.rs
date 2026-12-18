//! Platform-dispatched tunnel routing, firewall, DNS, and split-tunnel backend.

use std::collections::HashSet;
use std::net::{Ipv4Addr, Ipv6Addr};

/// Returns true for private/CGNAT DNS addresses used internally by Mullvad (`10.64.0.1`,
/// `100.64.0.x`), PIA (`10.0.0.242`), and Proton (`10.2.0.1`). These must always route
/// through the VPN tunnel even when LAN access (`10.0.0.0/8`) or split tunneling is active.
pub(crate) const fn is_vpn_internal_dns_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10 || (o[0] == 100 && (o[1] & 0xC0) == 64)
}

/// Validates and splits user-provided excluded IP / CIDR entries into canonical, deduplicated
/// IPv4 and IPv6 strings. Rejects malformed input and `/0` catch-all prefixes (which would
/// bypass the entire VPN tunnel), and masks host bits on CIDR blocks.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn parse_excluded_ips(entries: &[String]) -> (Vec<String>, Vec<String>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    let mut seen_v4 = HashSet::new();
    let mut seen_v6 = HashSet::new();

    for raw in entries {
        let s = raw.trim();
        if s.is_empty() {
            continue;
        }
        if let Some((ip_part, prefix_part)) = s.split_once('/') {
            if let Ok(prefix) = prefix_part.parse::<u8>() {
                if let Ok(ip) = ip_part.parse::<Ipv4Addr>() {
                    if (1..=32).contains(&prefix) {
                        let canonical = if prefix == 32 {
                            ip.to_string()
                        } else {
                            let mask = !0u32 << (32 - prefix);
                            let net = Ipv4Addr::from(u32::from(ip) & mask);
                            format!("{net}/{prefix}")
                        };
                        if seen_v4.insert(canonical.clone()) {
                            v4.push(canonical);
                        }
                    }
                } else if let Ok(ip) = ip_part.parse::<Ipv6Addr>() {
                    if (1..=128).contains(&prefix) {
                        let canonical = if prefix == 128 {
                            ip.to_string()
                        } else {
                            let mask = !0u128 << (128 - prefix);
                            let net = Ipv6Addr::from(u128::from(ip) & mask);
                            format!("{net}/{prefix}")
                        };
                        if seen_v6.insert(canonical.clone()) {
                            v6.push(canonical);
                        }
                    }
                }
            }
        } else if let Ok(ip) = s.parse::<Ipv4Addr>() {
            let canonical = ip.to_string();
            if seen_v4.insert(canonical.clone()) {
                v4.push(canonical);
            }
        } else if let Ok(ip) = s.parse::<Ipv6Addr>() {
            let canonical = ip.to_string();
            if seen_v6.insert(canonical.clone()) {
                v6.push(canonical);
            }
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
            "1.1.1.1/32".into(),
            "10.0.0.42/24".into(),
            "10.0.0.0/24".into(),
            "0.0.0.0/0".into(),
            "::/0".into(),
            "not-an-ip".into(),
            "999.1.1.1".into(),
            "1.2.3.4/99".into(),
            "1.2.3.4; block drop all".into(),
            "2606:4700:4700::1111".into(),
            "2606:4700:4700::1111/128".into(),
            "2001:db8::abcd/32".into(),
        ]);
        assert_eq!(v4, vec!["1.1.1.1", "10.0.0.0/24"]);
        assert_eq!(v6, vec!["2606:4700:4700::1111", "2001:db8::/32"]);
    }
}
