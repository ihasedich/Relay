use crate::catalog::{canonical_country_name, country_centroid};
use crate::crypto::generate_proton_keypair;
use crate::models::{
    DEFAULT_TUNNEL_INTERFACE,
    AppSettings, DnsMode, ProtonAccountState, ProtonLoginOutcome, ProtonPending2Fa, Provider,
    Relay, TunnelConfig,
};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use proton_srp::{SRPAuth, SRPProofB64, SrpHashVersion};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration as StdDuration;
use tokio::sync::Mutex;

const PROTON_API_BASE: &str = "https://vpn-api.proton.me";
const PROTON_CODE_OK: i64 = 1000;
const PROTON_CODE_UNAUTHORIZED: i64 = 401;
const PROTON_CODE_HUMAN_VERIFICATION: i64 = 9001;

pub const PROTON_DEFAULT_DNS_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 2, 0, 1));
pub const PROTON_CLIENT_IPV4_CIDR: &str = "10.2.0.2/32";
pub const PROTON_WG_PORT: u16 = 51820;

#[derive(Clone)]
pub struct ProtonClient {
    http: reqwest::Client,
    /// Serializes single-use `POST /auth/v4/refresh` per Proton UID and caches the latest
    /// `(access_token, refresh_token)` pair so concurrent 401s never burn/revoke a session.
    refresh_cache: Arc<Mutex<HashMap<String, (String, String)>>>,
}

impl std::fmt::Debug for ProtonClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProtonClient").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProtonAuthInfo {
    #[serde(rename = "Code", default)]
    pub code: i64,
    #[serde(rename = "Error", default)]
    pub error: Option<String>,
    #[serde(rename = "Modulus", default)]
    pub modulus: String,
    #[serde(rename = "ServerEphemeral", default)]
    pub server_ephemeral: String,
    #[serde(rename = "Version", default)]
    pub version: u8,
    #[serde(rename = "Salt", default)]
    pub salt: String,
    #[serde(rename = "SRPSession", default)]
    pub srp_session: String,
}

#[derive(Debug, Serialize)]
struct AuthInfoRequest<'a> {
    #[serde(rename = "Username")]
    username: &'a str,
    #[serde(rename = "Intent")]
    intent: &'a str,
}

#[derive(Debug, Serialize)]
struct AuthLoginRequest<'a> {
    #[serde(rename = "Username")]
    username: &'a str,
    #[serde(rename = "ClientEphemeral")]
    client_ephemeral: &'a str,
    #[serde(rename = "ClientProof")]
    client_proof: &'a str,
    #[serde(rename = "SRPSession")]
    srp_session: &'a str,
}

#[derive(Debug, Deserialize)]
struct ProtonAuthResponse {
    #[serde(rename = "Code", default)]
    code: i64,
    #[serde(rename = "Error", default)]
    error: Option<String>,
    #[serde(rename = "UID", default)]
    uid: String,
    #[serde(rename = "AccessToken", default)]
    access_token: String,
    #[serde(rename = "RefreshToken", default)]
    refresh_token: String,
    #[serde(rename = "ServerProof", default)]
    server_proof: String,
    #[serde(rename = "2FA", default)]
    two_factor: Option<ProtonTwoFactorInfo>,
}

#[derive(Debug, Deserialize)]
struct ProtonTwoFactorInfo {
    #[serde(rename = "Enabled", default)]
    enabled: u32,
}

#[derive(Debug, Serialize)]
struct TwoFactorRequest<'a> {
    #[serde(rename = "TwoFactorCode")]
    two_factor_code: &'a str,
}

#[derive(Debug, Deserialize)]
struct ProtonStatusResponse {
    #[serde(rename = "Code", default)]
    code: i64,
    #[serde(rename = "Error", default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProtonVpnInfoResponse {
    #[serde(rename = "Code", default)]
    code: i64,
    #[serde(rename = "VPN", default)]
    vpn: Option<ProtonVpnDetails>,
}

