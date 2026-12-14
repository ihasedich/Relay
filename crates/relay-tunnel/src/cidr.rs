//! Pure-Rust IPv4 CIDR arithmetic for cross-platform `AllowedIPs` split-tunnel calculation
//! (used on Windows WireGuardNT and macOS `utun` split-tunnel routing).

use std::net::Ipv4Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv4Cidr {
    pub network: u32,
    pub prefix: u8,
}

impl Ipv4Cidr {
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

    fn range(self) -> (u32, u32) {
        let mask = prefix_mask(self.prefix);
        let start = self.network & mask;
        let end = start | !mask;
        (start, end)
    }
}

fn prefix_mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        !0u32 << (32 - prefix)
    }
}

/// Computes minimal IPv4 CIDR blocks representing `0.0.0.0/0` minus all `excluded` CIDRs.
pub fn compute_allowed_ipv4_cidrs(excluded: &[Ipv4Cidr]) -> Vec<Ipv4Cidr> {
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
    if cur <= u32::MAX as u64 {
        allowed_ranges.push((cur as u32, u32::MAX));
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
            start & start.wrapping_neg()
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

    #[test]
    fn subtracts_lan_and_host_from_default_route() {
        let excl = vec![
            Ipv4Cidr::parse("192.168.1.0/24").unwrap(),
            Ipv4Cidr::parse("1.1.1.1").unwrap(),
        ];
        let allowed = compute_allowed_ipv4_cidrs(&excl);
        assert!(!allowed.is_empty());
        // None of the allowed blocks should contain 1.1.1.1 or 192.168.1.42
        let check_ip = |ip_str: &str| {
            let ip = u32::from(ip_str.parse::<Ipv4Addr>().unwrap());
            allowed.iter().any(|c| {
                let (s, e) = c.range();
                ip >= s && ip <= e
            })
        };
        assert!(!check_ip("1.1.1.1"));
        assert!(!check_ip("192.168.1.42"));
        assert!(check_ip("8.8.8.8"));
        assert!(check_ip("1.1.1.2"));
    }
}
