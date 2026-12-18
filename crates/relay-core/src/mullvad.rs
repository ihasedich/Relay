use crate::catalog::canonical_country_name;
use crate::crypto::generate_wg_keypair;
use crate::models::{
    DEFAULT_TUNNEL_INTERFACE,
    AppSettings, DnsMode, MullvadAccountState, MullvadDevice, MullvadLoginOutcome,
    MullvadPendingDeviceLimit, Provider, Relay, TunnelConfig,
};
use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Duration, Utc};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration as StdDuration;

const MULLVAD_API_BASE: &str = "https://api.mullvad.net";
pub const MULLVAD_DEFAULT_DNS_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 64, 0, 1));
pub const MULLVAD_ADBLOCK_DNS_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1));
pub const MULLVAD_AD_TRACKER_DNS_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 3));
pub const MULLVAD_AD_TRACKER_MALWARE_DNS_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 7));

#[derive(Debug, Clone)]
pub struct MullvadClient {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expiry: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
pub struct AccountInfoResponse {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub expiry: Option<DateTime<Utc>>,
    #[serde(default)]
    pub max_devices: Option<u32>,
    #[serde(default)]
    pub can_add_devices: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Debug, Serialize)]
struct AuthRequest<'a> {
    account_number: &'a str,
}

#[derive(Debug, Serialize)]
struct CreateDeviceRequest<'a> {
    pubkey: &'a str,
    hijack_dns: bool,
}

#[derive(Debug, Serialize)]
struct UpdatePubkeyRequest<'a> {
    pubkey: &'a str,
}

#[derive(Debug, Deserialize)]
struct RelaysResponse {
    locations: HashMap<String, MullvadLocation>,
    wireguard: MullvadWireGuardSection,
}

#[derive(Debug, Deserialize)]
struct MullvadLocation {
    country: String,
    city: String,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct MullvadWireGuardSection {
    relays: Vec<MullvadWgRelay>,
}

#[derive(Debug, Deserialize)]
struct MullvadWgRelay {
    hostname: String,
    location: String,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    owned: bool,
    #[serde(default)]
    provider: Option<String>,
    ipv4_addr_in: String,
    #[serde(default)]
    ipv6_addr_in: Option<String>,
    public_key: String,
    #[serde(default)]
    weight: u32,
    #[serde(default)]
    daita: bool,
}

enum RegisterDeviceResult {
    Created(MullvadDevice),
    MaxDevicesReached,
}

impl MullvadClient {
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(crate::APP_USER_AGENT)
            .timeout(StdDuration::from_secs(20))
            .build()
            .context("Failed to initialize Mullvad HTTP client")?;
        Ok(Self { http })
    }

    /// Strips spaces/dashes from user input and validates a 16-digit Mullvad account number.
    pub fn normalize_account_number(raw: &str) -> Result<String> {
        let cleaned: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
        if cleaned.len() != 16 {
            return Err(anyhow!(
                "Mullvad account number must be 16 digits (got {} digits)",
                cleaned.len()
            ));
        }
        Ok(cleaned)
    }

    /// Authenticates with `POST /auth/v1/token` and returns `(access_token, expiry)`.
    pub async fn authenticate(
        &self,
        account_number: &str,
    ) -> Result<(String, Option<DateTime<Utc>>)> {
        let resp = self
            .http
            .post(format!("{MULLVAD_API_BASE}/auth/v1/token"))
            .header("Accept", "application/json")
            .json(&AuthRequest { account_number })
            .send()
            .await
            .context("Failed to contact Mullvad authentication API")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if let Ok(err) = serde_json::from_str::<ApiErrorBody>(&text) {
                if err.code.as_deref() == Some("INVALID_ACCOUNT") {
                    return Err(anyhow!("Invalid Mullvad account number"));
                }
                return Err(anyhow!(
                    "Mullvad auth error ({status}): {} {}",
                    err.code.unwrap_or_default(),
                    err.detail.unwrap_or_default()
                ));
            }
            return Err(anyhow!("Mullvad auth failed ({status}): {text}"));
        }

