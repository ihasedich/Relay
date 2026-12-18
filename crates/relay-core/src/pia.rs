use crate::catalog::{canonical_country_name, country_centroid, normalize_pia_city};
use crate::crypto::generate_wg_keypair;
use crate::models::{
    DEFAULT_TUNNEL_INTERFACE,AppSettings, DnsMode, PiaAccountState, Provider, Relay, TunnelConfig};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use reqwest::Certificate;
use serde::Deserialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration as StdDuration;

/// PIA's official 4096-bit RSA Root CA (from `pia-foss/manual-connections/ca.rsa.4096.crt`).
/// Used to authenticate TLS connections directly to PIA WireGuard gateways on port 1337.
const PIA_CA_CERT_PEM: &[u8] = include_bytes!("../assets/pia_ca_rsa_4096.crt");

const PIA_TOKEN_ENDPOINTS: &[&str] = &[
    "https://www.privateinternetaccess.com/api/client/v2/token",
    "https://apiv2.privateinternetaccess.com/api/client/v2/token",
];

const PIA_ACCOUNT_ENDPOINTS: &[&str] = &[
    "https://www.privateinternetaccess.com/api/client/v2/account",
    "https://apiv2.privateinternetaccess.com/api/client/v2/account",
];

const PIA_SERVERLIST_URL: &str = "https://serverlist.piaservers.net/vpninfo/servers/v6";
pub const PIA_DEFAULT_DNS_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 242));

#[derive(Debug, Clone)]
pub struct PiaClient {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct PiaTokenResponse {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PiaAccountInfo {
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub days_remaining: Option<i64>,
    #[serde(default)]
    pub recurring: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct PiaServerListResponse {
    regions: Vec<PiaRegion>,
}

#[derive(Debug, Deserialize)]
struct PiaRegion {
    id: String,
    name: String,
    country: String,
    #[serde(default)]
    port_forward: bool,
    #[serde(default)]
    geo: bool,
    #[serde(default)]
    offline: bool,
    #[serde(default)]
    servers: PiaRegionServers,
}

#[derive(Debug, Default, Deserialize)]
struct PiaRegionServers {
    #[serde(default)]
    wg: Vec<PiaServerNode>,
}

#[derive(Debug, Deserialize)]
struct PiaServerNode {
    ip: String,
    cn: String,
}

#[derive(Debug, Deserialize)]
pub struct PiaAddKeyResponse {
    pub status: String,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub server_key: Option<String>,
    #[serde(default)]
    pub server_port: Option<u16>,
    #[serde(default)]
    pub server_ip: Option<String>,
    #[serde(default)]
    pub server_vip: Option<String>,
    #[serde(default)]
    pub peer_ip: Option<String>,
    #[serde(default)]
    pub peer_pubkey: Option<String>,
    #[serde(default)]
    pub dns_servers: Vec<String>,
}

impl PiaClient {
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(crate::APP_USER_AGENT)
            .timeout(StdDuration::from_secs(20))
            .build()
            .context("Failed to initialize PIA HTTP client")?;
        Ok(Self { http })
    }

    /// Exchanges PIA username/password for a 24-hour API token via `POST /api/client/v2/token`.
    pub async fn fetch_token(&self, username: &str, password: &str) -> Result<String> {
        let mut last_err = None;
        for endpoint in PIA_TOKEN_ENDPOINTS {
            let form = reqwest::multipart::Form::new()
                .text("username", username.trim().to_string())
                .text("password", password.to_string());

            match self.http.post(*endpoint).multipart(form).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    if status.as_u16() == 401 || status.as_u16() == 403 {
                        return Err(anyhow!(
                            "Invalid Private Internet Access username or password"
                        ));
                    }
                    if status.as_u16() == 429 {
                        return Err(anyhow!(
                            "PIA rate-limited login attempts; please wait a moment and try again"
                        ));
                    }
                    if let Ok(parsed) = serde_json::from_str::<PiaTokenResponse>(&body) {
                        if status.is_success() {
                            if let Some(tok) = parsed.token.filter(|t| !t.is_empty()) {
                                return Ok(tok);
                            }
                        }
                        if status.is_client_error() {
                            if let Some(msg) = parsed.message {
                                return Err(anyhow!("PIA authentication failed: {msg}"));
                            }
                        }
                    }
                    last_err = Some(anyhow!("PIA token endpoint returned {status}: {body}"));
                }
                Err(e) => {
                    last_err = Some(anyhow!("Failed to reach {endpoint}: {e}"));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow!("PIA authentication failed")))
    }

