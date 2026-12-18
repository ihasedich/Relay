use crate::desktop_apps::{scan_installed_apps, spawn_user_app, InstalledApp};
use crate::theme::{
    self, apply_obsidian_theme, lerp_color, paint_close_icon, ACCENT_SECURED,
    ACCENT_SECURED_BG, ACCENT_UNSECURED, ACCENT_UNSECURED_BG, BG_CARD_ALT,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::{accounts, dashboard, locations, settings, split_tunnel};
use crate::worker::{BackendBridge, WorkerCmd, WorkerEvent};
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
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
        config: Box<TunnelConfig>,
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

const LOGO_OPTIONS: egui::TextureOptions =
    egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));

fn logo_image(icon: &egui::IconData) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba)
}

pub struct RelayApp {
    logo: egui::TextureHandle,
    pub screen: Screen,
    pub account_provider: Provider,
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
    pub location_groups: Option<(egui::Id, Vec<CountryGroup>)>,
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

    // Message, error severity, and start time for the current notification.
    banner: Option<(String, bool, Instant)>,

    bridge: BackendBridge,
}

impl RelayApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        store: StateStore,
        persisted: PersistedState,
        icon: &egui::IconData,
    ) -> Self {
        apply_obsidian_theme(&cc.egui_ctx);
        let logo = cc.egui_ctx.load_texture("Relay", logo_image(icon), LOGO_OPTIONS);

        let mv_add_open = persisted.mullvad_accounts.is_empty();
        let pia_add_open = persisted.pia_accounts.is_empty();
        let proton_add_open = persisted.proton_accounts.is_empty();
        let custom_accent_hex = theme::format_hex_rgb(persisted.settings.custom_accent_rgb);
        let custom_surface_hex = theme::format_hex_rgb(persisted.settings.custom_surface_rgb);

        let bridge = BackendBridge::spawn(cc.egui_ctx.clone());
        bridge.send(WorkerCmd::CheckServiceStatus);
        bridge.send(WorkerCmd::SyncExistingTunnel {
            mullvad_account: persisted.active_mullvad().cloned(),
            pia_account: persisted.active_pia().cloned(),
            proton_account: persisted.active_proton().cloned(),
            settings: persisted.settings.clone(),
        });
        bridge.send(WorkerCmd::RefreshRelays {
            proton_account: persisted.active_proton().cloned(),
        });

        let installed_apps = scan_installed_apps();

        Self {
            logo,
            screen: Screen::Dashboard,
            account_provider: Provider::Mullvad,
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
            location_groups: None,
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
            .is_some_and(|r| self.persisted.is_logged_in(r.provider));

        if !valid {
            if let Some(pick) = ServerCatalog::pick_relay(&self.catalog.relays, mv, pia, proton) {
                self.persisted.selected_relay_id = Some(pick.id);
                self.save_state();
            } else {
                self.persisted.selected_relay_id = None;
            }
        }
    }

    pub fn active_or_selected_relay(&self) -> Option<&Relay> {
        match &self.connection {
            ConnectionState::Connected { relay, .. }
            | ConnectionState::Connecting { relay, .. } => Some(relay),
            ConnectionState::Disconnected => self.selected_relay(),
        }
    }

    pub fn active_or_selected_relay_id(&self) -> Option<String> {
        self.active_or_selected_relay().map(|relay| relay.id.clone())
    }

    pub fn refresh_relays(&mut self) {
        self.relays_loading = true;
        self.relay_pings.clear();
        self.location_groups = None;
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
                Some((!r.is_standard_routing(), ms, exact.is_none(), std::cmp::Reverse(r.weight), r))
            })
            .min_by_key(|(non_std, ms, is_est, rev_w, _)| (*non_std, *ms, *is_est, *rev_w))
            .map(|(_, ms, _, _, r)| (r, ms))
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
            self.pings_loading = false;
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
            self.pings_loading = false;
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
            .is_some_and(|a| a.device_id == acc.device_id);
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
            .is_some_and(|a| a.username.eq_ignore_ascii_case(username));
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
            .is_some_and(|a| a.username.eq_ignore_ascii_case(&acc.username));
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
        self.pings_loading = false;
        // Immediate optimistic feedback when cancelling an in-flight connection attempt
        if matches!(self.connection, ConnectionState::Connecting { .. }) {
            self.connection = ConnectionState::Disconnected;
        }
        self.bridge.send(WorkerCmd::Disconnect);
    }

    /// Returns true when the user has changed tunnel-level settings (kill switch, LAN, IPv6,
    /// DNS, MTU, WireGuard port, or active Mullvad key) that differ from the currently active tunnel.
    pub fn needs_reconnect_for_settings(&self) -> bool {
        let ConnectionState::Connected { config, .. } = &self.connection else {
            return false;
        };
        let st = &self.persisted.settings;
        if config.kill_switch != st.kill_switch || config.allow_lan != st.allow_lan {
            return true;
        }
        if config.mtu != st.effective_mtu(config.provider.default_mtu()) {
            return true;
        }
        if config.provider == Provider::Mullvad {
            if let Some(active_mv) = self.persisted.active_mullvad() {
                if config.private_key != active_mv.wg_private_key {
                    return true;
                }
                let has_v6_addr = active_mv
                    .ipv6_address
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty());
                if has_v6_addr && config.address_v6.is_some() != st.enable_ipv6 {
                    return true;
                }
            }
        }
        if config.provider != Provider::Pia
            && st.wireguard_port != 0
            && config.endpoint_port != st.wireguard_port
        {
            return true;
        }
        if let relay_core::DnsMode::Custom(raw) = &st.dns_mode {
            let desired = relay_core::DnsMode::parse_custom_dns(raw);
            if !desired.is_empty() && config.dns_servers != desired {
                return true;
            }
        } else {
            let expected_default = match config.provider {
                Provider::Mullvad => std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 64, 0, 1)),
                Provider::Proton => std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 2, 0, 1)),
                Provider::Pia => std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 242)),
            };
            // PIA gateways can return a region-specific 10.x DNS IP; only flag when custom DNS was active
            if config.provider != Provider::Pia
                && st.dns_mode == relay_core::DnsMode::ProviderDefault
                && config.dns_servers != vec![expected_default]
            {
                return true;
            }
            if config.provider == Provider::Pia
                && config
                    .dns_servers
                    .iter()
                    .any(|ip| !matches!(ip, std::net::IpAddr::V4(v4) if v4.octets()[0] == 10))
            {
                return true;
            }
        }
        false
    }

    pub fn reconnect_current(&mut self) {
        let current = match &self.connection {
            ConnectionState::Connected { relay, .. } => {
                self.catalog
                    .find_by_id(&relay.id)
                    .cloned()
                    .unwrap_or_else(|| relay.clone())
            }
            _ => return,
        };
        self.connect_to_relay(current);
    }

    pub fn export_selected_config(&mut self) {
        let Some(relay) = self.active_or_selected_relay().cloned() else {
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
            let first_sign_in = !self.persisted.has_any_account()
                && self.screen == Screen::Settings
                && self.settings_tab == SettingsTab::Accounts;
            match evt {
                WorkerEvent::RelaysLoaded { catalog, warnings } => {
                    self.catalog = catalog;
                    self.location_groups = None;
                    self.relays_loading = false;
                    if let ConnectionState::Connected { relay, .. } = &mut self.connection {
                        if let Some(full) = self.catalog.find_by_id(&relay.id) {
                            *relay = full.clone();
                        }
                    }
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
                    // Update latency badges live, but don't reorder the list on each ping.
                    if done && self.sort_by_ping {
                        self.location_groups = None;
                    }
                }

                WorkerEvent::FastestFound { relay, ping_ms } => {
                    self.finding_fastest = false;
                    self.pings_loading = false;
                    if self.sort_by_ping {
                        self.location_groups = None;
                    }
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
                    self.pings_loading = false;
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
                    self.account_provider = Provider::Mullvad;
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
                    self.account_provider = Provider::Proton;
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

                WorkerEvent::Connected { relay, config, stats } => {
                    self.connection = ConnectionState::Connected {
                        relay,
                        config,
                        exit_ip: None,
                        connected_at: Instant::now(),
                        rx_bytes: stats.rx_bytes,
                        tx_bytes: stats.tx_bytes,
                        rx_rate_bps: 0.0,
                        tx_rate_bps: 0.0,
                        last_handshake_epoch_secs: stats.last_handshake_epoch_secs,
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
                    if context == "Mullvad Devices" {
                        self.mv_open_devices_for = None;
                    }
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
            if first_sign_in && self.persisted.has_any_account() {
                self.navigate(Screen::Dashboard);
            }
        }
    }

    pub(crate) fn refresh_logo(&mut self, ctx: &egui::Context) {
        let icon = theme::logo_icon(&self.persisted.settings);
        self.logo.set(logo_image(&icon), LOGO_OPTIONS);
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(icon)));
    }

    pub(crate) fn paint_logo(&self, painter: &egui::Painter, center: Pos2, size: f32) {
        painter.image(
            self.logo.id(),
            Rect::from_center_size(center, Vec2::splat(size)),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    fn render_top_header(&mut self, ui: &mut Ui) {
        let accent = self.accent();
        let (header, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::hover());
        if self.persisted.settings.hide_title_bar {
            let drag = ui.interact(header.shrink(5.0), ui.id().with("window_drag"), Sense::click_and_drag());
            if drag.double_clicked() {
                let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started_by(egui::PointerButton::Primary) && ui.input(|i| i.pointer.primary_down()) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }
        let painter = ui.painter();
        let brand = Rect::from_center_size(
            Pos2::new(header.left() + 43.0, header.center().y),
            Vec2::new(68.0, 36.0),
        );
        self.paint_logo(painter, brand.left_center() + Vec2::new(14.0, 0.0), 25.0);
        painter.text(
            brand.left_center() + Vec2::new(30.0, 0.0),
            Align2::LEFT_CENTER,
            "Relay",
            FontId::proportional(16.0),
            TEXT_PRIMARY,
        );

        let nav_width = (header.right() - brand.right() - 17.0).min(344.0);
        let nav = Rect::from_center_size(
            header.right_center() - Vec2::new(10.0 + nav_width * 0.5, 0.0),
            Vec2::new(nav_width, 36.0),
        );
        if let Some(target) = render_top_nav_tabs(
            ui,
            nav,
            self.screen,
            self.persisted.settings.split_tunnel_enabled,
            accent,
        ) {
            self.navigate(target);
        }
        let home = ui
            .interact(brand, ui.id().with("home"), Sense::click() - Sense::focusable_noninteractive())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("VPN dashboard");
        if home.clicked() {
            self.navigate(Screen::Dashboard);
        }
    }

    fn render_banner(&mut self, ui: &Ui, bounds: Rect) {
        let Some((message, is_error, created)) = &self.banner else {
            return;
        };
        let ctx = ui.ctx();
        let age = created.elapsed();
        let lifetime = Duration::from_secs(5);
        let fade = Duration::from_secs_f32(ui.style().animation_time);
        let mut opacity = 1.0;
        if !is_error {
            let remaining = lifetime.saturating_sub(age);
            if remaining.is_zero() {
                self.banner = None;
                return;
            }
            if remaining > fade {
                ctx.request_repaint_after(remaining.saturating_sub(fade));
            } else {
                opacity = remaining.as_secs_f32() / fade.as_secs_f32();
                ctx.request_repaint();
            }
        }
        if age < fade {
            opacity = theme::ease_out_quint(age.as_secs_f32() / fade.as_secs_f32());
            ctx.request_repaint();
        }

        let (accent, tint) = if *is_error {
            (ACCENT_UNSECURED, ACCENT_UNSECURED_BG)
        } else {
            (ACCENT_SECURED, ACCENT_SECURED_BG)
        };
        // Size the text before positioning the overlay. Neither a wrapped message nor a
        // replacement notice should shift the underlying controls or the dismiss target.
        let max_width = (bounds.width() - 28.0).min(420.0);
        let text_width = max_width - 92.0;
        let galley = ui.painter().layout(
            message.clone(),
            FontId::proportional(13.5),
            TEXT_PRIMARY,
            text_width,
        );
        let max_text_h = (bounds.height() * 0.32).min(136.0);
        let text_h = galley.size().y.min(max_text_h);
        let size = Vec2::new(
            (galley.size().x + 92.0).max(248.0).min(max_width),
            (text_h + 24.0).max(50.0),
        );
        // Keep the dashboard dock and the other screens' search/tab controls accessible.
        let top = if self.screen == Screen::Dashboard {
            bounds.top() + 14.0
        } else {
            bounds.bottom() - size.y - 14.0
        };
        let pos = Pos2::new(bounds.center().x - size.x * 0.5, top);
        let dismiss = egui::Area::new(egui::Id::new("notification"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .default_size(size)
            .movable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(opacity);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let radius = CornerRadius::same(13);
                let shadow = egui::Shadow {
                    offset: [0, 4],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                };
                ui.painter().add(shadow.as_shape(rect, radius));
                ui.painter().rect(
                    rect,
                    radius,
                    lerp_color(BG_CARD_ALT, tint, 0.36),
                    Stroke::new(1.0_f32, theme::with_alpha(accent, 92)),
                    StrokeKind::Inside,
                );

                let center = rect.left_center() + Vec2::new(25.0, 0.0);
                ui.painter().circle_filled(center, 12.0, theme::with_alpha(accent, 36));
                if *is_error {
                    ui.painter().vline(center.x, center.y - 5.0..=center.y + 1.0, Stroke::new(2.0_f32, accent));
                    ui.painter().circle_filled(center + Vec2::new(0.0, 4.5), 1.25, accent);
                } else {
                    theme::paint_check_icon(ui.painter(), center, 5.5, accent);
                }

                let text_pos = rect.left_center() + Vec2::new(46.0, -text_h * 0.5);
                if galley.size().y > text_h {
                    let text_rect = Rect::from_min_size(text_pos, Vec2::new(rect.width() - 88.0, text_h));
                    let mut body = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
                    egui::ScrollArea::vertical()
                        .id_salt(created)
                        .max_height(text_h)
                        .show(&mut body, |ui| {
                            let (area, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                            ui.painter().galley(area.min, galley, TEXT_PRIMARY);
                        });
                } else {
                    ui.painter().galley(text_pos, galley, TEXT_PRIMARY);
                }

                let close = Rect::from_center_size(
                    rect.right_center() - Vec2::new(24.0, 0.0),
                    Vec2::splat(34.0),
                );
                let response = ui.interact(close, ui.id().with("close"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Dismiss notification");
                let hover = ctx.animate_bool(response.id, response.hovered());
                let alpha = if response.is_pointer_button_down_on() { 36 } else { (hover * 21.0) as u8 };
                ui.painter().rect_filled(close, CornerRadius::same(8), Color32::from_white_alpha(alpha));
                paint_close_icon(
                    ui.painter(),
                    close.center(),
                    4.5,
                    lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover),
                );
                theme::focus_ring(ui, &response);
                response.clicked()
            })
            .inner;
        if dismiss {
            self.banner = None;
            ctx.request_repaint();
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

        let duration = if self.persisted.settings.reduce_motion {
            0.0
        } else {
            theme::MOTION_TIME
        };
        if (ctx.style().animation_time - duration).abs() > f32::EPSILON {
            ctx.style_mut(|style| style.animation_time = duration);
        }

        let settings = &self.persisted.settings;
        let mut target_base = self.surface_base();
        if self.screen == Screen::Dashboard
            && settings.background_style == relay_core::BackgroundStyle::PureObsidian
        {
            target_base = theme::flat_surface(
                target_base,
                self.accent(),
                settings.background_effects.flat_fill,
            );
        }
        let bg_base = theme::smooth_color(ctx, egui::Id::new("app_surface_base"), target_base, 0.22);
        let surface = egui::Frame::new().fill(bg_base);

        egui::TopBottomPanel::top("top_header")
            .frame(surface)
            .show_separator_line(false)
            .show(ctx, |ui| {
                self.render_top_header(ui);
            });

        let setup = !self.persisted.has_any_account()
            && matches!(self.connection, ConnectionState::Disconnected)
            && !self.finding_fastest;
        let screen = self.screen;
        if screen == Screen::Dashboard && !setup {
            egui::TopBottomPanel::bottom("dashboard_dock")
                .frame(surface)
                .show_separator_line(false)
                .show(ctx, |ui| {
                    dashboard::render_dashboard_dock(self, ui);
                });
        }

        egui::CentralPanel::default()
            .frame(surface)
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                ui.push_id(screen as u8, |ui| match screen {
                    Screen::Dashboard if setup => accounts::render_setup(self, ui, bg_base),
                    Screen::Dashboard => dashboard::render_dashboard_hero(self, ui, bg_base),
                    Screen::Locations if !self.persisted.has_any_account() => {
                        accounts::render_setup(self, ui, bg_base)
                    }
                    Screen::Locations => locations::render_locations(self, ui),
                    Screen::Accounts => accounts::render_accounts(self, ui),
                    Screen::SplitTunnel => split_tunnel::render_split_tunnel(self, ui),
                    Screen::Settings => settings::render_settings(self, ui),
                });
                self.render_banner(ui, bounds);
            });

        #[cfg(any(target_os = "linux", target_os = "windows"))]
        if self.persisted.settings.hide_title_bar {
            resize_borderless_window(ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_state();
        self.bridge.shutdown(Duration::from_secs(2));
    }
}

// macOS keeps native resize edges on resizable borderless windows.
#[cfg(any(target_os = "linux", target_os = "windows"))]
fn resize_borderless_window(ctx: &egui::Context) {
    use egui::{viewport::ResizeDirection as D, CursorIcon as C};

    let Some((pos, screen, pressed)) = ctx.input(|i| {
        let view = i.viewport();
        if view.maximized == Some(true) || view.fullscreen == Some(true) {
            return None;
        }
        Some((i.pointer.hover_pos()?, i.screen_rect(), i.pointer.primary_pressed()))
    }) else {
        return;
    };
    let edge = |v: f32, min: f32, max: f32| {
        if v < min + 5.0 { -1 } else if v > max - 5.0 { 1 } else { 0 }
    };
    let (direction, cursor) = match (edge(pos.x, screen.left(), screen.right()), edge(pos.y, screen.top(), screen.bottom())) {
        (-1, -1) => (D::NorthWest, C::ResizeNwSe),
        (1, -1) => (D::NorthEast, C::ResizeNeSw),
        (-1, 1) => (D::SouthWest, C::ResizeNeSw),
        (1, 1) => (D::SouthEast, C::ResizeNwSe),
        (-1, 0) => (D::West, C::ResizeHorizontal),
        (1, 0) => (D::East, C::ResizeHorizontal),
        (0, -1) => (D::North, C::ResizeVertical),
        (0, 1) => (D::South, C::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if pressed {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
    }
}

fn render_top_nav_tabs(
    ui: &mut Ui,
    bar: Rect,
    current: Screen,
    split_on: bool,
    accent: Color32,
) -> Option<Screen> {
    let items = [
        (Screen::Dashboard, "VPN"),
        (Screen::Locations, "Servers"),
        (Screen::SplitTunnel, "Split"),
        (Screen::Settings, "Settings"),
    ];
    // Reserve room for the split indicator even when it is off.
    let edges = [0.0, 0.20, 0.48, 0.71, 1.0];
    let mut clicked = None;
    for (i, (screen, label)) in items.into_iter().enumerate() {
        let rect = Rect::from_min_max(
            Pos2::new(bar.left() + bar.width() * edges[i], bar.top()),
            Pos2::new(bar.left() + bar.width() * edges[i + 1], bar.bottom()),
        );
        let resp = ui.interact(rect, ui.id().with(("nav", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            clicked = Some(screen);
        }
        let active = current == screen || (current == Screen::Accounts && screen == Screen::Settings);
        let hover = ui.ctx().animate_bool(resp.id, resp.hovered());
        let (fill, stroke) = if active {
            (
                lerp_color(BG_CARD_ALT, accent, 0.13),
                Stroke::new(1.0_f32, theme::with_alpha(accent, 92)),
            )
        } else {
            (theme::with_alpha(BG_CARD_ALT, (hover * 220.0) as u8), Stroke::NONE)
        };
        ui.painter().rect(
            rect.shrink(1.0),
            CornerRadius::same(9),
            fill,
            stroke,
            StrokeKind::Inside,
        );
        let dot = split_on && screen == Screen::SplitTunnel;
        let center = rect.center() - Vec2::new(if dot { 4.0 } else { 0.0 }, 0.0);
        let color = if active { TEXT_PRIMARY } else { lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover) };
        ui.painter().text(center, Align2::CENTER_CENTER, label, FontId::proportional(12.5), color);
        if dot {
            ui.painter().circle_filled(center + Vec2::new(18.0, 0.0), 2.5, accent);
        }
        theme::focus_ring(ui, &resp);
    }
    clicked
}
