//! Pure-Rust IPv4 CIDR arithmetic for cross-platform `AllowedIPs` split-tunnel calculation
//! (used on Windows WireGuardNT and macOS `utun` split-tunnel routing).

use std::net::Ipv4Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv4Cidr {
    pub network: u32,
    pub prefix: u8,
}

impl Ipv4Cidr {
    pub const fn new(ip: Ipv4Addr, prefix: u8) -> Self {
        let clamped = if prefix > 32 { 32 } else { prefix };
        let mask = prefix_mask(clamped);
        Self {
            network: u32::from_be_bytes(ip.octets()) & mask,
            prefix: clamped,
        }
    }

    pub const fn host(ip: Ipv4Addr) -> Self {
        Self::new(ip, 32)
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if let Some((ip_s, pref_s)) = s.split_once('/') {
            let ip: Ipv4Addr = ip_s.parse().ok()?;
            let prefix: u8 = pref_s.parse().ok()?;
            if prefix > 32 {
                return None;
            }
            let mask = prefix_mask(prefix);
            Some(Self {
                network: u32::from(ip) & mask,
                prefix,
            })
        } else {
            let ip: Ipv4Addr = s.parse().ok()?;
            Some(Self {
                network: u32::from(ip),
                prefix: 32,
            })
        }
    }

    pub fn format(self) -> String {
        format!("{}/{}", Ipv4Addr::from(self.network), self.prefix)
    }

    pub fn range(self) -> (u32, u32) {
        let mask = prefix_mask(self.prefix);
        let start = self.network & mask;
        let end = start | !mask;
        (start, end)
    }
}

const fn prefix_mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        !0u32 << (32 - prefix)
    }
}

/// Computes minimal IPv4 CIDR blocks representing `0.0.0.0/0` minus all `excluded` CIDRs.
pub fn compute_allowed_ipv4_cidrs(excluded: &[Ipv4Cidr]) -> Vec<Ipv4Cidr> {
    compute_allowed_ipv4_cidrs_with_included(excluded, &[])
}

