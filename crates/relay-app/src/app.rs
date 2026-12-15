use crate::desktop_apps::{scan_installed_apps, spawn_user_app, InstalledApp};
use crate::theme::{
    self, apply_obsidian_theme, lerp_color, paint_close_icon, paint_shield_icon, ACCENT_SECURED,
    ACCENT_SECURED_BG, ACCENT_UNSECURED, ACCENT_UNSECURED_BG, BG_BASE, BG_CARD_ALT, BORDER_STRONG, BORDER_SUBTLE, MULLVAD_FG, PIA_FG, PROTON_FG, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::views::{accounts, dashboard, locations, settings, split_tunnel};
use crate::worker::{BackendBridge, WorkerCmd, WorkerEvent};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use relay_core::{
    CountryGroup, ExcludedApp, MullvadAccountState, MullvadDevice, MullvadPendingDeviceLimit,
    PersistedState, ProtonAccountState, ProtonPending2Fa, Provider, ProviderFilter, Relay,
    ServerCatalog, StateStore, TunnelConfig,
};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Locations,
    Accounts,
    SplitTunnel,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Accounts,
}

#[derive(Debug, Clone)]
pub enum ConnectionState {
    Disconnected,
    Connecting {
        relay: Relay,
        stage: String,
    },
    Connected {
        relay: Relay,
        config: TunnelConfig,
        /// Actual public exit IP visible to websites over the tunnel (differs from WireGuard entry IP on PIA/some Mullvad nodes)
        exit_ip: Option<String>,
        connected_at: Instant,
        rx_bytes: u64,
        tx_bytes: u64,
        rx_rate_bps: f64,
        tx_rate_bps: f64,
        last_handshake_epoch_secs: u64,
    },
}

pub struct RelayApp {
    pub screen: Screen,
    pub screen_changed_at: Instant,
    pub connection: ConnectionState,
    pub persisted: PersistedState,
    pub store: StateStore,
    pub catalog: ServerCatalog,
    pub relays_loading: bool,

    // Persistent background daemon status
    pub service_installed: bool,
    pub service_active: bool,
    pub service_busy: bool,

    // Locations screen state
    pub search_query: String,
    pub last_search_query: String,
    pub provider_filter: ProviderFilter,
    pub sort_by_ping: bool,
    pub expanded_countries: HashSet<String>,
    pub expanded_cities: HashSet<String>,
    /// Tracks nodes explicitly collapsed BY THE USER while searching, so search results can be minimized!
    pub search_collapsed_countries: HashSet<String>,
    pub search_collapsed_cities: HashSet<String>,

    // Live server latency & fastest-server selection
    pub relay_pings: HashMap<String, u32>,
    pub city_pings: HashMap<(Provider, String, String), u32>,
    pub pinged_city_keys: HashSet<String>,
    pub pings_loading: bool,
    pub finding_fastest: bool,
    auto_connect_triggered: bool,

    // Split Tunneling screen state
    pub installed_apps: Vec<InstalledApp>,
    pub split_search_query: String,
    pub split_only_running: bool,
    pub split_show_all_apps: bool,
    pub split_ip_input: String,
    pub split_custom_bin_input: String,

    // Accounts screen state (multi-account + device kick flow)
    pub mv_account_input: String,
    pub mv_busy: bool,
    pub mv_add_open: bool,
    pub mv_pending_limit: Option<MullvadPendingDeviceLimit>,
    pub mv_devices_map: HashMap<String, Vec<MullvadDevice>>,
    pub mv_open_devices_for: Option<String>,

    pub pia_user_input: String,
    pub pia_pass_input: String,
    pub pia_show_pass: bool,
    pub pia_busy: bool,
    pub pia_add_open: bool,

    pub proton_user_input: String,
    pub proton_pass_input: String,
    pub proton_show_pass: bool,
    pub proton_2fa_input: String,
    pub proton_pending_2fa: Option<ProtonPending2Fa>,
    pub proton_busy: bool,
    pub proton_add_open: bool,

    // Settings / diagnostics
    pub settings_tab: SettingsTab,
    pub custom_accent_hex: String,
    pub custom_surface_hex: String,
    pub exported_conf: Option<(String, String)>,
    pub logs: Vec<String>,
    pub show_logs: bool,

    // Banner notification: (text, is_error, created_at)
    pub banner: Option<(String, bool, Instant)>,
    banner_cache: Option<(String, bool)>,

    bridge: BackendBridge,
}

