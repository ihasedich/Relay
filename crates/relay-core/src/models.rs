use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt::{self, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Default WireGuard interface name used across tunnel configs (overridden on macOS/Windows).
pub const DEFAULT_TUNNEL_INTERFACE: &str = "relay0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Mullvad,
    Pia,
    Proton,
}

impl Provider {
    pub fn display_name(self) -> &'static str {
        match self {
            Provider::Mullvad => "Mullvad",
            Provider::Pia => "PIA",
            Provider::Proton => "Proton",
        }
    }

    pub fn full_name(self) -> &'static str {
        match self {
            Provider::Mullvad => "Mullvad VPN",
            Provider::Pia => "Private Internet Access",
            Provider::Proton => "Proton VPN",
        }
    }

    pub fn short_tag(self) -> &'static str {
        match self {
            Provider::Mullvad => "MV",
            Provider::Pia => "PIA",
            Provider::Proton => "PRO",
        }
    }

    /// Provider-optimal safe default WireGuard MTU when user MTU is set to Auto (`0`).
    pub const fn default_mtu(self) -> u32 {
        match self {
            Provider::Pia => 1280,
            Provider::Mullvad | Provider::Proton => 1360,
        }
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ProviderFilter {
    #[default]
    All,
    Mullvad,
    Pia,
    Proton,
}

impl ProviderFilter {
    pub fn matches(self, provider: Provider) -> bool {
        match self {
            ProviderFilter::All => true,
            ProviderFilter::Mullvad => provider == Provider::Mullvad,
            ProviderFilter::Pia => provider == Provider::Pia,
            ProviderFilter::Proton => provider == Provider::Proton,
        }
    }
}

/// Unified WireGuard relay representation covering Mullvad, PIA, and Proton VPN servers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Relay {
    /// Unique stable identifier across providers, e.g. `mullvad:se-got-wg-001`, `pia:ch:Server-1234`, or `proton:CH#1`.
    pub id: String,
    pub provider: Provider,
    /// Uppercase ISO-3166 alpha-2 country code (e.g. "US", "SE", "CH", "DE").
    pub country_code: String,
    /// Canonical English country name (e.g. "United States", "Sweden").
    pub country_name: String,
    /// City or region display label (e.g. "Gothenburg", "Zurich", "New York").
    pub city: String,
    /// Hostname / server identifier (e.g. `se-got-wg-001` or `Server-12196-6a`).
    pub hostname: String,
    /// Human-readable short display name for the server row.
    pub display_label: String,
    /// WireGuard endpoint IPv4 address.
    pub ipv4_addr: Ipv4Addr,
    /// Optional WireGuard endpoint IPv6 address (Mullvad).
    pub ipv6_addr: Option<Ipv6Addr>,
    /// Default WireGuard UDP port (51820 for Mullvad/Proton, 1337 for PIA).
    pub default_port: u16,
    /// Static WireGuard public key (present for Mullvad/Proton; ephemeral via `/addKey` for PIA).
    pub public_key: Option<String>,
    /// PIA region identifier (e.g. `swiss`, `us_new_york_city`).
    pub pia_region_id: Option<String>,
    /// PIA TLS Common Name / SAN for `/addKey` verification.
    pub pia_cn: Option<String>,
    /// Geographic coordinates (exact for Mullvad/Proton, country/city centroid for PIA).
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// Metadata badges
    pub owned: bool,
    pub daita: bool,
    pub port_forward: bool,
    pub geo_located: bool,
    #[serde(default)]
    pub secure_core: bool,
    #[serde(default)]
    pub tor: bool,
    pub hosting_provider: Option<String>,
    pub weight: u32,
}

impl Relay {
    /// Returns true for normal single-hop relays (excludes Proton Secure Core double-hop & Tor exits).
    pub fn is_standard_routing(&self) -> bool {
        !self.secure_core && !self.tor
    }

    pub fn location_title(&self) -> String {
        if self.city.is_empty() || self.city.eq_ignore_ascii_case(&self.country_name) {
            self.country_name.clone()
        } else {
            format!("{}, {}", self.city, self.country_name)
        }
    }