        let token: TokenResponse = resp
            .json()
            .await
            .context("Failed to decode Mullvad token response")?;
        Ok((token.access_token, token.expiry))
    }

    /// Ensures the cached Mullvad access token is valid, refreshing if near expiry.
    pub async fn ensure_token(&self, account: &mut MullvadAccountState) -> Result<String> {
        let expired = account
            .token_expiry
            .is_none_or(|exp| exp <= Utc::now() + Duration::minutes(5));
        if expired || account.access_token.is_empty() {
            let (token, expiry) = self.authenticate(&account.account_number).await?;
            account.access_token = token;
            account.token_expiry = expiry;
        }
        Ok(account.access_token.clone())
    }

    pub async fn get_account_info(&self, access_token: &str) -> Result<AccountInfoResponse> {
        let resp = self
            .http
            .get(format!("{MULLVAD_API_BASE}/accounts/v1/accounts/me"))
            .bearer_auth(access_token)
            .header("Accept", "application/json")
            .send()
            .await
            .context("Failed to fetch Mullvad account info")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Mullvad account info failed ({status}): {body}"));
        }
        resp.json()
            .await
            .context("Failed to decode Mullvad account info")
    }

    pub async fn list_devices(&self, access_token: &str) -> Result<Vec<MullvadDevice>> {
        let resp = self
            .http
            .get(format!("{MULLVAD_API_BASE}/accounts/v1/devices"))
            .bearer_auth(access_token)
            .header("Accept", "application/json")
            .send()
            .await
            .context("Failed to list Mullvad devices")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Failed to list Mullvad devices ({status}): {body}"));
        }
        resp.json()
            .await
            .context("Failed to decode Mullvad devices list")
    }

    async fn try_register_device(
        &self,
        access_token: &str,
        pubkey: &str,
        hijack_dns: bool,
    ) -> Result<RegisterDeviceResult> {
        let resp = self
            .http
            .post(format!("{MULLVAD_API_BASE}/accounts/v1/devices"))
            .bearer_auth(access_token)
            .header("Accept", "application/json")
            .json(&CreateDeviceRequest { pubkey, hijack_dns })
            .send()
            .await
            .context("Failed to register Mullvad WireGuard device")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if let Ok(err) = serde_json::from_str::<ApiErrorBody>(&text) {
                if err.code.as_deref() == Some("MAX_DEVICES_REACHED") {
                    return Ok(RegisterDeviceResult::MaxDevicesReached);
                }
                return Err(anyhow!(
                    "Mullvad device registration error ({status}): {} {}",
                    err.code.unwrap_or_default(),
                    err.detail.unwrap_or_default()
                ));
            }
            return Err(anyhow!(
                "Mullvad device registration failed ({status}): {text}"
            ));
        }

        let dev: MullvadDevice = resp
            .json()
            .await
            .context("Failed to decode registered Mullvad device")?;
        Ok(RegisterDeviceResult::Created(dev))
    }

    pub async fn rotate_device_key(
        &self,
        account: &mut MullvadAccountState,
    ) -> Result<MullvadDevice> {
        let mut token = self.ensure_token(account).await?;
        let kp = generate_wg_keypair();
        let mut resp = self
            .http
            .put(format!(
                "{MULLVAD_API_BASE}/accounts/v1/devices/{}/pubkey",
                account.device_id
            ))
            .bearer_auth(&token)
            .header("Accept", "application/json")
            .json(&UpdatePubkeyRequest {
                pubkey: &kp.public_key,
            })
            .send()
            .await
            .context("Failed to rotate Mullvad WireGuard key")?;

        if resp.status() == StatusCode::UNAUTHORIZED {
            let (fresh_token, expiry) = self.authenticate(&account.account_number).await?;
            account.access_token.clone_from(&fresh_token);
            account.token_expiry = expiry;
            token = fresh_token;
            resp = self
                .http
                .put(format!(
                    "{MULLVAD_API_BASE}/accounts/v1/devices/{}/pubkey",
                    account.device_id
                ))
                .bearer_auth(&token)
                .header("Accept", "application/json")
                .json(&UpdatePubkeyRequest {
                    pubkey: &kp.public_key,
                })
                .send()
                .await
                .context("Failed to rotate Mullvad WireGuard key")?;
        }

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Mullvad key rotation failed ({status}): {body}"));
        }

        let dev: MullvadDevice = resp
            .json()
            .await
            .context("Failed to decode Mullvad rotated device")?;
        account.wg_private_key = kp.private_key;
        account.wg_public_key = kp.public_key;
        account.ipv4_address.clone_from(&dev.ipv4_address);
        account.ipv6_address.clone_from(&dev.ipv6_address);
        Ok(dev)
    }

    pub async fn delete_device(&self, access_token: &str, device_id: &str) -> Result<()> {
        let resp = self
            .http
            .delete(format!(
                "{MULLVAD_API_BASE}/accounts/v1/devices/{device_id}"
            ))
            .bearer_auth(access_token)
            .send()
            .await
            .context("Failed to revoke Mullvad device")?;

        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Failed to delete Mullvad device ({status}): {body}"));
        }
        Ok(())
    }

    /// Complete login flow: authenticates account number, fetches account info,
    /// generates a fresh X25519 keypair, and registers a new device on Mullvad.
    /// If the 5-device limit is reached, fetches all currently registered devices
    /// and returns `MullvadLoginOutcome::MaxDevicesReached` so the UI can kick one.
    pub async fn login(&self, raw_account_number: &str) -> Result<MullvadLoginOutcome> {
        let account_number = Self::normalize_account_number(raw_account_number)?;
        let (access_token, token_expiry) = self.authenticate(&account_number).await?;
        let info = self.get_account_info(&access_token).await?;
        let kp = generate_wg_keypair();

        match self
            .try_register_device(&access_token, &kp.public_key, false)
            .await?
        {
            RegisterDeviceResult::Created(device) => Ok(MullvadLoginOutcome::LoggedIn(
                MullvadAccountState {
                    account_number,
                    access_token,
                    token_expiry,
                    account_expiry: info.expiry,
                    device_id: device.id,
                    device_name: device.name,
                    wg_private_key: kp.private_key,
                    wg_public_key: kp.public_key,
                    ipv4_address: device.ipv4_address,
                    ipv6_address: device.ipv6_address,
                    max_devices: info.max_devices,
                },
            )),
            RegisterDeviceResult::MaxDevicesReached => {
                let devices = self.list_devices(&access_token).await?;
                Ok(MullvadLoginOutcome::MaxDevicesReached(
                    MullvadPendingDeviceLimit {
                        account_number,
                        access_token,
                        token_expiry,
                        account_expiry: info.expiry,
                        max_devices: info.max_devices,
                        devices,
                    },
                ))
            }
        }
    }

    /// Kicks a specific device off a full Mullvad account and immediately registers
    /// this machine to complete login in one step.
    pub async fn kick_and_complete_login(
        &self,
        pending: &MullvadPendingDeviceLimit,
        device_id_to_kick: &str,
    ) -> Result<MullvadAccountState> {
        let mut access_token = pending.access_token.clone();
        let mut token_expiry = pending.token_expiry;
        if token_expiry.is_none_or(|exp| exp <= Utc::now() + Duration::minutes(2))
            || access_token.is_empty()
        {
            let (fresh, exp) = self.authenticate(&pending.account_number).await?;
            access_token = fresh;
            token_expiry = exp;
        }
        if let Err(err) = self.delete_device(&access_token, device_id_to_kick).await {
            if err.to_string().contains("401") {
                let (fresh, exp) = self.authenticate(&pending.account_number).await?;
                access_token = fresh;
                token_expiry = exp;
                self.delete_device(&access_token, device_id_to_kick).await?;
            } else {
                return Err(err);
            }
        }
        let kp = generate_wg_keypair();
        match self
            .try_register_device(&access_token, &kp.public_key, false)
            .await?
        {
            RegisterDeviceResult::Created(device) => Ok(MullvadAccountState {
                account_number: pending.account_number.clone(),
                access_token,
                token_expiry,
                account_expiry: pending.account_expiry,
                device_id: device.id,
                device_name: device.name,
                wg_private_key: kp.private_key,
                wg_public_key: kp.public_key,
                ipv4_address: device.ipv4_address,
                ipv6_address: device.ipv6_address,
                max_devices: pending.max_devices,
            }),
            RegisterDeviceResult::MaxDevicesReached => Err(anyhow!(
                "Account is still at the device limit; kick another device and try again."
            )),
        }
    }

    /// Logs out cleanly by revoking this device's WireGuard key from Mullvad.
    pub async fn logout(&self, account: &mut MullvadAccountState) -> Result<()> {
        match self.ensure_token(account).await {
            Ok(token) => {
                if let Err(err) = self.delete_device(&token, &account.device_id).await {
                    if err.to_string().contains("401") {
                        if let Ok((fresh, exp)) = self.authenticate(&account.account_number).await {
                            account.access_token.clone_from(&fresh);
                            account.token_expiry = exp;
                            if let Err(e2) = self.delete_device(&fresh, &account.device_id).await {
                                tracing::warn!(
                                    "Failed to revoke Mullvad device {} after token refresh: {e2:#}",
                                    account.device_id
                                );
                            }
                        }
                    } else {
                        tracing::warn!(
                            "Failed to revoke Mullvad device {}: {err:#}",
                            account.device_id
                        );
                    }
                }
            }
            Err(err) => {
                tracing::warn!(
                    "Failed to refresh Mullvad token during logout for device {}: {err:#}",
                    account.device_id
                );
            }
        }
        Ok(())
    }

    /// Fetches all active Mullvad WireGuard relays from `GET /app/v1/relays`.
    pub async fn fetch_relays(&self) -> Result<Vec<Relay>> {
        let resp = self
            .http
            .get(format!("{MULLVAD_API_BASE}/app/v1/relays"))
            .header("Accept", "application/json")
            .send()
            .await
            .context("Failed to fetch Mullvad relay list")?;

        if !resp.status().is_success() {
            return Err(anyhow!("Mullvad relay list returned HTTP {}", resp.status()));
        }

        let payload: RelaysResponse = resp
            .json()
            .await
            .context("Failed to decode Mullvad relay list JSON")?;

        let mut relays = Vec::with_capacity(payload.wireguard.relays.len());
        for r in payload.wireguard.relays {
            if !r.active {
                continue;
            }
            let Ok(ipv4) = r.ipv4_addr_in.parse::<Ipv4Addr>() else {
                continue;
            };
            if crate::crypto::decode_wg_key(&r.public_key).is_err() {
                continue;
            }
            let ipv6 = r
                .ipv6_addr_in
                .as_deref()
                .and_then(|s| s.parse::<Ipv6Addr>().ok());

            let loc = payload.locations.get(&r.location);
            let cc = r
                .location
                .split('-')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("XX")
                .to_ascii_uppercase();
            let raw_country = loc.map_or(cc.as_str(), |l| l.country.as_str());
            let country_name = canonical_country_name(&cc, raw_country);
            let city = loc.map_or_else(|| r.location.clone(), |l| l.city.clone());

            relays.push(Relay {
                id: format!("mullvad:{}", r.hostname),
                provider: Provider::Mullvad,
                country_code: cc,
                country_name,
                city,
                display_label: r.hostname.clone(),
                hostname: r.hostname,
                ipv4_addr: ipv4,
                ipv6_addr: ipv6,
                default_port: 51820,
                public_key: Some(r.public_key),
                pia_region_id: None,
                pia_cn: None,
                latitude: loc.and_then(|l| l.latitude),
                longitude: loc.and_then(|l| l.longitude),
                owned: r.owned,
                daita: r.daita,
                port_forward: false,
                geo_located: false,
                secure_core: false,
                tor: false,
                hosting_provider: r.provider,
                weight: r.weight.max(1),
            });
        }

        Ok(relays)
    }

    /// Builds a ready-to-apply WireGuard `TunnelConfig` for a Mullvad relay.
    pub fn build_tunnel_config(
        account: &MullvadAccountState,
        relay: &Relay,
        settings: &AppSettings,
    ) -> Result<TunnelConfig> {
        let peer_public_key = relay
            .public_key
            .clone()
            .ok_or_else(|| anyhow!("Mullvad relay {} is missing public key", relay.hostname))?;

        let endpoint_port = settings.effective_wg_port(Provider::Mullvad, relay.default_port);

        let address_v6 = if settings.enable_ipv6 {
            account
                .ipv6_address
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        let dns_servers = resolve_mullvad_dns(&settings.dns_mode, address_v6.is_some());

        Ok(TunnelConfig {
            provider: Provider::Mullvad,
            relay_id: relay.id.clone(),
            relay_location: relay.location_title(),
            relay_hostname: relay.hostname.clone(),
            interface_name: DEFAULT_TUNNEL_INTERFACE.to_string(),
            private_key: account.wg_private_key.clone(),
            peer_public_key,
            endpoint_ip: IpAddr::V4(relay.ipv4_addr),
            endpoint_port,
            address_v4: account.ipv4_address.clone(),
            address_v6: address_v6.clone(),
            dns_servers,
            mtu: settings.effective_mtu(Provider::Mullvad.default_mtu()),
            persistent_keepalive: 15,
            kill_switch: settings.kill_switch,
            allow_lan: settings.allow_lan,
            block_ipv6: address_v6.is_none(),
            split_tunnel_enabled: settings.split_tunnel_enabled,
            split_tunnel_binaries: settings.active_split_binaries(),
            split_tunnel_ips: settings.active_split_ips(),
        })
    }
}

fn resolve_mullvad_dns(mode: &DnsMode, allow_ipv6: bool) -> Vec<IpAddr> {
    match mode {
        DnsMode::ProviderDefault => vec![MULLVAD_DEFAULT_DNS_V4],
        DnsMode::MullvadAdBlock => vec![MULLVAD_ADBLOCK_DNS_V4],
        DnsMode::MullvadAdTrackerBlock => vec![MULLVAD_AD_TRACKER_DNS_V4],
        DnsMode::MullvadAdTrackerMalwareBlock => vec![MULLVAD_AD_TRACKER_MALWARE_DNS_V4],
        DnsMode::Custom(raw) => {
            let parsed: Vec<IpAddr> = DnsMode::parse_custom_dns(raw)
                .into_iter()
                .filter(|ip| allow_ipv6 || ip.is_ipv4())
                .collect();
            if parsed.is_empty() {
                vec![MULLVAD_DEFAULT_DNS_V4]
            } else {
                parsed
            }
        }
    }
}
