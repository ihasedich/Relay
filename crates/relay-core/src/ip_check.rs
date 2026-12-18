use crate::APP_USER_AGENT;
use anyhow::{anyhow, Result};
use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

fn exit_ip_http_client() -> Result<&'static reqwest::Client> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    // Disable idle connection pooling so probes immediately after tunnel bring-up/roaming
    // always dial fresh sockets over the active tunnel rather than reusing stale pre-VPN sockets.
    let built = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(0)
        .user_agent(APP_USER_AGENT)
        .build()?;
    Ok(CLIENT.get_or_init(|| built))
}

/// Queries the actual public exit IP address visible to external websites through the active tunnel.
///
/// VPN servers commonly separate their WireGuard ingress/endpoint IP from their public NAT exit IP
/// (especially PIA and multi-IP Mullvad nodes), so querying over the tunnel shows the exact IP
/// websites see.
pub async fn fetch_public_exit_ip() -> Result<String> {
    let client = exit_ip_http_client()?;

    let endpoints = [
        "https://am.i.mullvad.net/ip",
        "https://api.ipify.org",
        "https://ifconfig.me/ip",
    ];

    let mut last_err = None;
    for url in endpoints {
        match client.get(url).send().await {
            Ok(mut resp) if resp.status().is_success() => {
                let mut buf = Vec::with_capacity(64);
                let mut ok = true;
                while let Ok(Some(chunk)) = resp.chunk().await {
                    if buf.len() + chunk.len() > 128 {
                        ok = false;
                        break;
                    }
                    buf.extend_from_slice(&chunk);
                }
                if ok {
                    if let Ok(body) = std::str::from_utf8(&buf) {
                        let trimmed = body.trim();
                        if trimmed.parse::<IpAddr>().is_ok() {
                            return Ok(trimmed.to_string());
                        }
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