#[derive(Debug, Deserialize)]
struct ProtonVpnDetails {
    #[serde(rename = "PlanTitle", default)]
    plan_title: Option<String>,
    #[serde(rename = "PlanName", default)]
    plan_name: Option<String>,
    #[serde(rename = "MaxTier", default)]
    max_tier: Option<u8>,
}

#[derive(Debug, Serialize)]
struct CertificateSessionRequest<'a> {
    #[serde(rename = "ClientPublicKey")]
    client_public_key: &'a str,
    #[serde(rename = "ClientPublicKeyMode")]
    client_public_key_mode: &'a str,
    #[serde(rename = "Mode")]
    mode: &'a str,
}

#[derive(Debug, Serialize)]
struct CertificatePersistentRequest<'a> {
    #[serde(rename = "ClientPublicKey")]
    client_public_key: &'a str,
    #[serde(rename = "ClientPublicKeyMode")]
    client_public_key_mode: &'a str,
    #[serde(rename = "Mode")]
    mode: &'a str,
    #[serde(rename = "DeviceName")]
    device_name: &'a str,
}

#[derive(Debug, Deserialize)]
struct ProtonCertificateResponse {
    #[serde(rename = "Code", default)]
    code: i64,
    #[serde(rename = "Error", default)]
    error: Option<String>,
    #[serde(rename = "Certificate", default)]
    certificate: Option<String>,
    #[serde(rename = "ExpirationTime", default)]
    expiration_time: Option<i64>,
    #[serde(rename = "RefreshTime", default)]
    refresh_time: Option<i64>,
}

#[derive(Debug, Serialize)]
struct RefreshTokenRequest<'a> {
    #[serde(rename = "UID")]
    uid: &'a str,
    #[serde(rename = "RefreshToken")]
    refresh_token: &'a str,
    #[serde(rename = "ResponseType")]
    response_type: &'a str,
    #[serde(rename = "GrantType")]
    grant_type: &'a str,
    #[serde(rename = "RedirectURI")]
    redirect_uri: &'a str,
}

#[derive(Debug, Deserialize)]
struct ProtonRefreshResponse {
    #[serde(rename = "Code", default)]
    code: i64,
    #[serde(rename = "Error", default)]
    error: Option<String>,
    #[serde(rename = "AccessToken", default)]
    access_token: String,
    #[serde(rename = "RefreshToken", default)]
    refresh_token: String,
}

#[derive(Debug, Deserialize)]
struct ProtonLogicalsResponse {
    #[serde(rename = "Code", default)]
    code: i64,
    #[serde(rename = "Error", default)]
    error: Option<String>,
    #[serde(rename = "LogicalServers", default)]
    logical_servers: Vec<ProtonLogicalServer>,
}

#[derive(Debug, Deserialize)]
struct ProtonLogicalServer {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "ExitCountry", default)]
    exit_country: String,
    #[serde(rename = "Domain", default)]
    domain: String,
    #[serde(rename = "Tier", default)]
    tier: u8,
    #[serde(rename = "Features", default)]
    features: u32,
    #[serde(rename = "City", default)]
    city: Option<String>,
    #[serde(rename = "Status", default)]
    status: u8,
    #[serde(rename = "Load", default)]
    load: u32,
    #[serde(rename = "Location", default)]
    location: Option<ProtonLocation>,
    #[serde(rename = "Servers", default)]
    servers: Vec<ProtonPhysicalServer>,
}

#[derive(Debug, Deserialize)]
struct ProtonLocation {
    #[serde(rename = "Lat", default)]
    lat: Option<f64>,
    #[serde(rename = "Long", default)]
    long: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct ProtonPhysicalServer {
    #[serde(rename = "EntryIP", default)]
    entry_ip: String,
    #[serde(rename = "Domain", default)]
    domain: String,
    #[serde(rename = "Status", default)]
    status: u8,
    #[serde(rename = "X25519PublicKey", default)]
    x25519_public_key: Option<String>,
}

enum AuthCallResult<T> {
    Ok(T),
    Unauthorized,
}

impl ProtonClient {
    pub fn new() -> Result<Self> {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.protonmail.v1+json"),
        );
        default_headers.insert(
            HeaderName::from_static("x-pm-appversion"),
            HeaderValue::from_static("Other"),
        );
        default_headers.insert(
            HeaderName::from_static("x-pm-apiversion"),
            HeaderValue::from_static("4"),
        );