impl RelayApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_obsidian_theme(&cc.egui_ctx);

        let store = StateStore::default_location().unwrap_or_else(|_| {
            StateStore::at_path(std::env::temp_dir().join("relay-state.json"))
        });
        let persisted = store.load().unwrap_or_default();
        let mv_add_open = persisted.mullvad_accounts.is_empty();
        let pia_add_open = persisted.pia_accounts.is_empty();
        let proton_add_open = persisted.proton_accounts.is_empty();
        let custom_accent_hex = theme::format_hex_rgb(persisted.settings.custom_accent_rgb);
        let custom_surface_hex = theme::format_hex_rgb(persisted.settings.custom_surface_rgb);

        let bridge = BackendBridge::spawn(cc.egui_ctx.clone());
        bridge.send(WorkerCmd::RefreshRelays {
            proton_account: persisted.active_proton().cloned(),
        });
        bridge.send(WorkerCmd::CheckServiceStatus);

        let installed_apps = scan_installed_apps();

        Self {
            screen: Screen::Dashboard,
            screen_changed_at: Instant::now(),
            connection: ConnectionState::Disconnected,
            persisted,
            store,
            catalog: ServerCatalog::default(),
            relays_loading: true,
            service_installed: relay_tunnel::is_service_installed(),
            service_active: relay_tunnel::is_daemon_available(),
            service_busy: false,
            search_query: String::new(),
            last_search_query: String::new(),
            provider_filter: ProviderFilter::All,
            sort_by_ping: false,
            expanded_countries: HashSet::new(),
            expanded_cities: HashSet::new(),
            search_collapsed_countries: HashSet::new(),
            search_collapsed_cities: HashSet::new(),
            relay_pings: HashMap::new(),
            city_pings: HashMap::new(),
            pinged_city_keys: HashSet::new(),
            pings_loading: false,
            finding_fastest: false,
            auto_connect_triggered: false,
            installed_apps,
            split_search_query: String::new(),
            split_only_running: false,
            split_show_all_apps: false,
            split_ip_input: String::new(),
            split_custom_bin_input: String::new(),
            mv_account_input: String::new(),
            mv_busy: false,
            mv_add_open,
            mv_pending_limit: None,
            mv_devices_map: HashMap::new(),
            mv_open_devices_for: None,
            pia_user_input: String::new(),
            pia_pass_input: String::new(),
            pia_show_pass: false,
            pia_busy: false,
            pia_add_open,
            proton_user_input: String::new(),
            proton_pass_input: String::new(),
            proton_show_pass: false,
            proton_2fa_input: String::new(),
            proton_pending_2fa: None,
            proton_busy: false,
            proton_add_open,
            settings_tab: SettingsTab::General,
            custom_accent_hex,
            custom_surface_hex,
            exported_conf: None,
            logs: Vec::new(),
            show_logs: false,
            banner: None,
            banner_cache: None,
            bridge,
        }
    }

    pub fn accent(&self) -> Color32 {
        theme::accent_color_with_custom(
            self.persisted.settings.accent_theme,
            self.persisted.settings.custom_accent_rgb,
        )
    }

    pub fn surface_base(&self) -> Color32 {
        theme::surface_base_color(
            self.persisted.settings.surface_theme,
            self.persisted.settings.custom_surface_rgb,
        )
    }

    pub fn navigate(&mut self, target: Screen) {
        let resolved = if target == Screen::Accounts {
            self.settings_tab = SettingsTab::Accounts;
            Screen::Settings
        } else {
            target
        };
        if self.screen != resolved {
            if resolved == Screen::SplitTunnel {
                self.installed_apps = scan_installed_apps();
            }
            if resolved == Screen::Settings {
                self.bridge.send(WorkerCmd::CheckServiceStatus);
            }
            self.screen = resolved;
            self.screen_changed_at = Instant::now();
        }
    }

    pub fn save_state(&self) {
        if let Err(e) = self.store.save(&self.persisted) {
            tracing::warn!("Failed to persist state: {e:#}");
        }
    }

    pub fn set_notice(&mut self, msg: impl Into<String>) {
        self.banner = Some((msg.into(), false, Instant::now()));
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.banner = Some((msg.into(), true, Instant::now()));
    }

    pub fn install_background_service(&mut self) {
        self.service_busy = true;
        self.bridge.send(WorkerCmd::InstallService);
    }

    pub fn uninstall_background_service(&mut self) {
        self.service_busy = true;
        self.bridge.send(WorkerCmd::UninstallService);
    }

    pub fn apply_split_tunnel_live(&mut self) {
        self.save_state();
        self.bridge.send(WorkerCmd::ApplySplitTunnel {
            enabled: self.persisted.settings.split_tunnel_enabled,
            binaries: self.persisted.settings.active_split_binaries(),
            ips: self.persisted.settings.active_split_ips(),
        });
    }

    pub fn launch_app_bypassed(&mut self, app_entry: &ExcludedApp) {
        let cmd_str = if app_entry.exec.trim().is_empty() {
            app_entry.binary_name.as_str()
        } else {
            app_entry.exec.as_str()
        };
        match spawn_user_app(cmd_str) {
            Ok(pid) => {
                if !self.persisted.settings.split_tunnel_enabled {
                    self.persisted.settings.split_tunnel_enabled = true;
                    self.apply_split_tunnel_live();
                }
                self.bridge.send(WorkerCmd::ExcludePid { pid });
                self.set_notice(format!(
                    "Launched '{}' bypassing VPN (PID {pid})",
                    app_entry.name
                ));
            }
            Err(e) => {
                self.set_error(format!("Failed to launch '{}': {e}", app_entry.name));
            }
        }
    }

    pub fn rescan_apps(&mut self) {
        self.installed_apps = scan_installed_apps();
    }

    /// Returns the effective provider filter taking logged-in providers into account.
    pub fn effective_provider_filter(&self) -> ProviderFilter {
        let mv = self.persisted.is_logged_in(Provider::Mullvad);
        let pia = self.persisted.is_logged_in(Provider::Pia);
        let proton = self.persisted.is_logged_in(Provider::Proton);
        let count = (mv as u8) + (pia as u8) + (proton as u8);
        match count {
            0 => ProviderFilter::All,
            1 => {
                if mv {
                    ProviderFilter::Mullvad
                } else if pia {
                    ProviderFilter::Pia
                } else {
                    ProviderFilter::Proton
                }
            }
            _ => match self.provider_filter {
                ProviderFilter::Mullvad if !mv => ProviderFilter::All,
                ProviderFilter::Pia if !pia => ProviderFilter::All,
                ProviderFilter::Proton if !proton => ProviderFilter::All,
                other => other,
            },
        }
    }

    /// Strictly returns a selected relay belonging to a CURRENTLY logged-in provider.
    pub fn selected_relay(&self) -> Option<&Relay> {
        let mv = self.persisted.is_logged_in(Provider::Mullvad);
        let pia = self.persisted.is_logged_in(Provider::Pia);
        let proton = self.persisted.is_logged_in(Provider::Proton);
        if !mv && !pia && !proton {
            return None;
        }
        let is_allowed = |r: &Relay| match r.provider {
            Provider::Mullvad => mv,
            Provider::Pia => pia,
            Provider::Proton => proton,
        };
        self.persisted
            .selected_relay_id
            .as_deref()
            .and_then(|id| self.catalog.find_by_id(id))
            .filter(|r| is_allowed(r))
            .or_else(|| self.catalog.relays.iter().find(|r| is_allowed(r)))
    }

    pub fn ensure_valid_selection(&mut self) {
        let mv = self.persisted.is_logged_in(Provider::Mullvad);
        let pia = self.persisted.is_logged_in(Provider::Pia);
        let proton = self.persisted.is_logged_in(Provider::Proton);
        let logged_in_count = (mv as u8) + (pia as u8) + (proton as u8);

        if logged_in_count == 0 {
            self.provider_filter = ProviderFilter::All;
            self.persisted.selected_relay_id = None;
            return;
        } else if logged_in_count == 1 {
            self.provider_filter = if mv {
                ProviderFilter::Mullvad
            } else if pia {
                ProviderFilter::Pia
            } else {
                ProviderFilter::Proton
            };
        } else {
            let filter_valid = match self.provider_filter {
                ProviderFilter::All => true,
                ProviderFilter::Mullvad => mv,
                ProviderFilter::Pia => pia,
                ProviderFilter::Proton => proton,
            };
            if !filter_valid {
                self.provider_filter = ProviderFilter::All;
            }
        }

        let valid = self
            .persisted
            .selected_relay_id
            .as_deref()
            .and_then(|id| self.catalog.find_by_id(id))
            .map(|r| self.persisted.is_logged_in(r.provider))
            .unwrap_or(false);

        if !valid {
            if let Some(pick) = ServerCatalog::pick_relay(&self.catalog.relays, mv, pia, proton) {
                self.persisted.selected_relay_id = Some(pick.id);
                self.save_state();
            } else {
                self.persisted.selected_relay_id = None;
            }
        }
    }

    pub fn active_or_selected_relay_id(&self) -> Option<String> {
        match &self.connection {
            ConnectionState::Connected { relay, .. }
            | ConnectionState::Connecting { relay, .. } => Some(relay.id.clone()),
            ConnectionState::Disconnected => self.selected_relay().map(|r| r.id.clone()),
        }
    }

    pub fn refresh_relays(&mut self) {
        self.relays_loading = true;
        self.relay_pings.clear();
        self.city_pings.clear();
        self.pinged_city_keys.clear();
        self.bridge.send(WorkerCmd::RefreshRelays {
            proton_account: self.persisted.active_proton().cloned(),
        });
    }

    pub fn relay_ping_ms(&self, relay: &Relay) -> Option<u32> {
        if let Some(&ms) = self.relay_pings.get(&relay.id) {
            return Some(ms);
        }
        self.city_pings
            .get(&(relay.provider, relay.country_code.clone(), relay.city.clone()))
            .copied()
    }

    pub fn city_best_ping_ms(&self, relays: &[Relay]) -> Option<u32> {
        relays.iter().filter_map(|r| self.relay_ping_ms(r)).min()
    }

    pub fn country_best_ping_ms(&self, country: &CountryGroup) -> Option<u32> {
        country
            .cities
            .iter()
            .filter_map(|c| self.city_best_ping_ms(&c.relays))
            .min()
    }

    pub fn current_fastest_relay(&self, filter: ProviderFilter) -> Option<(&Relay, u32)> {
        let allow_mv = self.persisted.is_logged_in(Provider::Mullvad);
        let allow_pia = self.persisted.is_logged_in(Provider::Pia);
        let allow_proton = self.persisted.is_logged_in(Provider::Proton);
        self.catalog
            .relays
            .iter()
            .filter(|r| {
                let allowed = match r.provider {
                    Provider::Mullvad => allow_mv,
                    Provider::Pia => allow_pia,
                    Provider::Proton => allow_proton,
                };
                allowed && filter.matches(r.provider)
            })
            .filter_map(|r| {
                let exact = self.relay_pings.get(&r.id).copied();
                let ms = exact.or_else(|| {
                    self.city_pings
                        .get(&(r.provider, r.country_code.clone(), r.city.clone()))
                        .copied()
                })?;
                Some((ms, exact.is_none(), r))
            })
            .min_by_key(|(ms, is_est, _)| (*ms, *is_est))
            .map(|(ms, _, r)| (r, ms))
    }

    pub fn start_ping_scan(&mut self) {
        let allow_mv = self.persisted.is_logged_in(Provider::Mullvad);
        let allow_pia = self.persisted.is_logged_in(Provider::Pia);
        let allow_proton = self.persisted.is_logged_in(Provider::Proton);
        if (!allow_mv && !allow_pia && !allow_proton) || self.catalog.is_empty() {
            self.pings_loading = false;
            return;
        }
        self.pings_loading = true;
        self.bridge.send(WorkerCmd::PingCatalog {
            relays: self.catalog.relays.clone(),
            allow_mv,
            allow_pia,
            allow_proton,
        });
    }

    pub fn ping_city_relays(&mut self, city_key: &str, relays: &[Relay]) {
        if !self.pinged_city_keys.insert(city_key.to_string()) {
            return;
        }
        let targets: Vec<(String, std::net::Ipv4Addr)> = relays
            .iter()
            .filter(|r| !self.relay_pings.contains_key(&r.id))
            .map(|r| (r.id.clone(), r.ipv4_addr))
            .collect();
        if !targets.is_empty() {
            self.bridge.send(WorkerCmd::PingTargets { targets });
        }
    }

    pub fn connect_fastest(&mut self, filter: ProviderFilter) {
        let allow_mv = self.persisted.is_logged_in(Provider::Mullvad);
        let allow_pia = self.persisted.is_logged_in(Provider::Pia);
        let allow_proton = self.persisted.is_logged_in(Provider::Proton);
        if !allow_mv && !allow_pia && !allow_proton {
            self.set_error("Sign in to a VPN account first");
            self.navigate(Screen::Accounts);
            return;
        }
        let candidates: Vec<Relay> = self
            .catalog
            .relays
            .iter()
            .filter(|r| {
                let allowed = match r.provider {
                    Provider::Mullvad => allow_mv,
                    Provider::Pia => allow_pia,
                    Provider::Proton => allow_proton,
                };
                allowed && filter.matches(r.provider)
            })
            .cloned()
            .collect();
        if candidates.is_empty() {
            self.set_error("Server list is still loading");
            return;
        }
        self.finding_fastest = true;
        self.bridge.send(WorkerCmd::FindFastest {
            candidates,
            cached_pings: self.relay_pings.clone(),
            city_pings: self.city_pings.clone(),
        });
    }

    pub fn login_mullvad(&mut self, account_number: String) {
        self.mv_busy = true;
        self.mv_pending_limit = None;
        self.bridge.send(WorkerCmd::LoginMullvad { account_number });
    }

    pub fn kick_pending_and_login_mullvad(&mut self, device_id: String) {
        if let Some(pending) = self.mv_pending_limit.clone() {
            self.mv_busy = true;
            self.bridge.send(WorkerCmd::KickPendingAndLoginMullvad {
                pending,
                device_id,
            });
        }
    }

    pub fn logout_mullvad_account(&mut self, acc: MullvadAccountState) {
        let removing_active = self
            .persisted
            .active_mullvad()
            .map(|a| a.device_id == acc.device_id)
            .unwrap_or(false);
        if removing_active
            && matches!(
                &self.connection,
                ConnectionState::Connected { relay, .. } | ConnectionState::Connecting { relay, .. }
                    if relay.provider == Provider::Mullvad
            )
        {
            self.disconnect();
        }
        self.mv_busy = true;
        if self.mv_open_devices_for.as_deref() == Some(acc.device_id.as_str()) {
            self.mv_open_devices_for = None;
        }
        self.mv_devices_map.remove(&acc.device_id);
        self.bridge.send(WorkerCmd::LogoutMullvad { account: acc });
    }

    pub fn rotate_mullvad_key(&mut self, acc: MullvadAccountState) {
        self.mv_busy = true;
        self.bridge
            .send(WorkerCmd::RotateMullvadKey { account: acc });
    }

    pub fn list_mullvad_devices(&mut self, acc: MullvadAccountState) {
        self.mv_devices_map.remove(&acc.device_id);
        self.mv_open_devices_for = Some(acc.device_id.clone());
        self.bridge
            .send(WorkerCmd::ListMullvadDevices { account: acc });
    }

    pub fn delete_mullvad_device(&mut self, acc: MullvadAccountState, device_id: String) {
        self.bridge.send(WorkerCmd::DeleteMullvadDevice {
            account: acc,
            device_id,
        });
    }

    pub fn login_pia(&mut self, username: String, password: String) {
        self.pia_busy = true;
        self.bridge.send(WorkerCmd::LoginPia { username, password });
    }

    pub fn logout_pia_account(&mut self, username: &str) {
        let removing_active = self
            .persisted
            .active_pia()
            .map(|a| a.username.eq_ignore_ascii_case(username))
            .unwrap_or(false);
        if removing_active
            && matches!(
                &self.connection,
                ConnectionState::Connected { relay, .. } | ConnectionState::Connecting { relay, .. }
                    if relay.provider == Provider::Pia
            )
        {
            self.disconnect();
        }
        self.persisted.remove_pia_by_username(username);
        if self.persisted.pia_accounts.is_empty() {
            self.pia_add_open = true;
        }
        self.ensure_valid_selection();
        self.save_state();
        self.set_notice(format!("Signed out of PIA ({username})"));
    }

    pub fn login_proton(&mut self, username: String, password: String) {
        self.proton_busy = true;
        self.proton_pending_2fa = None;
        self.proton_2fa_input.clear();
        self.bridge
            .send(WorkerCmd::LoginProton { username, password });
    }

    pub fn submit_proton_2fa(&mut self, code: String) {
        if let Some(pending) = self.proton_pending_2fa.clone() {
            self.proton_busy = true;
            self.bridge
                .send(WorkerCmd::SubmitProton2Fa { pending, code });
        }
    }

    pub fn logout_proton_account(&mut self, acc: ProtonAccountState) {
        let removing_active = self
            .persisted
            .active_proton()
            .map(|a| a.username.eq_ignore_ascii_case(&acc.username))
            .unwrap_or(false);
        if removing_active
            && matches!(
                &self.connection,
                ConnectionState::Connected { relay, .. } | ConnectionState::Connecting { relay, .. }
                    if relay.provider == Provider::Proton
            )
        {
            self.disconnect();
        }
        self.proton_busy = true;
        self.bridge.send(WorkerCmd::LogoutProton { account: acc });
    }

    pub fn select_and_maybe_connect(&mut self, relay: Relay) {
        self.persisted.selected_relay_id = Some(relay.id.clone());
        self.save_state();

        if !self.persisted.is_logged_in(relay.provider) {
            self.set_error(format!(
                "Sign in to {} to connect to {}",
                relay.provider.full_name(),
                relay.location_title()
            ));
            self.navigate(Screen::Accounts);
            return;
        }

        self.navigate(Screen::Dashboard);
        self.connect_to_relay(relay);
    }

    pub fn connect_to_relay(&mut self, relay: Relay) {
        self.finding_fastest = false;
        self.pings_loading = false;
        self.persisted.selected_relay_id = Some(relay.id.clone());
        self.persisted.record_recent(&relay.id);
        self.save_state();

        let pia_siblings = if relay.provider == Provider::Pia {
            self.catalog.pia_region_siblings(&relay)
        } else {
            Vec::new()
        };

        self.bridge.send(WorkerCmd::Connect {
            relay,
            pia_siblings,
            mullvad_account: self.persisted.active_mullvad().cloned(),
            pia_account: self.persisted.active_pia().cloned(),
            proton_account: self.persisted.active_proton().cloned(),
            settings: self.persisted.settings.clone(),
        });
    }

    pub fn disconnect(&mut self) {
        self.finding_fastest = false;
        // Immediate optimistic feedback when cancelling an in-flight connection attempt
        if matches!(self.connection, ConnectionState::Connecting { .. }) {
            self.connection = ConnectionState::Disconnected;
        }
        self.bridge.send(WorkerCmd::Disconnect);
    }

    pub fn export_selected_config(&mut self) {
        let Some(relay) = self.selected_relay().cloned() else {
            self.set_error("Sign in and select a server first to export a WireGuard config");
            return;
        };
        let pia_siblings = if relay.provider == Provider::Pia {
            self.catalog.pia_region_siblings(&relay)
        } else {
            Vec::new()
        };
        self.bridge.send(WorkerCmd::ExportConfig {
            relay,
            pia_siblings,
            mullvad_account: self.persisted.active_mullvad().cloned(),
            pia_account: self.persisted.active_pia().cloned(),
            proton_account: self.persisted.active_proton().cloned(),
            settings: self.persisted.settings.clone(),
        });
    }

    fn drain_worker_events(&mut self) {
        while let Ok(evt) = self.bridge.rx.try_recv() {
            match evt {
                WorkerEvent::RelaysLoaded { catalog, warnings } => {
                    self.catalog = catalog;
                    self.relays_loading = false;
                    self.ensure_valid_selection();
                    if !warnings.is_empty() {
                        self.set_error(warnings.join(" | "));
                    }
                    if self.persisted.has_any_account() {
                        if self.persisted.settings.auto_connect_fastest
                            && !self.auto_connect_triggered
                            && matches!(self.connection, ConnectionState::Disconnected)
                        {
                            self.auto_connect_triggered = true;
                            self.pings_loading = true;
                            self.connect_fastest(ProviderFilter::All);
                        } else {
                            self.start_ping_scan();
                        }
                    }
                }

                WorkerEvent::PingsUpdated {
                    results,
                    done,
                    is_full_scan,
                } => {
                    for (relay_id, ms) in results {
                        self.relay_pings.insert(relay_id.clone(), ms);
                        if let Some(relay) = self.catalog.find_by_id(&relay_id) {
                            let key = (
                                relay.provider,
                                relay.country_code.clone(),
                                relay.city.clone(),
                            );
                            self.city_pings
                                .entry(key)
                                .and_modify(|cur| *cur = (*cur).min(ms))
                                .or_insert(ms);
                        }
                    }
                    if is_full_scan && done {
                        self.pings_loading = false;
                    }
                }

                WorkerEvent::FastestFound { relay, ping_ms } => {
                    self.finding_fastest = false;
                    self.relay_pings.insert(relay.id.clone(), ping_ms);
                    let key = (
                        relay.provider,
                        relay.country_code.clone(),
                        relay.city.clone(),
                    );
                    self.city_pings
                        .entry(key)
                        .and_modify(|cur| *cur = (*cur).min(ping_ms))
                        .or_insert(ping_ms);
                    let loc = relay.location_title();
                    self.navigate(Screen::Dashboard);
                    self.connect_to_relay(relay);
                    self.set_notice(format!("Fastest · {loc} ({ping_ms} ms)"));
                }

                WorkerEvent::FastestFailed(msg) => {
                    self.finding_fastest = false;
                    self.set_error(msg);
                }

                WorkerEvent::ServiceStatus {
                    installed,
                    active,
                    notice,
                } => {
                    self.service_installed = installed;
                    self.service_active = active;
                    self.service_busy = false;
                    if let Some(msg) = notice {
                        self.set_notice(msg);
                    }
                }

                WorkerEvent::MullvadLoggedIn(acc) => {
                    self.mv_busy = false;
                    self.mv_pending_limit = None;
                    self.mv_account_input.clear();
                    self.mv_add_open = false;
                    let dev_name = acc.device_name.clone();
                    self.persisted.upsert_mullvad(acc);
                    if self.persisted.is_logged_in(Provider::Pia)
                        || self.persisted.is_logged_in(Provider::Proton)
                    {
                        self.provider_filter = ProviderFilter::All;
                    }
                    self.ensure_valid_selection();
                    self.save_state();
                    self.start_ping_scan();
                    self.set_notice(format!("Mullvad signed in · Device '{dev_name}'"));
                }

                WorkerEvent::MullvadMaxDevices(pending) => {
                    self.mv_busy = false;
                    self.mv_pending_limit = Some(pending);
                    self.set_error(
                        "Device limit reached (5/5). Kick an old device below to sign in.",
                    );
                }

                WorkerEvent::MullvadLoggedOut { device_id } => {
                    self.mv_busy = false;
                    self.persisted.remove_mullvad_by_device(&device_id);
                    if self.persisted.mullvad_accounts.is_empty() {
                        self.mv_add_open = true;
                    }
                    self.ensure_valid_selection();
                    self.save_state();
                    self.set_notice("Signed out of Mullvad account");
                }

                WorkerEvent::MullvadKeyRotated(acc) => {
                    self.mv_busy = false;
                    self.persisted.update_mullvad_by_device(acc);
                    self.save_state();
                    self.set_notice("Mullvad WireGuard key rotated");
                }

                WorkerEvent::MullvadDevicesLoaded {
                    account_device_id,
                    devices,
                } => {
                    self.mv_devices_map.insert(account_device_id, devices);
                }

                WorkerEvent::MullvadDeviceDeleted {
                    account_device_id,
                    device_id,
                } => {
                    if let Some(list) = self.mv_devices_map.get_mut(&account_device_id) {
                        list.retain(|d| d.id != device_id);
                    }
                    self.set_notice("Kicked device from Mullvad account");
                }

                WorkerEvent::PiaLoggedIn(acc) => {
                    self.pia_busy = false;
                    self.pia_user_input.clear();
                    self.pia_pass_input.clear();
                    self.pia_add_open = false;
                    let user = acc.username.clone();
                    self.persisted.upsert_pia(acc);
                    if self.persisted.is_logged_in(Provider::Mullvad)
                        || self.persisted.is_logged_in(Provider::Proton)
                    {
                        self.provider_filter = ProviderFilter::All;
                    }
                    self.ensure_valid_selection();
                    self.save_state();
                    self.start_ping_scan();
                    self.set_notice(format!("PIA signed in as {user}"));
                }

                WorkerEvent::PiaAccountUpdated(acc) => {
                    self.persisted.update_pia_by_username(acc);
                    self.save_state();
                }

                WorkerEvent::ProtonLoggedIn(acc) => {
                    self.proton_busy = false;
                    self.proton_pending_2fa = None;
                    self.proton_user_input.clear();
                    self.proton_pass_input.clear();
                    self.proton_2fa_input.clear();
                    self.proton_add_open = false;
                    let user = acc.username.clone();
                    self.persisted.upsert_proton_account(acc);
                    if self.persisted.is_logged_in(Provider::Mullvad)
                        || self.persisted.is_logged_in(Provider::Pia)
                    {
                        self.provider_filter = ProviderFilter::All;
                    }
                    self.ensure_valid_selection();
                    self.save_state();
                    self.refresh_relays();
                    self.set_notice(format!("Proton VPN signed in as {user}"));
                }

                WorkerEvent::ProtonNeeds2Fa(pending) => {
                    self.proton_busy = false;
                    self.proton_2fa_input.clear();
                    self.proton_pending_2fa = Some(pending);
                    self.set_notice("Enter your 6-digit Proton VPN 2FA code");
                }

                WorkerEvent::ProtonAccountUpdated(acc) => {
                    self.persisted.update_proton_by_username(acc);
                    self.save_state();
                }

                WorkerEvent::ProtonLoggedOut { username } => {
                    self.proton_busy = false;
                    self.persisted.remove_proton_by_username(&username);
                    if self.persisted.proton_accounts.is_empty() {
                        self.proton_add_open = true;
                    }
                    self.ensure_valid_selection();
                    self.save_state();
                    self.refresh_relays();
                    self.set_notice(format!("Signed out of Proton VPN ({username})"));
                }

                WorkerEvent::Connecting { relay, stage } => {
                    self.connection = ConnectionState::Connecting { relay, stage };
                }

                WorkerEvent::Connected { relay, config } => {
                    self.connection = ConnectionState::Connected {
                        relay,
                        config,
                        exit_ip: None,
                        connected_at: Instant::now(),
                        rx_bytes: 0,
                        tx_bytes: 0,
                        rx_rate_bps: 0.0,
                        tx_rate_bps: 0.0,
                        last_handshake_epoch_secs: 0,
                    };
                }

                WorkerEvent::ExitIpResolved { relay_id, ip } => {
                    if let ConnectionState::Connected {
                        relay, exit_ip, ..
                    } = &mut self.connection
                    {
                        if relay.id == relay_id {
                            *exit_ip = Some(ip);
                        }
                    }
                }

                WorkerEvent::Disconnected => {
                    self.connection = ConnectionState::Disconnected;
                }

                WorkerEvent::StatsUpdated {
                    rx_bytes,
                    tx_bytes,
                    rx_rate_bps,
                    tx_rate_bps,
                    last_handshake_epoch_secs,
                } => {
                    if let ConnectionState::Connected {
                        rx_bytes: rx,
                        tx_bytes: tx,
                        rx_rate_bps: rxr,
                        tx_rate_bps: txr,
                        last_handshake_epoch_secs: hs,
                        ..
                    } = &mut self.connection
                    {
                        *rx = rx_bytes;
                        *tx = tx_bytes;
                        *rxr = rx_rate_bps;
                        *txr = tx_rate_bps;
                        *hs = last_handshake_epoch_secs;
                    }
                }

                WorkerEvent::ConfigExported { label, wg_conf } => {
                    self.exported_conf = Some((label, wg_conf));
                }

                WorkerEvent::Error { context, message } => {
                    self.mv_busy = false;
                    self.pia_busy = false;
                    self.proton_busy = false;
                    self.service_busy = false;
                    self.set_error(format!("{context}: {message}"));
                }

                WorkerEvent::Log(line) => {
                    self.logs.push(line);
                    if self.logs.len() > 200 {
                        let excess = self.logs.len() - 200;
                        self.logs.drain(0..excess);
                    }
                }
            }
        }

        if let Some((_, is_err, created)) = &self.banner {
            if !is_err && created.elapsed() > Duration::from_secs(5) {
                self.banner = None;
            }
        }
    }

    fn render_top_header(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let avail_w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 52.0), Sense::hover());

        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        let accent_col = self.accent();
        let inner = rect.shrink2(Vec2::new(14.0, 0.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            ui.horizontal_centered(|ui| {
                // Brand mark (clicking returns to Dashboard)
                let (brand_rect, brand_resp) =
                    ui.allocate_exact_size(Vec2::new(104.0, 32.0), Sense::click());
                if ui.is_rect_visible(brand_rect) {
                    let accent = match &self.connection {
                        ConnectionState::Connected { .. } => accent_col,
                        ConnectionState::Connecting { .. } => theme::ACCENT_CONNECTING,
                        ConnectionState::Disconnected => TEXT_PRIMARY,
                    };
                    paint_shield_icon(
                        ui.painter(),
                        Pos2::new(brand_rect.left() + 9.0, brand_rect.center().y),
                        16.0,
                        accent,
                        0.15,
                    );
                    ui.painter().text(
                        Pos2::new(brand_rect.left() + 24.0, brand_rect.center().y),
                        Align2::LEFT_CENTER,
                        "Relay",
                        FontId::new(14.0, FontFamily::Proportional),
                        TEXT_PRIMARY,
                    );

                    // Provider status dots (Mullvad, PIA, Proton)
                    let mv_on = self.persisted.is_logged_in(Provider::Mullvad);
                    let pia_on = self.persisted.is_logged_in(Provider::Pia);
                    let proton_on = self.persisted.is_logged_in(Provider::Proton);
                    ui.painter().circle_filled(
                        Pos2::new(brand_rect.left() + 68.0, brand_rect.center().y),
                        3.0,
                        if mv_on { MULLVAD_FG } else { BORDER_STRONG },
                    );
                    ui.painter().circle_filled(
                        Pos2::new(brand_rect.left() + 77.0, brand_rect.center().y),
                        3.0,
                        if pia_on { PIA_FG } else { BORDER_STRONG },
                    );
                    ui.painter().circle_filled(
                        Pos2::new(brand_rect.left() + 86.0, brand_rect.center().y),
                        3.0,
                        if proton_on { PROTON_FG } else { BORDER_STRONG },
                    );
                }
                if brand_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.navigate(Screen::Dashboard);
                }

                // Clean 1-click top navigation with smoothly gliding active pill indicator
                let split_on = self.persisted.settings.split_tunnel_enabled;
                let mut clicked_screen: Option<Screen> = None;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    clicked_screen =
                        render_top_nav_tabs(ui, self.screen, split_on, accent_col);
                });
                if let Some(target) = clicked_screen {
                    self.navigate(target);
                }
            });
        });
    }

    fn render_banner(&mut self, ctx: &egui::Context) {
        if let Some((msg, is_error, _)) = &self.banner {
            self.banner_cache = Some((msg.clone(), *is_error));
        }

        let is_open = self.banner.is_some();
        let banner_t = ctx.animate_bool_with_time(egui::Id::new("banner_anim"), is_open, 0.20);
        if banner_t <= 0.002 && !is_open {
            self.banner_cache = None;
            return;
        }

        let Some((msg, is_error)) = self.banner_cache.clone() else {
            return;
        };

        if banner_t > 0.002 && banner_t < 0.998 {
            ctx.request_repaint();
        }

        let ease = theme::ease_out_quint(banner_t);
        let (raw_bg, fg, raw_border) = if is_error {
            (
                ACCENT_UNSECURED_BG,
                ACCENT_UNSECURED,
                ACCENT_UNSECURED.linear_multiply(0.45),
            )
        } else {
            (
                ACCENT_SECURED_BG,
                ACCENT_SECURED,
                ACCENT_SECURED.linear_multiply(0.45),
            )
        };
        let bg = lerp_color(BG_BASE, raw_bg, ease);
        let border = theme::with_alpha(raw_border, (raw_border.a() as f32 * ease).round() as u8);
        let v_pad = (8.0 * ease).round() as i8;
        let height_id = egui::Id::new("banner_natural_h");

        let mut dismiss = false;
        egui::TopBottomPanel::top("notification_banner")
            .frame(
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, border))
                    .inner_margin(egui::Margin::symmetric(12, v_pad)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(ease);

                let mut render_row = |ui: &mut Ui| {
                    let total_w = ui.available_width();
                    let close_btn_w = 24.0;
                    let gap = 8.0;
                    let text_w = (total_w - close_btn_w - gap).max(80.0);

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.allocate_ui_with_layout(
                            Vec2::new(text_w, 0.0),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_max_width(text_w);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&msg).size(11.5).color(fg),
                                    )
                                    .wrap(),
                                );
                            },
                        );

                        let (c_rect, c_resp) =
                            ui.allocate_exact_size(Vec2::new(close_btn_w, 24.0), Sense::click());
                        if ui.is_rect_visible(c_rect) {
                            let hover_t = ui.ctx().animate_bool_with_time(
                                c_resp.id,
                                c_resp.hovered(),
                                0.12,
                            );
                            if hover_t > 0.01 {
                                ui.painter().rect_filled(
                                    c_rect,
                                    CornerRadius::same(6),
                                    theme::with_alpha(fg, (hover_t * 36.0) as u8),
                                );
                            }
                            paint_close_icon(ui.painter(), c_rect.center(), 4.5, fg);
                        }
                        if c_resp.clicked() {
                            dismiss = true;
                        }
                    });
                };

                if ease >= 0.995 && is_open {
                    let resp = ui.scope(|ui| render_row(ui));
                    let h = resp.response.rect.height();
                    if h > 0.0 {
                        ui.ctx().data_mut(|d| d.insert_temp(height_id, h));
                    }
                } else {
                    let last_h: f32 = ui
                        .ctx()
                        .data(|d| d.get_temp(height_id))
                        .unwrap_or(24.0);
                    let cur_h = (last_h * ease).max(1.0);
                    let avail_w = ui.available_width().max(1.0);
                    let (alloc_rect, _) =
                        ui.allocate_exact_size(Vec2::new(avail_w, cur_h), Sense::hover());
                    let child_max = Rect::from_min_size(
                        alloc_rect.min,
                        Vec2::new(alloc_rect.width(), last_h.max(200.0)),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(child_max)
                            .layout(*ui.layout()),
                    );
                    child.set_clip_rect(alloc_rect.intersect(ui.clip_rect()));
                    render_row(&mut child);
                    let measured = child.min_rect().height();
                    if is_open && measured > 0.0 {
                        ui.ctx().data_mut(|d| d.insert_temp(height_id, measured));
                    }
                }
            });

        if dismiss {
            self.banner = None;
        }
    }
}

