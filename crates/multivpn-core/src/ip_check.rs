use anyhow::{anyhow, Result};
use std::net::IpAddr;
use std::time::Duration;

/// Queries the actual public exit IP address visible to external websites through the active tunnel.
///
/// VPN servers commonly separate their WireGuard ingress/endpoint IP from their public NAT exit IP
/// (especially PIA and multi-IP Mullvad nodes), so querying over the tunnel shows the exact IP
/// websites see.
pub async fn fetch_public_exit_ip() -> Result<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent("MultiVPN/0.1")
        .build()?;

    let endpoints = [
        "https://am.i.mullvad.net/ip",
        "https://api.ipify.org",
        "https://ifconfig.me/ip",
    ];

    let mut last_err = None;
    for url in endpoints {
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(body) = resp.text().await {
                    let trimmed = body.trim();
                    if trimmed.parse::<IpAddr>().is_ok() {
                        return Ok(trimmed.to_string());
                    }
                }
            }
            Ok(resp) => {
                last_err = Some(anyhow!("{url} returned HTTP {}", resp.status()));
            }
            Err(e) => {
                last_err = Some(e.into());
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow!("Unable to determine public exit IP")))
}