    /// Fetches PIA subscription metadata via `GET /api/client/v2/account`.
    pub async fn fetch_account_info(&self, token: &str) -> Result<PiaAccountInfo> {
        let auth_header = format!("Token token=\"{token}\"");
        for endpoint in PIA_ACCOUNT_ENDPOINTS {
            if let Ok(resp) = self
                .http
                .get(*endpoint)
                .header("Authorization", &auth_header)
                .header("Accept", "application/json")
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(info) = resp.json::<PiaAccountInfo>().await {
                        return Ok(info);
                    }
                }
            }
        }
        Ok(PiaAccountInfo {
            plan: None,
            active: None,
            days_remaining: None,
            recurring: None,
        })
    }

    /// Logs in with PIA credentials and populates subscription details.
    pub async fn login(&self, username: &str, password: &str) -> Result<PiaAccountState> {
        let user = username.trim();
        if user.is_empty() || password.is_empty() {
            return Err(anyhow!("Enter both PIA username and password"));
        }
        let token = self.fetch_token(user, password).await?;
        let info = self.fetch_account_info(&token).await.unwrap_or(PiaAccountInfo {
            plan: None,
            active: Some(true),
            days_remaining: None,
            recurring: None,
        });

        Ok(PiaAccountState {
            username: user.to_string(),
            password: password.to_string(),
            token,
            token_obtained_at: Utc::now(),
            plan: info.plan,
            active: info.active,
            days_remaining: info.days_remaining,
            recurring: info.recurring,
        })
    }

    /// Refreshes the PIA token automatically if older than 20 hours.
    pub async fn ensure_fresh_token(&self, account: &mut PiaAccountState) -> Result<String> {
        if account.needs_token_refresh() || account.token.is_empty() {
            let new_token = self.fetch_token(&account.username, &account.password).await?;
            account.token = new_token;
            account.token_obtained_at = Utc::now();
        }
        Ok(account.token.clone())
    }

    /// Fetches all active PIA WireGuard servers from `serverlist.piaservers.net/vpninfo/servers/v6`.
    pub async fn fetch_relays(&self) -> Result<Vec<Relay>> {
        let resp = self
            .http
            .get(PIA_SERVERLIST_URL)
            .send()
            .await
            .context("Failed to fetch PIA server list")?;

        if !resp.status().is_success() {
            return Err(anyhow!("PIA server list returned HTTP {}", resp.status()));
        }

        let body = resp
            .text()
            .await
            .context("Failed to read PIA server list response")?;

        // PIA appends an RSA signature block after a blank line; line 1 is the JSON payload.
        let json_line = body
            .lines()
            .next()
            .ok_or_else(|| anyhow!("Empty PIA server list response"))?;

        let parsed: PiaServerListResponse = serde_json::from_str(json_line)
            .context("Failed to parse PIA server list JSON")?;

        let mut relays = Vec::new();
        for region in parsed.regions {
            if region.offline || region.servers.wg.is_empty() {
                continue;
            }
            let cc = region.country.to_ascii_uppercase();
            let country_name = canonical_country_name(&cc, &region.name);
            let city = normalize_pia_city(&cc, &region.name);
            let centroid = country_centroid(&cc);

            for (idx, node) in region.servers.wg.iter().enumerate() {
                let Ok(ipv4) = node.ip.parse::<Ipv4Addr>() else {
                    continue;
                };
                let label = if region.servers.wg.len() > 1 {
                    format!("{} #{}", region.id, idx + 1)
                } else {
                    region.id.clone()
                };

                relays.push(Relay {
                    id: format!("pia:{}:{}", region.id, node.cn),
                    provider: Provider::Pia,
                    country_code: cc.clone(),
                    country_name: country_name.clone(),
                    city: city.clone(),
                    hostname: node.cn.clone(),
                    display_label: label,
                    ipv4_addr: ipv4,
                    ipv6_addr: None,
                    default_port: 1337,
                    public_key: None,
                    pia_region_id: Some(region.id.clone()),
                    pia_cn: Some(node.cn.clone()),
                    latitude: centroid.map(|(lat, _)| lat),
                    longitude: centroid.map(|(_, lon)| lon),
                    owned: false,
                    daita: false,
                    port_forward: region.port_forward,
                    geo_located: region.geo,
                    secure_core: false,
                    tor: false,
                    hosting_provider: None,
                    weight: 100,
                });
            }
        }

        Ok(relays)
    }

    /// Calls `GET https://{server_cn}:1337/addKey` directly against `server_ip:1337`,
    /// pinning TLS verification strictly to PIA's `ca.rsa.4096.crt`.
    pub async fn register_wireguard_key(
        &self,
        token: &str,
        server_ip: Ipv4Addr,
        server_cn: &str,
        client_pubkey: &str,
    ) -> Result<PiaAddKeyResponse> {
        let cn = server_cn.trim();
        if cn.is_empty()
            || cn.starts_with('.')
            || cn.ends_with('.')
            || cn.starts_with('-')
            || cn.ends_with('-')
            || !cn
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        {
            return Err(anyhow!("Invalid PIA gateway hostname '{server_cn}'"));
        }

        let cert = Certificate::from_pem(PIA_CA_CERT_PEM)
            .context("Failed to load embedded PIA RSA-4096 CA certificate")?;

        let wg_client = reqwest::Client::builder()
            .tls_built_in_root_certs(false)
            .add_root_certificate(cert)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .resolve(cn, SocketAddr::new(IpAddr::V4(server_ip), 1337))
            .connect_timeout(StdDuration::from_secs(4))
            .timeout(StdDuration::from_secs(6))
            .build()
            .context("Failed to construct PIA pinned-CA TLS client")?;

        let url = format!("https://{cn}:1337/addKey");
        let resp = wg_client
            .get(&url)
            .query(&[("pt", token), ("pubkey", client_pubkey)])
            .send()
            .await
            .map_err(|e| {
                // Never include the query string (?pt=<token>) in user-facing errors
                let reason = if e.is_timeout() {
                    "timed out"
                } else if e.is_connect() {
                    "connection refused or unreachable"
                } else {
                    "TLS or network error"
                };
                anyhow!("PIA gateway {server_cn} ({server_ip}:1337) {reason}")
            })?;

        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let parsed: PiaAddKeyResponse = serde_json::from_str(&text).with_context(|| {
            format!("Malformed JSON from PIA /addKey (HTTP {status}): {text}")
        })?;

        if parsed.status != "OK" {
            return Err(anyhow!(
                "PIA /addKey rejected key ({status}): {}",
                parsed
                    .message
                    .unwrap_or_else(|| format!("status={}", parsed.status))
            ));
        }

        Ok(parsed)
    }

    /// Prepares a full WireGuard `TunnelConfig` for a PIA relay by generating an ephemeral
    /// X25519 keypair and registering it with PIA's `/addKey` gateway (retrying sibling nodes
    /// in the same region on failure, and auto-refreshing the token if rejected).
    pub async fn prepare_tunnel_config(
        &self,
        account: &mut PiaAccountState,
        candidates: &[Relay],
        settings: &AppSettings,
    ) -> Result<TunnelConfig> {
        self.prepare_tunnel_config_with_limit(account, candidates, settings, 4)
            .await
    }

    pub async fn prepare_tunnel_config_with_limit(
        &self,
        account: &mut PiaAccountState,
        candidates: &[Relay],
        settings: &AppSettings,
        max_attempts: usize,
    ) -> Result<TunnelConfig> {
        if candidates.is_empty() {
            return Err(anyhow!("No PIA servers available for selected region"));
        }

        let mut token = self.ensure_fresh_token(account).await?;
        let mut last_err = None;
        let mut refreshed_token = false;

        for relay in candidates.iter().take(max_attempts.max(1)) {
            let cn = relay
                .pia_cn
                .as_deref()
                .unwrap_or(relay.hostname.as_str());
            let kp = generate_wg_keypair();

            let res = self
                .register_wireguard_key(&token, relay.ipv4_addr, cn, &kp.public_key)
                .await;

            let add_key = match res {
                Ok(ok) => ok,
                Err(err) => {
                    let msg = err.to_string().to_ascii_lowercase();
                    let looks_auth_err = !msg.contains("malformed json")
                        && (msg.contains("token")
                            || msg.contains("auth")
                            || msg.contains("expired")
                            || msg.contains("401")
                            || msg.contains("403")
                            || msg.contains("unauthorized"));
                    if !refreshed_token && looks_auth_err {
                        refreshed_token = true;
                        match self.fetch_token(&account.username, &account.password).await {
                            Ok(fresh) => {
                                account.token.clone_from(&fresh);
                                account.token_obtained_at = Utc::now();
                                token = fresh;
                                match self
                                    .register_wireguard_key(
                                        &token,
                                        relay.ipv4_addr,
                                        cn,
                                        &kp.public_key,
                                    )
                                    .await
                                {
                                    Ok(ok) => ok,
                                    Err(e2) => {
                                        last_err = Some(e2);
                                        continue;
                                    }
                                }
                            }
                            Err(token_err) => {
                                return Err(token_err);
                            }
                        }
                    } else {
                        last_err = Some(err);
                        continue;
                    }
                }
            };

            let Some(server_key) = add_key
                .server_key
                .map(|k| k.trim().to_string())
                .filter(|k| crate::crypto::decode_wg_key(k).is_ok())
            else {
                last_err = Some(anyhow!(
                    "PIA gateway {} returned missing or invalid server_key",
                    relay.display_label
                ));
                continue;
            };
            let Some(peer_ip_raw) = add_key
                .peer_ip
                .map(|s| s.trim().to_string())
                .filter(|s| {
                    let host = s.split('/').next().unwrap_or("");
                    host.parse::<Ipv4Addr>().is_ok()
                })
            else {
                last_err = Some(anyhow!(
                    "PIA gateway {} returned missing or invalid peer_ip",
                    relay.display_label
                ));
                continue;
            };
            let address_v4 = if peer_ip_raw.contains('/') {
                peer_ip_raw
            } else {
                format!("{peer_ip_raw}/32")
            };
            let endpoint_port = add_key.server_port.unwrap_or(1337);
            let endpoint_ip = add_key
                .server_ip
                .as_deref()
                .and_then(|s| s.parse::<IpAddr>().ok())
                .unwrap_or(IpAddr::V4(relay.ipv4_addr));

            let dns_servers = resolve_pia_dns(&settings.dns_mode, &add_key.dns_servers);

            return Ok(TunnelConfig {
                provider: Provider::Pia,
                relay_id: relay.id.clone(),
                relay_location: relay.location_title(),
                relay_hostname: relay.display_label.clone(),
                interface_name: DEFAULT_TUNNEL_INTERFACE.to_string(),
                private_key: kp.private_key,
                peer_public_key: server_key,
                endpoint_ip,
                endpoint_port,
                address_v4,
                address_v6: None,
                dns_servers,
                mtu: settings.effective_mtu(Provider::Pia.default_mtu()),
                persistent_keepalive: 15,
                kill_switch: settings.kill_switch,
                allow_lan: settings.allow_lan,
                block_ipv6: true,
                split_tunnel_enabled: settings.split_tunnel_enabled,
                split_tunnel_binaries: settings.active_split_binaries(),
                split_tunnel_ips: settings.active_split_ips(),
            });
        }

        Err(last_err.unwrap_or_else(|| anyhow!("Failed to register WireGuard key with PIA")))
    }
}

fn resolve_pia_dns(mode: &DnsMode, gateway_dns: &[String]) -> Vec<IpAddr> {
    if let DnsMode::Custom(raw) = mode {
        let parsed: Vec<IpAddr> = DnsMode::parse_custom_dns(raw)
            .into_iter()
            .filter(IpAddr::is_ipv4)
            .collect();
        if !parsed.is_empty() {
            return parsed;
        }
    }

    let parsed: Vec<IpAddr> = gateway_dns
        .iter()
        .filter_map(|s| s.trim().parse::<IpAddr>().ok())
        .filter(IpAddr::is_ipv4)
        .collect();
    if parsed.is_empty() {
        vec![PIA_DEFAULT_DNS_V4]
    } else {
        parsed
    }
}