impl eframe::App for RelayApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_worker_events();

        if self.screen != Screen::Dashboard
            && !ctx.wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.navigate(Screen::Dashboard);
        }

        let transition_t = (self.screen_changed_at.elapsed().as_secs_f32() / 0.22).clamp(0.0, 1.0);
        let ease = theme::ease_out_quint(transition_t);
        let in_transition = transition_t < 1.0;

        if in_transition
            || self.relays_loading
            || matches!(
                self.connection,
                ConnectionState::Connected { .. } | ConnectionState::Connecting { .. }
            )
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else {
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        let target_base = self.surface_base();
        let bg_base = theme::smooth_color(ctx, egui::Id::new("app_surface_base"), target_base, 0.22);
        let bg_header = theme::surface_header_color(bg_base);

        // Top Header Panel
        egui::TopBottomPanel::top("top_header")
            .frame(egui::Frame::new().fill(bg_header))
            .show_separator_line(false)
            .show(ctx, |ui| {
                self.render_top_header(ui);
            });

        self.render_banner(ctx);

        if self.screen == Screen::Dashboard {
            egui::TopBottomPanel::bottom("dashboard_dock")
                .frame(egui::Frame::new().fill(bg_base))
                .show_separator_line(false)
                .show(ctx, |ui| {
                    dashboard::render_dashboard_dock(self, ui);
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(bg_base))
            .show(ctx, |ui| {
                let slide_y = 8.0 * (1.0 - ease);
                let full_rect = ui.max_rect();
                let shifted_rect = if slide_y > 0.05 {
                    Rect::from_min_size(
                        Pos2::new(full_rect.left(), full_rect.top() + slide_y),
                        full_rect.size(),
                    )
                } else {
                    full_rect
                };

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(shifted_rect), |ui| {
                    ui.set_clip_rect(full_rect);
                    ui.multiply_opacity(ease);
                    match self.screen {
                        Screen::Dashboard => dashboard::render_dashboard_hero(self, ui),
                        Screen::Locations => locations::render_locations(self, ui),
                        Screen::Accounts => accounts::render_accounts(self, ui),
                        Screen::SplitTunnel => split_tunnel::render_split_tunnel(self, ui),
                        Screen::Settings => settings::render_settings(self, ui),
                    }
                });
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_state();
        self.bridge.send(WorkerCmd::Shutdown);
        std::thread::sleep(Duration::from_millis(220));
    }
}

fn render_top_nav_tabs(
    ui: &mut Ui,
    current_screen: Screen,
    split_on: bool,
    accent: Color32,
) -> Option<Screen> {
    let items: [(Screen, &str, bool); 4] = [
        (Screen::Dashboard, "VPN", false),
        (Screen::Locations, "Servers", false),
        (Screen::SplitTunnel, "Split", split_on),
        (Screen::Settings, "Settings", false),
    ];

    let font = FontId::new(12.0, FontFamily::Proportional);
    let gap = 4.0_f32;
    let tab_h = 28.0_f32;

    let mut galleys = Vec::with_capacity(items.len());
    let mut widths = [0.0_f32; 4];
    let mut total_w = 0.0_f32;
    for (i, &(_, lbl, has_dot)) in items.iter().enumerate() {
        let galley = ui
            .painter()
            .layout_no_wrap(lbl.to_string(), font.clone(), TEXT_PRIMARY);
        let dot_extra = if has_dot { 9.0 } else { 0.0 };
        let w = (galley.size().x + 20.0 + dot_extra).max(46.0);
        widths[i] = w;
        total_w += w;
        if i + 1 < items.len() {
            total_w += gap;
        }
        galleys.push((galley, dot_extra));
    }

    let (bar_rect, bar_resp) = ui.allocate_exact_size(Vec2::new(total_w, tab_h), Sense::hover());
    let bar_id = bar_resp.id;

    let mut tab_rects = [Rect::NOTHING; 4];
    let mut x = bar_rect.left();
    for i in 0..items.len() {
        tab_rects[i] = Rect::from_min_size(Pos2::new(x, bar_rect.top()), Vec2::new(widths[i], tab_h));
        x += widths[i] + gap;
    }

    let mut clicked = None;
    let mut hovered = [false; 4];
    let mut active_idx = match current_screen {
        Screen::Dashboard => 0,
        Screen::Locations => 1,
        Screen::SplitTunnel => 2,
        Screen::Settings | Screen::Accounts => 3,
    };

    for (i, &(scr, _, _)) in items.iter().enumerate() {
        let resp = ui
            .interact(tab_rects[i], bar_id.with(("nav_tab", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        hovered[i] = resp.hovered();
        if resp.clicked() {
            clicked = Some(scr);
            active_idx = i;
        }
    }

    if ui.is_rect_visible(bar_rect) {
        // Hover backgrounds for inactive tabs
        for i in 0..items.len() {
            let hover_t = theme::ease_out_quint(ui.ctx().animate_bool_with_time(
                bar_id.with(("nav_h", i)),
                hovered[i] && i != active_idx,
                0.13,
            ));
            if hover_t > 0.01 {
                ui.painter().rect_filled(
                    tab_rects[i].shrink2(Vec2::new(1.5, 1.5)),
                    CornerRadius::same(6),
                    theme::with_alpha(BG_CARD_ALT, (hover_t * 140.0) as u8),
                );
            }
        }

        // Smoothly sliding active pill indicator (relative to bar_rect.left() for resize stability)
        let target_rect = tab_rects[active_idx];
        let target_rel_x = target_rect.left() - bar_rect.left();
        let target_w = target_rect.width();
        let anim_rel_x =
            ui.ctx()
                .animate_value_with_time(bar_id.with("pill_x"), target_rel_x, 0.20);
        let anim_w = ui
            .ctx()
            .animate_value_with_time(bar_id.with("pill_w"), target_w, 0.20);
        if (anim_rel_x - target_rel_x).abs() > 0.25 || (anim_w - target_w).abs() > 0.25 {
            ui.ctx().request_repaint();
        }
        let pill_rect = Rect::from_min_size(
            Pos2::new(bar_rect.left() + anim_rel_x, bar_rect.top()),
            Vec2::new(anim_w, tab_h),
        );
        ui.painter().rect(
            pill_rect,
            CornerRadius::same(7),
            BG_CARD_ALT,
            Stroke::new(1.0_f32, theme::with_alpha(BORDER_STRONG, 210)),
            StrokeKind::Inside,
        );

        // Labels & split indicator dots on top
        for (i, ((galley, dot_extra), &(_, _, has_dot))) in
            galleys.into_iter().zip(items.iter()).enumerate()
        {
            let rect = tab_rects[i];
            let active_t = theme::ease_out_quint(ui.ctx().animate_bool_with_time(
                bar_id.with(("nav_a", i)),
                i == active_idx,
                0.16,
            ));
            let hover_t = theme::ease_out_quint(ui.ctx().animate_bool_with_time(
                bar_id.with(("nav_th", i)),
                hovered[i],
                0.13,
            ));
            let fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, active_t.max(hover_t * 0.75));
            let content_w = galley.size().x + dot_extra;
            let start_x = rect.center().x - content_w * 0.5;
            if has_dot {
                ui.painter().circle_filled(
                    Pos2::new(start_x + 2.5, rect.center().y),
                    2.5,
                    accent,
                );
            }
            let text_pos = Pos2::new(
                start_x + dot_extra,
                rect.center().y - galley.size().y * 0.5,
            );
            ui.painter().galley(text_pos, galley, fg);
        }
    }

    clicked
}