        let http = reqwest::Client::builder()
            .user_agent(crate::APP_USER_AGENT)
            .default_headers(default_headers)
            .connect_timeout(StdDuration::from_secs(6))
            .timeout(StdDuration::from_secs(15))
            .build()
            .context("Failed to initialize Proton VPN HTTP client")?;

        Ok(Self { http, refresh_cache: Arc::new(Mutex::new(HashMap::new())) })
    }

    /// Initiates SRP login by fetching the signed modulus, salt, version, and server ephemeral
    /// from `POST /auth/v4/info`.
    pub async fn fetch_auth_info(&self, username: &str) -> Result<ProtonAuthInfo> {
        let user = username.trim();
        if user.is_empty() {
            return Err(anyhow!("Enter a Proton VPN username or email"));
        }

        let resp = self
            .http
            .post(format!("{PROTON_API_BASE}/auth/v4/info"))
            .json(&AuthInfoRequest {
                username: user,
                intent: "Proton",
            })
            .send()
            .await
            .map_err(|e| sanitize_network_error("Proton auth info request", &e))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .context("Failed to read Proton auth info response")?;

        let parsed: ProtonAuthInfo = serde_json::from_str(&body)
            .map_err(|_| anyhow!("Unexpected Proton auth info response (HTTP {status})"))?;

        check_proton_code(parsed.code, parsed.error.as_deref(), status)?;

        if parsed.modulus.is_empty()
            || parsed.server_ephemeral.is_empty()
            || parsed.srp_session.is_empty()
        {
            return Err(anyhow!("Proton auth info response missing SRP parameters"));
        }

        Ok(parsed)
    }

    /// Authenticates with Proton VPN using SRP-6a (`POST /auth/v4/info` -> `POST /auth/v4`).
    /// If TOTP 2FA is enabled on the account, returns `ProtonLoginOutcome::NeedsTwoFactor`.
    pub async fn login(&self, username: &str, password: &str) -> Result<ProtonLoginOutcome> {
        let user = username.trim().to_string();
        if user.is_empty() || password.is_empty() {
            return Err(anyhow!("Enter both Proton VPN username and password"));
        }

        let info = self.fetch_auth_info(&user).await?;
        let version = SrpHashVersion::try_from(info.version)
            .map_err(|e| anyhow!("Unsupported Proton SRP hash version {}: {e}", info.version))?;

        let user_for_srp = user.clone();
        let password_owned = password.to_string();
        let salt = info.salt.clone();
        let modulus = info.modulus.clone();
        let server_ephemeral = info.server_ephemeral.clone();

        let proofs: SRPProofB64 = tokio::task::spawn_blocking(move || -> Result<SRPProofB64> {
            let auth = SRPAuth::with_pgp(
                Some(&user_for_srp),
                &password_owned,
                version,
                &salt,
                &modulus,
                &server_ephemeral,
            )
            .map_err(|e| anyhow!("Proton SRP verification failed: {e}"))?;
            let raw_proofs = auth
                .generate_proofs()
                .map_err(|e| anyhow!("Proton SRP proof generation failed: {e}"))?;
            Ok(raw_proofs.into())
        })
        .await
        .context("Proton SRP worker task failed")??;

        let resp = self
            .http
            .post(format!("{PROTON_API_BASE}/auth/v4"))
            .json(&AuthLoginRequest {
                username: &user,
                client_ephemeral: &proofs.client_ephemeral,
                client_proof: &proofs.client_proof,
                srp_session: &info.srp_session,
            })
            .send()
            .await
            .map_err(|e| sanitize_network_error("Proton login request", &e))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .context("Failed to read Proton login response")?;

        let parsed: ProtonAuthResponse = serde_json::from_str(&body)
            .map_err(|_| anyhow!("Unexpected Proton login response (HTTP {status})"))?;

        check_proton_code(parsed.code, parsed.error.as_deref(), status)?;

        if !proofs.compare_server_proof(&parsed.server_proof) {
            return Err(anyhow!(
                "Proton SRP server proof mismatch; aborting authentication"
            ));
        }

        if parsed.uid.is_empty()
            || parsed.access_token.is_empty()
            || parsed.refresh_token.is_empty()
        {
            return Err(anyhow!("Proton login response missing session credentials"));
        }

        if parsed
            .two_factor
            .as_ref()
            .is_some_and(|t| t.enabled != 0 && (t.enabled & 1) == 0)
        {
            return Err(anyhow!(
                "Proton account uses hardware/FIDO2 2FA without TOTP; enable an authenticator app (TOTP) to sign in"
            ));
        }

        let needs_2fa = parsed
            .two_factor
            .as_ref()
            .is_some_and(|t| (t.enabled & 1) != 0);

        if needs_2fa {
            return Ok(ProtonLoginOutcome::NeedsTwoFactor(ProtonPending2Fa {
                username: user,
                uid: parsed.uid,
                access_token: parsed.access_token,
                refresh_token: parsed.refresh_token,
            }));
        }

        let account = self
            .finish_session_setup(&user, parsed.uid, parsed.access_token, parsed.refresh_token)
            .await?;

        Ok(ProtonLoginOutcome::LoggedIn(account))
    }