    pub fn effective_coords(&self) -> Option<(f64, f64)> {
        if let (Some(lat), Some(lon)) = (self.latitude, self.longitude) {
            Some((lat, lon))
        } else {
            crate::catalog::country_centroid(&self.country_code)
        }
    }
}

/// Complete WireGuard tunnel specification ready to apply to a Linux kernel WireGuard interface.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelConfig {
    pub provider: Provider,
    pub relay_id: String,
    pub relay_location: String,
    pub relay_hostname: String,
    pub interface_name: String,
    /// Base64 32-byte client WireGuard private key.
    pub private_key: String,
    /// Base64 32-byte server WireGuard public key.
    pub peer_public_key: String,
    pub endpoint_ip: IpAddr,
    pub endpoint_port: u16,
    /// Client tunnel IPv4 CIDR (e.g. `10.64.12.34/32`).
    pub address_v4: String,
    /// Optional client tunnel IPv6 CIDR (e.g. `fc00:bbbb:...::1/128`).
    pub address_v6: Option<String>,
    /// DNS servers to route through the tunnel.
    pub dns_servers: Vec<IpAddr>,
    pub mtu: u32,
    pub persistent_keepalive: u16,
    pub kill_switch: bool,
    pub allow_lan: bool,
    /// If true, drops IPv6 egress to prevent IPv6 leaks on IPv4-only tunnels (such as PIA/Proton).
    pub block_ipv6: bool,
    /// Split tunneling rules applied via Linux cgroup v2 + nftables fwmark bypass.
    #[serde(default)]
    pub split_tunnel_enabled: bool,
    #[serde(default)]
    pub split_tunnel_binaries: Vec<String>,
    #[serde(default)]
    pub split_tunnel_ips: Vec<String>,
}