/// Computes minimal non-overlapping IPv4 CIDR blocks representing `0.0.0.0/0` minus `excluded`,
/// while guaranteeing every host in `must_include` (such as RFC1918 VPN DNS servers like
/// `10.64.0.1`, `10.0.0.242`, or `10.2.0.1`) remains routed inside the tunnel even if a broader
/// LAN range like `10.0.0.0/8` is excluded.
pub fn compute_allowed_ipv4_cidrs_with_included(
    excluded: &[Ipv4Cidr],
    must_include: &[Ipv4Addr],
) -> Vec<Ipv4Cidr> {
    if excluded.is_empty() {
        return vec![Ipv4Cidr {
            network: 0,
            prefix: 0,
        }];
    }

    let mut excl_ranges: Vec<(u32, u32)> = excluded.iter().map(|c| c.range()).collect();
    excl_ranges.sort_unstable();

    // Merge overlapping/adjacent excluded ranges
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(excl_ranges.len());
    for (s, e) in excl_ranges {
        if let Some((_, last_e)) = merged.last_mut() {
            if s <= last_e.saturating_add(1) {
                if e > *last_e {
                    *last_e = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }

    // Punch out any `must_include` /32 hosts from the excluded ranges so they stay allowed
    if !must_include.is_empty() {
        let mut pinned: Vec<u32> = must_include.iter().map(|&ip| u32::from(ip)).collect();
        pinned.sort_unstable();
        pinned.dedup();

        let mut carved: Vec<(u32, u32)> = Vec::with_capacity(merged.len() + pinned.len());
        for (mut s, e) in merged {
            for &host in &pinned {
                if host < s {
                    continue;
                }
                if host > e {
                    break;
                }
                if host > s {
                    carved.push((s, host - 1));
                }
                if host == u32::MAX {
                    s = u32::MAX;
                    break;
                }
                s = host + 1;
                if s > e {
                    break;
                }
            }
            if s <= e && !pinned.binary_search(&s).is_ok_and(|_| s == e) {
                carved.push((s, e));
            }
        }
        merged = carved;
    }

    if merged.is_empty() {
        return vec![Ipv4Cidr {
            network: 0,
            prefix: 0,
        }];
    }

    // Invert merged excluded ranges inside [0, u32::MAX]
    let mut allowed_ranges: Vec<(u32, u32)> = Vec::new();
    let mut cur: u64 = 0;
    for (s, e) in merged {
        let s64 = s as u64;
        let e64 = e as u64;
        if cur < s64 {
            allowed_ranges.push((cur as u32, (s64 - 1) as u32));
        }
        cur = e64 + 1;
    }
    if let Ok(start) = u32::try_from(cur) {
        allowed_ranges.push((start, u32::MAX));
    }

    let mut out = Vec::new();
    for (start, end) in allowed_ranges {
        range_to_cidrs(start as u64, end as u64, &mut out);
    }
    out
}

fn range_to_cidrs(mut start: u64, end: u64, out: &mut Vec<Ipv4Cidr>) {
    while start <= end {
        let max_size_align = if start == 0 {
            1u64 << 32
        } else {
            start.isolate_lowest_one()
        };
        let remaining = end - start + 1;
        let mut size = max_size_align;
        while size > remaining {
            size >>= 1;
        }
        let prefix = 32 - size.trailing_zeros() as u8;
        out.push(Ipv4Cidr {
            network: start as u32,
            prefix,
        });
        start += size;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains_ip(allowed: &[Ipv4Cidr], ip_str: &str) -> bool {
        let ip = u32::from(ip_str.parse::<Ipv4Addr>().unwrap());
        allowed.iter().any(|c| {
            let (s, e) = c.range();
            ip >= s && ip <= e
        })
    }

    #[test]
    fn subtracts_lan_and_host_from_default_route() {
        let excl = vec![
            Ipv4Cidr::parse("192.168.1.0/24").unwrap(),
            Ipv4Cidr::parse("1.1.1.1").unwrap(),
        ];
        let allowed = compute_allowed_ipv4_cidrs(&excl);
        assert!(!allowed.is_empty());
        assert!(!contains_ip(&allowed, "1.1.1.1"));
        assert!(!contains_ip(&allowed, "192.168.1.42"));
        assert!(contains_ip(&allowed, "8.8.8.8"));
        assert!(contains_ip(&allowed, "1.1.1.2"));
    }

    #[test]
    fn keeps_vpn_rfc1918_dns_inside_allowed_ips_when_lan_excluded() {
        let excl = vec![
            Ipv4Cidr::parse("10.0.0.0/8").unwrap(),
            Ipv4Cidr::parse("172.16.0.0/12").unwrap(),
            Ipv4Cidr::parse("192.168.0.0/16").unwrap(),
            Ipv4Cidr::parse("169.254.0.0/16").unwrap(),
        ];
        let vpn_dns = vec![
            Ipv4Addr::new(10, 64, 0, 1),   // Mullvad
            Ipv4Addr::new(10, 0, 0, 242),  // PIA
            Ipv4Addr::new(10, 2, 0, 1),    // Proton
        ];
        let allowed = compute_allowed_ipv4_cidrs_with_included(&excl, &vpn_dns);

        // VPN DNS servers MUST be routed through the tunnel
        assert!(contains_ip(&allowed, "10.64.0.1"));
        assert!(contains_ip(&allowed, "10.0.0.242"));
        assert!(contains_ip(&allowed, "10.2.0.1"));

        // Local LAN addresses MUST stay excluded
        assert!(!contains_ip(&allowed, "10.0.0.1"));
        assert!(!contains_ip(&allowed, "10.64.0.2"));
        assert!(!contains_ip(&allowed, "192.168.1.1"));
        assert!(!contains_ip(&allowed, "172.16.0.5"));

        // Public internet MUST be routed through the tunnel
        assert!(contains_ip(&allowed, "1.1.1.1"));
        assert!(contains_ip(&allowed, "8.8.8.8"));
    }
}