    /// Submits a 6-digit TOTP 2FA code (`POST /auth/v4/2fa`) and completes VPN session setup.
    pub async fn submit_2fa(
        &self,
        pending: &ProtonPending2Fa,
        code: &str,
    ) -> Result<ProtonAccountState> {
        let trimmed = code.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("Enter the 2FA verification code"));
        }

        let resp = self
            .http
            .post(format!("{PROTON_API_BASE}/auth/v4/2fa"))
            .header("x-pm-uid", &pending.uid)
            .bearer_auth(&pending.access_token)
            .json(&TwoFactorRequest {
                two_factor_code: trimmed,
            })
            .send()
            .await
            .map_err(|e| sanitize_network_error("Proton 2FA request", &e))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .context("Failed to read Proton 2FA response")?;

        let parsed: ProtonStatusResponse = serde_json::from_str(&body)
            .map_err(|_| anyhow!("Unexpected Proton 2FA response (HTTP {status})"))?;

        check_proton_code(parsed.code, parsed.error.as_deref(), status)?;

        self.finish_session_setup(
            &pending.username,
            pending.uid.clone(),
            pending.access_token.clone(),
            pending.refresh_token.clone(),
        )
        .await
    }

    async fn finish_session_setup(
        &self,
        username: &str,
        uid: String,
        access_token: String,
        refresh_token: String,
    ) -> Result<ProtonAccountState> {
        let (max_tier, plan_title) = self.fetch_vpn_plan_best_effort(&uid, &access_token).await;

        let kp = generate_proton_keypair();
        let (certificate_pem, cert_expires_at) = match self
            .register_certificate(&uid, &access_token, &kp.ed25519_pubkey_pem)
            .await?
        {
            AuthCallResult::Ok((cert, exp)) => (Some(cert), exp),
            AuthCallResult::Unauthorized => {
                return Err(anyhow!(
                    "Proton session expired during certificate registration"
                ));
            }
        };

        Ok(ProtonAccountState {
            username: username.to_string(),
            uid,
            access_token,
            refresh_token,
            ed25519_seed_b64: kp.ed25519_seed_b64,
            x25519_private_key: kp.x25519_private_key,
            ed25519_pubkey_pem: kp.ed25519_pubkey_pem,
            certificate_pem,
            cert_expires_at,
            plan_title,
            max_tier,
        })
    }

    async fn fetch_vpn_plan_best_effort(
        &self,
        uid: &str,
        access_token: &str,
    ) -> (u8, Option<String>) {
        let Ok(resp) = self
            .http
            .get(format!("{PROTON_API_BASE}/vpn/v2"))
            .header("x-pm-uid", uid)
            .bearer_auth(access_token)
            .send()
            .await
        else {
            return (0, None);
        };

        if !resp.status().is_success() {
            return (0, None);
        }

        let Ok(parsed) = resp.json::<ProtonVpnInfoResponse>().await else {
            return (0, None);
        };

        if parsed.code != PROTON_CODE_OK {
            return (0, None);
        }

        let Some(vpn) = parsed.vpn else {
            return (0, None);
        };

        let max_tier = vpn.max_tier.unwrap_or(0);
        let plan_title = vpn
            .plan_title
            .filter(|s| !s.trim().is_empty())
            .or_else(|| vpn.plan_name.filter(|s| !s.trim().is_empty()));

        (max_tier, plan_title)
    }

    async fn register_certificate(
        &self,
        uid: &str,
        access_token: &str,
        pubkey_pem: &str,
    ) -> Result<AuthCallResult<(String, Option<i64>)>> {
        let session_attempt = self
            .post_certificate(
                uid,
                access_token,
                &CertificateSessionRequest {
                    client_public_key: pubkey_pem,
                    client_public_key_mode: "EC",
                    mode: "session",
                },
            )
            .await;

        match session_attempt {
            Ok(AuthCallResult::Ok(cert)) => Ok(AuthCallResult::Ok(cert)),
            Ok(AuthCallResult::Unauthorized) => Ok(AuthCallResult::Unauthorized),
            Err(session_err) => {
                // Fall back to persistent mode with DeviceName if session mode is rejected
                let persistent_attempt = self
                    .post_certificate(
                        uid,
                        access_token,
                        &CertificatePersistentRequest {
                            client_public_key: pubkey_pem,
                            client_public_key_mode: "EC",
                            mode: "persistent",
                            device_name: "Relay",
                        },
                    )
                    .await;

                match persistent_attempt {
                    Ok(res) => Ok(res),
                    Err(_) => Err(session_err),
                }
            }
        }
    }

    async fn post_certificate<T: Serialize + ?Sized>(
        &self,
        uid: &str,
        access_token: &str,
        payload: &T,
    ) -> Result<AuthCallResult<(String, Option<i64>)>> {
        let resp = self
            .http
            .post(format!("{PROTON_API_BASE}/vpn/v1/certificate"))
            .header("x-pm-uid", uid)
            .bearer_auth(access_token)
            .json(payload)
            .send()
            .await
            .map_err(|e| sanitize_network_error("Proton certificate request", &e))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .context("Failed to read Proton certificate response")?;

        if status == StatusCode::UNAUTHORIZED {
            return Ok(AuthCallResult::Unauthorized);
        }

        let parsed: ProtonCertificateResponse = serde_json::from_str(&body)
            .map_err(|_| anyhow!("Unexpected Proton certificate response (HTTP {status})"))?;

        if parsed.code == PROTON_CODE_UNAUTHORIZED {
            return Ok(AuthCallResult::Unauthorized);
        }

        check_proton_code(parsed.code, parsed.error.as_deref(), status)?;

        let cert = parsed
            .certificate
            .filter(|c| !c.trim().is_empty())
            .ok_or_else(|| anyhow!("Proton certificate response missing Certificate"))?;

        let expires_at = parsed.expiration_time.or(parsed.refresh_time);
        Ok(AuthCallResult::Ok((cert, expires_at)))
    }

    /// Refreshes an expired Proton VPN session via `POST /auth/v4/refresh`, serialized per UID
    /// so concurrent 401s reuse the newly rotated single-use refresh token instead of revoking it.
    pub async fn refresh_session(
        &self,
        account: &ProtonAccountState,
    ) -> Result<ProtonAccountState> {
        let mut cache = self.refresh_cache.lock().await;
        if let Some((cached_access, cached_refresh)) = cache.get(&account.uid) {
            if cached_access != &account.access_token && !cached_access.is_empty() {
                let mut updated = account.clone();
                updated.access_token.clone_from(cached_access);
                updated.refresh_token.clone_from(cached_refresh);
                return Ok(updated);
            }
        }

        let resp = self
            .http
            .post(format!("{PROTON_API_BASE}/auth/v4/refresh"))
            .header("x-pm-uid", &account.uid)
            .json(&RefreshTokenRequest {
                uid: &account.uid,
                refresh_token: &account.refresh_token,
                response_type: "token",
                grant_type: "refresh_token",
                redirect_uri: "https://protonmail.com",
            })
            .send()
            .await
            .map_err(|e| sanitize_network_error("Proton session refresh", &e))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .context("Failed to read Proton refresh response")?;

        let parsed: ProtonRefreshResponse = serde_json::from_str(&body)
            .map_err(|_| anyhow!("Unexpected Proton refresh response (HTTP {status})"))?;

        check_proton_code(parsed.code, parsed.error.as_deref(), status)?;

        if parsed.access_token.is_empty() || parsed.refresh_token.is_empty() {
            return Err(anyhow!(
                "Proton session refresh succeeded without new session credentials"
            ));
        }

        cache.insert(
            account.uid.clone(),
            (parsed.access_token.clone(), parsed.refresh_token.clone()),
        );

        let mut updated = account.clone();
        updated.access_token = parsed.access_token;
        updated.refresh_token = parsed.refresh_token;
        Ok(updated)
    }

    /// Fetches active Proton VPN WireGuard servers (`GET /vpn/v1/logicals`), automatically
    /// refreshing the session once on `401` and mutating `account` in place immediately so
    /// rotated single-use refresh tokens are never lost if a subsequent call fails.
    pub async fn fetch_relays(
        &self,
        account: &mut ProtonAccountState,
    ) -> Result<(Vec<Relay>, bool)> {
        let mut changed = false;
        let logicals = match self.fetch_logicals_once(account).await? {
            AuthCallResult::Ok(logicals) => logicals,
            AuthCallResult::Unauthorized => {
                *account = self.refresh_session(account).await?;
                changed = true;
                match self.fetch_logicals_once(account).await? {
                    AuthCallResult::Ok(logicals) => logicals,
                    AuthCallResult::Unauthorized => {
                        return Err(anyhow!(
                            "Proton VPN session expired; please sign in again"
                        ));
                    }
                }
            }
        };

        // If a transient error at login left plan metadata empty, re-fetch `/vpn/v2` now so
        // paid users are never permanently trapped on Free tier (`max_tier == 0`).
        if account.plan_title.is_none() {
            let (tier, title) = self
                .fetch_vpn_plan_best_effort(&account.uid, &account.access_token)
                .await;
            if title.is_some() || tier != account.max_tier {
                account.max_tier = tier;
                account.plan_title = title;
                changed = true;
            }
        }

        Ok((map_logicals_to_relays(logicals, account), changed))
    }

    async fn fetch_logicals_once(
        &self,
        account: &ProtonAccountState,
    ) -> Result<AuthCallResult<Vec<ProtonLogicalServer>>> {
        let resp = self
            .http
            .get(format!("{PROTON_API_BASE}/vpn/v1/logicals"))
            .header("x-pm-uid", &account.uid)
            .bearer_auth(&account.access_token)
            .send()
            .await
            .map_err(|e| sanitize_network_error("Proton server list request", &e))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .context("Failed to read Proton server list response")?;

        if status == StatusCode::UNAUTHORIZED {
            return Ok(AuthCallResult::Unauthorized);
        }

        let parsed: ProtonLogicalsResponse = serde_json::from_str(&body)
            .map_err(|_| anyhow!("Unexpected Proton server list response (HTTP {status})"))?;

        if parsed.code == PROTON_CODE_UNAUTHORIZED {
            return Ok(AuthCallResult::Unauthorized);
        }

        check_proton_code(parsed.code, parsed.error.as_deref(), status)?;
        Ok(AuthCallResult::Ok(parsed.logical_servers))
    }

    /// Ensures the Proton VPN WireGuard certificate is valid (not missing or expiring within 1 hour),
    /// refreshing the session on `401` if necessary, and builds a ready-to-apply `TunnelConfig`.
    pub async fn prepare_tunnel_config(
        &self,
        account: &mut ProtonAccountState,
        relay: &Relay,
        settings: &AppSettings,
    ) -> Result<(TunnelConfig, bool)> {
        let peer_public_key = relay
            .public_key
            .clone()
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| anyhow!("Proton relay {} is missing public key", relay.display_label))?;

        let mut updated =
            if account.x25519_private_key.is_empty() || account.ed25519_pubkey_pem.is_empty() {
                let kp = generate_proton_keypair();
                account.ed25519_seed_b64 = kp.ed25519_seed_b64;
                account.x25519_private_key = kp.x25519_private_key;
                account.ed25519_pubkey_pem = kp.ed25519_pubkey_pem;
                account.certificate_pem = None;
                account.cert_expires_at = None;
                true
            } else {
                false
            };

        let now = Utc::now().timestamp();
        let cert_needs_refresh = account
            .certificate_pem
            .as_deref()
            .is_none_or(|c| c.trim().is_empty())
            || account.cert_expires_at.is_none_or(|exp| exp <= now + 3600);

        if cert_needs_refresh {
            let (cert, exp) = match self
                .register_certificate(
                    &account.uid,
                    &account.access_token,
                    &account.ed25519_pubkey_pem,
                )
                .await?
            {
                AuthCallResult::Ok(pair) => pair,
                AuthCallResult::Unauthorized => {
                    *account = self.refresh_session(account).await?;
                    match self
                        .register_certificate(
                            &account.uid,
                            &account.access_token,
                            &account.ed25519_pubkey_pem,
                        )
                        .await?
                    {
                        AuthCallResult::Ok(pair) => pair,
                        AuthCallResult::Unauthorized => {
                            return Err(anyhow!(
                                "Proton VPN session expired; please sign in again"
                            ));
                        }
                    }
                }
            };
            account.certificate_pem = Some(cert);
            account.cert_expires_at = exp;
            updated = true;
        }

        let dns_servers = resolve_proton_dns(&settings.dns_mode);

        let config = TunnelConfig {
            provider: Provider::Proton,
            relay_id: relay.id.clone(),
            relay_location: relay.location_title(),
            relay_hostname: relay.display_label.clone(),
            interface_name: DEFAULT_TUNNEL_INTERFACE.to_string(),
            private_key: account.x25519_private_key.clone(),
            peer_public_key,
            endpoint_ip: IpAddr::V4(relay.ipv4_addr),
            endpoint_port: settings.effective_wg_port(Provider::Proton, relay.default_port),
            address_v4: PROTON_CLIENT_IPV4_CIDR.to_string(),
            address_v6: None,
            dns_servers,
            mtu: settings.effective_mtu(Provider::Proton.default_mtu()),
            persistent_keepalive: 15,
            kill_switch: settings.kill_switch,
            allow_lan: settings.allow_lan,
            block_ipv6: true,
            split_tunnel_enabled: settings.split_tunnel_enabled,
            split_tunnel_binaries: settings.active_split_binaries(),
            split_tunnel_ips: settings.active_split_ips(),
        };

        Ok((config, updated))
    }

    /// Best-effort logout via `DELETE /auth/v4`, refreshing once on `401` so remote sessions
    /// are still revoked even if the cached access token expired before sign-out.
    pub async fn logout(&self, account: &ProtonAccountState) -> Result<()> {
        let resp = self
            .http
            .delete(format!("{PROTON_API_BASE}/auth/v4"))
            .header("x-pm-uid", &account.uid)
            .bearer_auth(&account.access_token)
            .send()
            .await;

        if let Ok(r) = resp {
            if r.status() == StatusCode::UNAUTHORIZED {
                if let Ok(refreshed) = self.refresh_session(account).await {
                    let _ = self
                        .http
                        .delete(format!("{PROTON_API_BASE}/auth/v4"))
                        .header("x-pm-uid", &refreshed.uid)
                        .bearer_auth(&refreshed.access_token)
                        .send()
                        .await;
                }
            }
        }
        Ok(())
    }
}