impl TunnelConfig {
    /// Generates a standard `wg-quick`-compatible `.conf` file for export or debugging.
    pub fn to_wg_quick_conf(&self) -> String {
        let mut addrs = vec![self.address_v4.clone()];
        if let Some(v6) = &self.address_v6 {
            addrs.push(v6.clone());
        }
        let dns_str = self
            .dns_servers
            .iter()
            .map(|ip| ip.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let allowed_ips = if self.address_v6.is_some() {
            "0.0.0.0/0, ::/0"
        } else {
            "0.0.0.0/0"
        };

        let mut out = String::with_capacity(384);
        let _ = writeln!(
            out,
            "# Relay WireGuard Configuration ({} - {})",
            self.provider.full_name(),
            self.relay_location
        );
        out.push_str("[Interface]\n");
        let _ = writeln!(out, "PrivateKey = {}", self.private_key);
        let _ = writeln!(out, "Address = {}", addrs.join(", "));
        if !dns_str.is_empty() {
            let _ = writeln!(out, "DNS = {dns_str}");
        }
        let _ = writeln!(out, "MTU = {}\n", self.mtu);
        out.push_str("[Peer]\n");
        let _ = writeln!(out, "PublicKey = {}", self.peer_public_key);
        let _ = writeln!(out, "AllowedIPs = {allowed_ips}");
        let _ = writeln!(out, "Endpoint = {}:{}", self.endpoint_ip, self.endpoint_port);
        if self.persistent_keepalive > 0 {
            let _ = writeln!(out, "PersistentKeepalive = {}", self.persistent_keepalive);
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MullvadDevice {
    pub id: String,
    pub name: String,
    pub pubkey: String,
    #[serde(default)]
    pub hijack_dns: bool,
    #[serde(default)]
    pub created: Option<DateTime<Utc>>,
    pub ipv4_address: String,
    #[serde(default)]
    pub ipv6_address: Option<String>,
}

/// Returned when a Mullvad account already has 5 registered devices during login,
/// allowing the user to kick an old device directly inside Relay and complete login.
#[derive(Debug, Clone)]
pub struct MullvadPendingDeviceLimit {
    pub account_number: String,
    pub access_token: String,
    pub token_expiry: Option<DateTime<Utc>>,
    pub account_expiry: Option<DateTime<Utc>>,
    pub max_devices: Option<u32>,
    pub devices: Vec<MullvadDevice>,
}

impl MullvadPendingDeviceLimit {
    pub fn masked_account_number(&self) -> String {
        mask_mullvad_number(&self.account_number)
    }
}

#[derive(Debug, Clone)]
pub enum MullvadLoginOutcome {
    LoggedIn(MullvadAccountState),
    MaxDevicesReached(MullvadPendingDeviceLimit),
}

pub fn mask_mullvad_number(account_number: &str) -> String {
    let digits: String = account_number
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    if digits.len() >= 8 {
        format!("{} **** **** {}", &digits[..4], &digits[digits.len() - 4..])
    } else {
        "**** ****".to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MullvadAccountState {
    pub account_number: String,
    pub access_token: String,
    pub token_expiry: Option<DateTime<Utc>>,
    pub account_expiry: Option<DateTime<Utc>>,
    pub device_id: String,
    pub device_name: String,
    pub wg_private_key: String,
    pub wg_public_key: String,
    pub ipv4_address: String,
    pub ipv6_address: Option<String>,
    #[serde(default)]
    pub max_devices: Option<u32>,
}

impl MullvadAccountState {
    pub fn masked_account_number(&self) -> String {
        mask_mullvad_number(&self.account_number)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PiaAccountState {
    pub username: String,
    /// Stored locally (0600) so PIA's 24h WireGuard token can refresh seamlessly without re-prompting.
    pub password: String,
    pub token: String,
    pub token_obtained_at: DateTime<Utc>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub days_remaining: Option<i64>,
    #[serde(default)]
    pub recurring: Option<bool>,
}

impl PiaAccountState {
    /// PIA tokens expire after 24 hours; proactively refresh after 20 hours.
    pub fn needs_token_refresh(&self) -> bool {
        let age = Utc::now().signed_duration_since(self.token_obtained_at);
        age.num_hours() >= 20
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtonAccountState {
    pub username: String,
    pub uid: String,
    pub access_token: String,
    pub refresh_token: String,
    pub ed25519_seed_b64: String,
    pub x25519_private_key: String,
    pub ed25519_pubkey_pem: String,
    #[serde(default)]
    pub certificate_pem: Option<String>,
    #[serde(default)]
    pub cert_expires_at: Option<i64>,
    #[serde(default)]
    pub plan_title: Option<String>,
    #[serde(default)]
    pub max_tier: u8,
}

#[derive(Debug, Clone)]
pub struct ProtonPending2Fa {
    pub username: String,
    pub uid: String,
    pub access_token: String,
    pub refresh_token: String,
}

#[derive(Debug, Clone)]
pub enum ProtonLoginOutcome {
    LoggedIn(ProtonAccountState),
    NeedsTwoFactor(ProtonPending2Fa),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DnsMode {
    #[default]
    ProviderDefault,
    MullvadAdBlock,
    MullvadAdTrackerBlock,
    MullvadAdTrackerMalwareBlock,
    Custom(String),
}

impl DnsMode {
    /// Parses a comma- or whitespace-separated list of custom DNS IP addresses.
    pub fn parse_custom_dns(raw: &str) -> Vec<IpAddr> {
        raw.split(|c: char| c == ',' || c.is_whitespace())
            .filter_map(|s| s.trim().parse::<IpAddr>().ok())
            .collect()
    }

    pub fn label(&self) -> &'static str {
        match self {
            DnsMode::ProviderDefault => "Provider Default",
            DnsMode::MullvadAdBlock => "Mullvad Ad Blocker",
            DnsMode::MullvadAdTrackerBlock => "Mullvad Ads + Trackers",
            DnsMode::MullvadAdTrackerMalwareBlock => "Mullvad Ads + Trackers + Malware",
            DnsMode::Custom(_) => "Custom DNS",
        }
    }
}

/// Customizable obsidian dashboard background styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BackgroundStyle {
    #[default]
    WorldMap,
    AmbientMesh,
    TopoGrid,
    PureObsidian,
}

impl BackgroundStyle {
    pub const ALL: [BackgroundStyle; 4] = [
        BackgroundStyle::WorldMap,
        BackgroundStyle::AmbientMesh,
        BackgroundStyle::TopoGrid,
        BackgroundStyle::PureObsidian,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BackgroundStyle::WorldMap => "World Map",
            BackgroundStyle::AmbientMesh => "Ambient Glow",
            BackgroundStyle::TopoGrid => "Topo Grid",
            BackgroundStyle::PureObsidian => "Pure Obsidian",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EffectLevel {
    Low,
    #[default]
    Normal,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FlatFill {
    #[default]
    Surface,
    Black,
    Tinted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundEffects {
    pub glow_strength: EffectLevel,
    pub glow_spread: EffectLevel,
    pub radar_spacing: EffectLevel,
    pub radar_dots: bool,
    pub flat_fill: FlatFill,
}

impl Default for BackgroundEffects {
    fn default() -> Self {
        Self {
            glow_strength: EffectLevel::Normal,
            glow_spread: EffectLevel::Normal,
            radar_spacing: EffectLevel::Normal,
            radar_dots: true,
            flat_fill: FlatFill::Surface,
        }
    }
}

/// Customizable base surface/backdrop tint for the window, header, and panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SurfaceTheme {
    #[default]
    Obsidian,
    Pitch,
    Midnight,
    Graphite,
    Nord,
    Custom,
}

impl SurfaceTheme {
    pub const ALL: [SurfaceTheme; 6] = [
        SurfaceTheme::Obsidian,
        SurfaceTheme::Pitch,
        SurfaceTheme::Midnight,
        SurfaceTheme::Graphite,
        SurfaceTheme::Nord,
        SurfaceTheme::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SurfaceTheme::Obsidian => "Obsidian",
            SurfaceTheme::Pitch => "Pitch",
            SurfaceTheme::Midnight => "Midnight",
            SurfaceTheme::Graphite => "Graphite",
            SurfaceTheme::Nord => "Nord",
            SurfaceTheme::Custom => "Custom",
        }
    }
}

/// Customizable primary accent theme for connected state, toggles, and active controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AccentTheme {
    #[default]
    Emerald,
    OceanBlue,
    Cyan,
    Violet,
    Rose,
    Crimson,
    Amber,
    MullvadGold,
    Mono,
    Custom,
}

impl AccentTheme {
    pub const ALL: [AccentTheme; 10] = [
        AccentTheme::Emerald,
        AccentTheme::OceanBlue,
        AccentTheme::Cyan,
        AccentTheme::Violet,
        AccentTheme::Rose,
        AccentTheme::Crimson,
        AccentTheme::Amber,
        AccentTheme::MullvadGold,
        AccentTheme::Mono,
        AccentTheme::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AccentTheme::Emerald => "Emerald",
            AccentTheme::OceanBlue => "Ocean",
            AccentTheme::Cyan => "Cyan",
            AccentTheme::Violet => "Violet",
            AccentTheme::Rose => "Rose",
            AccentTheme::Crimson => "Crimson",
            AccentTheme::Amber => "Amber",
            AccentTheme::MullvadGold => "Gold",
            AccentTheme::Mono => "Mono",
            AccentTheme::Custom => "Custom",
        }
    }
}

fn default_custom_accent_rgb() -> [u8; 3] {
    [124, 108, 255]
}

fn default_custom_surface_rgb() -> [u8; 3] {
    [13, 16, 28]
}

fn default_true() -> bool {
    true
}

/// Fine-grained visibility toggles for the connected Dashboard Tunnel card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelCardConfig {
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_true")]
    pub show_exit_ip: bool,
    #[serde(default = "default_true")]
    pub show_entry_ip: bool,
    #[serde(default = "default_true")]
    pub show_local_ip: bool,
    #[serde(default = "default_true")]
    pub show_speeds: bool,
    #[serde(default = "default_true")]
    pub show_totals: bool,
    #[serde(default = "default_true")]
    pub show_uptime: bool,
    #[serde(default = "default_true")]
    pub show_handshake: bool,
    #[serde(default = "default_true")]
    pub show_split_status: bool,
}

impl Default for TunnelCardConfig {
    fn default() -> Self {
        Self {
            visible: true,
            show_exit_ip: true,
            show_entry_ip: true,
            show_local_ip: true,
            show_speeds: true,
            show_totals: true,
            show_uptime: true,
            show_handshake: true,
            show_split_status: true,
        }
    }
}

/// An application configured to bypass the VPN tunnel (split tunneling).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExcludedApp {
    pub name: String,
    /// Process / binary basename matched against `/proc/<pid>/comm` and `/proc/<pid>/exe`.
    pub binary_name: String,
    /// Full command line (from `.desktop` Exec or binary path) for 1-click "Launch Bypassed".
    #[serde(default)]
    pub exec: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub auto_connect_fastest: bool,
    #[serde(default = "default_true")]
    pub auto_reconnect: bool,
    pub kill_switch: bool,
    pub allow_lan: bool,
    pub enable_ipv6: bool,
    pub dns_mode: DnsMode,
    pub custom_dns_input: String,
    /// Legacy Mullvad WireGuard port field (kept for persisted config backwards compatibility).
    #[serde(default)]
    pub mullvad_wg_port: u16,
    /// User-selected WireGuard UDP port override for Mullvad & Proton (0 = Auto with port fallback).
    #[serde(default)]
    pub wireguard_port: u16,
    /// 0 means Auto (provider-optimal safe MTU: 1360 Mullvad/Proton, 1280 PIA)
    #[serde(default)]
    pub wireguard_mtu: u16,

    // Privacy & UI customization
    #[serde(default)]
    pub hide_ips: bool,
    #[serde(default)]
    pub reduce_motion: bool,
    #[serde(default)]
    pub hide_title_bar: bool,
    #[serde(default)]
    pub background_style: BackgroundStyle,
    #[serde(default)]
    pub background_effects: BackgroundEffects,
    #[serde(default)]
    pub surface_theme: SurfaceTheme,
    #[serde(default = "default_custom_surface_rgb")]
    pub custom_surface_rgb: [u8; 3],
    #[serde(default)]
    pub accent_theme: AccentTheme,
    #[serde(default = "default_custom_accent_rgb")]
    pub custom_accent_rgb: [u8; 3],
    #[serde(default)]
    pub tunnel_card: TunnelCardConfig,

    // Split Tunneling
    #[serde(default)]
    pub split_tunnel_enabled: bool,
    #[serde(default)]
    pub excluded_apps: Vec<ExcludedApp>,
    #[serde(default)]
    pub excluded_ips: Vec<String>,
}

impl AppSettings {
    /// Returns the effective WireGuard MTU, honoring a valid user override (1280..=1420)
    /// or falling back to the provider's safe default.
    pub fn effective_mtu(&self, provider_default: u32) -> u32 {
        if (1280..=1420).contains(&self.wireguard_mtu) {
            u32::from(self.wireguard_mtu)
        } else {
            provider_default
        }
    }

    /// Returns the effective WireGuard UDP port for Mullvad or Proton.
    /// `wireguard_port == 0` means Auto (uses `relay_default_port` and permits automatic fallback).
    pub fn effective_wg_port(&self, provider: Provider, relay_default_port: u16) -> u16 {
        if self.wireguard_port != 0 {
            return self.wireguard_port;
        }
        if provider == Provider::Mullvad
            && self.mullvad_wg_port != 0
            && self.mullvad_wg_port != 51820
        {
            return self.mullvad_wg_port;
        }
        relay_default_port
    }

    /// Alternative WireGuard UDP ports supported by each provider when UDP 51820 is blocked
    /// on restricted Wi-Fi, hotel, corporate, or cellular networks.
    pub fn fallback_wg_ports(provider: Provider) -> &'static [u16] {
        match provider {
            Provider::Mullvad => &[51820, 443, 53, 123],
            Provider::Proton => &[51820, 443, 500, 4500],
            Provider::Pia => &[],
        }
    }

    pub fn active_split_binaries(&self) -> Vec<String> {
        if !self.split_tunnel_enabled {
            return Vec::new();
        }
        self.excluded_apps
            .iter()
            .filter(|a| a.enabled && !a.binary_name.trim().is_empty())
            .map(|a| a.binary_name.trim().to_string())
            .collect()
    }

    pub fn active_split_ips(&self) -> Vec<String> {
        if !self.split_tunnel_enabled {
            return Vec::new();
        }
        self.excluded_ips
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_connect_fastest: false,
            auto_reconnect: true,
            kill_switch: true,
            allow_lan: true,
            enable_ipv6: false,
            dns_mode: DnsMode::ProviderDefault,
            custom_dns_input: "1.1.1.1".to_string(),
            mullvad_wg_port: 0,
            wireguard_port: 0,
            wireguard_mtu: 0,
            hide_ips: false,
            reduce_motion: false,
            hide_title_bar: false,
            background_style: BackgroundStyle::WorldMap,
            background_effects: BackgroundEffects::default(),
            surface_theme: SurfaceTheme::Obsidian,
            custom_surface_rgb: default_custom_surface_rgb(),
            accent_theme: AccentTheme::Emerald,
            custom_accent_rgb: default_custom_accent_rgb(),
            tunnel_card: TunnelCardConfig::default(),
            split_tunnel_enabled: false,
            excluded_apps: Vec::new(),
            excluded_ips: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersistedState {
    // Legacy single-account fields (read for migration, cleared on save)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mullvad: Option<MullvadAccountState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pia: Option<PiaAccountState>,

    // Multi-account storage for Mullvad, PIA, and Proton VPN
    #[serde(default)]
    pub mullvad_accounts: Vec<MullvadAccountState>,
    #[serde(default)]
    pub active_mullvad_idx: usize,

    #[serde(default)]
    pub pia_accounts: Vec<PiaAccountState>,
    #[serde(default)]
    pub active_pia_idx: usize,

    #[serde(default)]
    pub proton_accounts: Vec<ProtonAccountState>,
    #[serde(default)]
    pub active_proton_idx: usize,

    #[serde(default)]
    pub settings: AppSettings,
    pub selected_relay_id: Option<String>,
    #[serde(default)]
    pub favorites: Vec<String>,
    #[serde(default)]
    pub recent_relays: Vec<String>,
}

impl PersistedState {
    /// Migrates any legacy single `mullvad`/`pia` fields into the multi-account vectors.
    pub fn migrate_legacy(&mut self) {
        if let Some(mv) = self.mullvad.take() {
            if !self
                .mullvad_accounts
                .iter()
                .any(|a| a.account_number == mv.account_number)
            {
                self.mullvad_accounts.push(mv);
            }
        }
        if let Some(pia) = self.pia.take() {
            if !self
                .pia_accounts
                .iter()
                .any(|a| a.username.eq_ignore_ascii_case(&pia.username))
            {
                self.pia_accounts.push(pia);
            }
        }
        self.clamp_indices();
    }

    pub fn clamp_indices(&mut self) {
        if self.mullvad_accounts.is_empty() {
            self.active_mullvad_idx = 0;
        } else if self.active_mullvad_idx >= self.mullvad_accounts.len() {
            self.active_mullvad_idx = self.mullvad_accounts.len() - 1;
        }

        if self.pia_accounts.is_empty() {
            self.active_pia_idx = 0;
        } else if self.active_pia_idx >= self.pia_accounts.len() {
            self.active_pia_idx = self.pia_accounts.len() - 1;
        }

        if self.proton_accounts.is_empty() {
            self.active_proton_idx = 0;
        } else if self.active_proton_idx >= self.proton_accounts.len() {
            self.active_proton_idx = self.proton_accounts.len() - 1;
        }
    }

    pub fn active_mullvad(&self) -> Option<&MullvadAccountState> {
        self.mullvad_accounts
            .get(self.active_mullvad_idx)
            .or_else(|| self.mullvad_accounts.first())
    }

    pub fn active_pia(&self) -> Option<&PiaAccountState> {
        self.pia_accounts
            .get(self.active_pia_idx)
            .or_else(|| self.pia_accounts.first())
    }

    pub fn active_proton(&self) -> Option<&ProtonAccountState> {
        self.proton_accounts
            .get(self.active_proton_idx)
            .or_else(|| self.proton_accounts.first())
    }

    pub fn upsert_mullvad(&mut self, acc: MullvadAccountState) {
        if let Some(pos) = self
            .mullvad_accounts
            .iter()
            .position(|a| a.account_number == acc.account_number)
        {
            self.mullvad_accounts[pos] = acc;
            self.active_mullvad_idx = pos;
        } else {
            self.mullvad_accounts.push(acc);
            self.active_mullvad_idx = self.mullvad_accounts.len() - 1;
        }
    }

    pub fn update_mullvad_by_device(&mut self, acc: MullvadAccountState) {
        if let Some(pos) = self
            .mullvad_accounts
            .iter()
            .position(|a| a.device_id == acc.device_id || a.account_number == acc.account_number)
        {
            self.mullvad_accounts[pos] = acc;
        }
    }

    pub fn remove_mullvad_by_device(&mut self, device_id: &str) {
        self.mullvad_accounts.retain(|a| a.device_id != device_id);
        self.clamp_indices();
    }

    pub fn upsert_pia(&mut self, acc: PiaAccountState) {
        if let Some(pos) = self
            .pia_accounts
            .iter()
            .position(|a| a.username.eq_ignore_ascii_case(&acc.username))
        {
            self.pia_accounts[pos] = acc;
            self.active_pia_idx = pos;
        } else {
            self.pia_accounts.push(acc);
            self.active_pia_idx = self.pia_accounts.len() - 1;
        }
    }

    pub fn update_pia_by_username(&mut self, acc: PiaAccountState) {
        if let Some(pos) = self
            .pia_accounts
            .iter()
            .position(|a| a.username.eq_ignore_ascii_case(&acc.username))
        {
            self.pia_accounts[pos] = acc;
        }
    }

    pub fn remove_pia_by_username(&mut self, username: &str) {
        self.pia_accounts
            .retain(|a| !a.username.eq_ignore_ascii_case(username));
        self.clamp_indices();
    }

    pub fn upsert_proton_account(&mut self, acc: ProtonAccountState) {
        if let Some(pos) = self
            .proton_accounts
            .iter()
            .position(|a| a.username.eq_ignore_ascii_case(&acc.username))
        {
            self.proton_accounts[pos] = acc;
            self.active_proton_idx = pos;
        } else {
            self.proton_accounts.push(acc);
            self.active_proton_idx = self.proton_accounts.len() - 1;
        }
    }

    pub fn update_proton_by_username(&mut self, acc: ProtonAccountState) {
        if let Some(pos) = self
            .proton_accounts
            .iter()
            .position(|a| a.username.eq_ignore_ascii_case(&acc.username))
        {
            self.proton_accounts[pos] = acc;
        }
    }

    pub fn remove_proton_by_username(&mut self, username: &str) {
        self.proton_accounts
            .retain(|a| !a.username.eq_ignore_ascii_case(username));
        self.clamp_indices();
    }

    pub fn is_logged_in(&self, provider: Provider) -> bool {
        match provider {
            Provider::Mullvad => !self.mullvad_accounts.is_empty(),
            Provider::Pia => !self.pia_accounts.is_empty(),
            Provider::Proton => !self.proton_accounts.is_empty(),
        }
    }

    pub fn has_any_account(&self) -> bool {
        !self.mullvad_accounts.is_empty()
            || !self.pia_accounts.is_empty()
            || !self.proton_accounts.is_empty()
    }

    pub fn total_account_count(&self) -> usize {
        self.mullvad_accounts.len() + self.pia_accounts.len() + self.proton_accounts.len()
    }

    pub fn toggle_favorite(&mut self, relay_id: &str) {
        if let Some(pos) = self.favorites.iter().position(|x| x == relay_id) {
            self.favorites.remove(pos);
        } else {
            self.favorites.push(relay_id.to_string());
        }
    }

    pub fn is_favorite(&self, relay_id: &str) -> bool {
        self.favorites.iter().any(|x| x == relay_id)
    }

    pub fn record_recent(&mut self, relay_id: &str) {
        self.recent_relays.retain(|x| x != relay_id);
        self.recent_relays.insert(0, relay_id.to_string());
        self.recent_relays.truncate(8);
    }
}