fn check_proton_code(code: i64, error_msg: Option<&str>, status: StatusCode) -> Result<()> {
    if code == PROTON_CODE_OK {
        return Ok(());
    }
    if code == PROTON_CODE_HUMAN_VERIFICATION {
        return Err(anyhow!(
            "Proton requires human verification (CAPTCHA). Sign in via Proton's website or official app first, then try again."
        ));
    }
    if let Some(msg) = error_msg.map(str::trim).filter(|s| !s.is_empty()) {
        return Err(anyhow!("Proton API error (code {code}): {msg}"));
    }
    Err(anyhow!("Proton API error (HTTP {status}, code {code})"))
}

fn sanitize_network_error(op: &str, err: &reqwest::Error) -> anyhow::Error {
    let reason = if err.is_timeout() {
        "timed out"
    } else if err.is_connect() {
        "could not connect to Proton VPN API"
    } else {
        "network or TLS error"
    };
    anyhow!("{op} failed: {reason}")
}

fn normalize_proton_country_code(raw: &str) -> String {
    let upper = raw.trim().to_ascii_uppercase();
    if upper == "UK" {
        "GB".to_string()
    } else {
        upper
    }
}

fn map_logicals_to_relays(
    logicals: Vec<ProtonLogicalServer>,
    account: &ProtonAccountState,
) -> Vec<Relay> {
    let mut relays = Vec::new();
    for logical in logicals {
        if logical.status != 1 {
            continue;
        }
        if logical.tier > 0 && logical.tier > account.max_tier {
            continue;
        }

        let Some(phys) = logical.servers.iter().find(|s| {
            s.status == 1
                && s.entry_ip.trim().parse::<Ipv4Addr>().is_ok()
                && s.x25519_public_key
                    .as_deref()
                    .is_some_and(|k| !k.trim().is_empty())
        }) else {
            continue;
        };

        let Ok(ipv4_addr) = phys.entry_ip.trim().parse::<Ipv4Addr>() else {
            continue;
        };
        let Some(pubkey) = phys
            .x25519_public_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string)
        else {
            continue;
        };

        let cc = normalize_proton_country_code(&logical.exit_country);
        if cc.is_empty() {
            continue;
        }
        let country_name = canonical_country_name(&cc, &cc);
        let city = logical
            .city
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| country_name.clone(), str::to_string);

        let centroid = country_centroid(&cc);
        let latitude = logical
            .location
            .as_ref()
            .and_then(|l| l.lat)
            .or_else(|| centroid.map(|(lat, _)| lat));
        let longitude = logical
            .location
            .as_ref()
            .and_then(|l| l.long)
            .or_else(|| centroid.map(|(_, lon)| lon));

        let hostname = if !logical.domain.trim().is_empty() {
            logical.domain.trim().to_string()
        } else if !phys.domain.trim().is_empty() {
            phys.domain.trim().to_string()
        } else {
            logical.name.clone()
        };

        let weight = 100u32.saturating_sub(logical.load).max(1);
        let secure_core = (logical.features & 1) != 0;
        let tor = (logical.features & 2) != 0;
        let port_forward = (logical.features & 4) != 0;

        relays.push(Relay {
            id: format!("proton:{}", logical.name),
            provider: Provider::Proton,
            country_code: cc,
            country_name,
            city,
            hostname,
            display_label: logical.name,
            ipv4_addr,
            ipv6_addr: None,
            default_port: PROTON_WG_PORT,
            public_key: Some(pubkey),
            pia_region_id: None,
            pia_cn: None,
            latitude,
            longitude,
            owned: false,
            daita: false,
            port_forward,
            geo_located: false,
            secure_core,
            tor,
            hosting_provider: None,
            weight,
        });
    }
    relays
}

fn resolve_proton_dns(mode: &DnsMode) -> Vec<IpAddr> {
    if let DnsMode::Custom(raw) = mode {
        let parsed: Vec<IpAddr> = DnsMode::parse_custom_dns(raw)
            .into_iter()
            .filter(IpAddr::is_ipv4)
            .collect();
        if !parsed.is_empty() {
            return parsed;
        }
    }
    vec![PROTON_DEFAULT_DNS_V4]
}
