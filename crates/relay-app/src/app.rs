use crate::desktop_apps::{scan_installed_apps, spawn_user_app, InstalledApp};
use crate::theme::{
    self, apply_obsidian_theme, lerp_color, paint_close_icon, paint_gear_icon, paint_shield_icon,
    paint_split_icon, ACCENT_SECURED, ACCENT_SECURED_BG, ACCENT_UNSECURED, ACCENT_UNSECURED_BG,
    BG_BASE, BG_CARD_ALT, BG_HEADER, BG_HOVER, BORDER_STRONG, BORDER_SUBTLE, MULLVAD_FG, PIA_FG,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::views::{accounts, dashboard, locations, settings, split_tunnel};
use crate::worker::{BackendBridge, WorkerCmd, WorkerEvent};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use relay_core::{
    ExcludedApp, MullvadAccountState, MullvadDevice, MullvadPendingDeviceLimit, PersistedState,
    Provider, ProviderFilter, Relay, ServerCatalog, StateStore, TunnelConfig,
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
    pub expanded_countries: HashSet<String>,
    pub expanded_cities: HashSet<String>,
    /// Tracks nodes explicitly collapsed BY THE USER while searching, so search results can be minimized!
    pub search_collapsed_countries: HashSet<String>,
    pub search_collapsed_cities: HashSet<String>,

    // Split Tunneling screen state
    pub installed_apps: Vec<InstalledApp>,
    pub split_search_query: String,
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

    // Settings / diagnostics
    pub exported_conf: Option<(String, String)>,
    pub logs: Vec<String>,
    pub show_logs: bool,

    // Banner notification: (text, is_error, created_at)
    pub banner: Option<(String, bool, Instant)>,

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

        let bridge = BackendBridge::spawn(cc.egui_ctx.clone());
        bridge.send(WorkerCmd::RefreshRelays);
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
            expanded_countries: HashSet::new(),
            expanded_cities: HashSet::new(),
            search_collapsed_countries: HashSet::new(),
            search_collapsed_cities: HashSet::new(),
            installed_apps,
            split_search_query: String::new(),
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
            exported_conf: None,
            logs: Vec::new(),
            show_logs: false,
            banner: None,
            bridge,
        }
    }

    pub fn accent(&self) -> Color32 {
        theme::accent_color(self.persisted.settings.accent_theme)
    }

    pub fn navigate(&mut self, target: Screen) {
        if self.screen != target {
            if target == Screen::SplitTunnel {
                self.installed_apps = scan_installed_apps();
            }
            if target == Screen::Settings {
                self.bridge.send(WorkerCmd::CheckServiceStatus);
            }
            self.screen = target;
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
                self.set_notice(format!("Launched '{}' bypassing VPN (PID {pid})", app_entry.name));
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
        match (mv, pia) {
            (true, true) => self.provider_filter,
            (true, false) => ProviderFilter::Mullvad,
            (false, true) => ProviderFilter::Pia,
            (false, false) => ProviderFilter::All,
        }
    }

    /// Strictly returns a selected relay belonging to a CURRENTLY logged-in provider.
    pub fn selected_relay(&self) -> Option<&Relay> {
        let mv = self.persisted.is_logged_in(Provider::Mullvad);
        let pia = self.persisted.is_logged_in(Provider::Pia);
        if !mv && !pia {
            return None;
        }
        let is_allowed = |r: &Relay| match r.provider {
            Provider::Mullvad => mv,
            Provider::Pia => pia,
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

        if mv && !pia {
            self.provider_filter = ProviderFilter::Mullvad;
        } else if !mv && pia {
            self.provider_filter = ProviderFilter::Pia;
        } else if !mv && !pia {
            self.provider_filter = ProviderFilter::All;
            self.persisted.selected_relay_id = None;
            return;
        }

        let valid = self
            .persisted
            .selected_relay_id
            .as_deref()
            .and_then(|id| self.catalog.find_by_id(id))
            .map(|r| self.persisted.is_logged_in(r.provider))
            .unwrap_or(false);

        if !valid {
            if let Some(pick) = ServerCatalog::pick_relay(&self.catalog.relays, mv, pia) {
                self.persisted.selected_relay_id = Some(pick.id);
                self.save_state();
            } else {
                self.persisted.selected_relay_id = None;
            }
        }
    }

    pub fn active_or_selected_relay_id(&self) -> Option<String> {
        match &self.connection {
            ConnectionState::Connected { relay, .. } | ConnectionState::Connecting { relay, .. } => {
                Some(relay.id.clone())
            }
            ConnectionState::Disconnected => self.selected_relay().map(|r| r.id.clone()),
        }
    }

    pub fn refresh_relays(&mut self) {
        self.relays_loading = true;
        self.bridge.send(WorkerCmd::RefreshRelays);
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
        self.bridge.send(WorkerCmd::RotateMullvadKey { account: acc });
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
            settings: self.persisted.settings.clone(),
        });
    }

    pub fn disconnect(&mut self) {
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
                    if self.persisted.is_logged_in(Provider::Pia) {
                        self.provider_filter = ProviderFilter::All;
                    }
                    self.ensure_valid_selection();
                    self.save_state();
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
                    if self.persisted.is_logged_in(Provider::Mullvad) {
                        self.provider_filter = ProviderFilter::All;
                    }
                    self.ensure_valid_selection();
                    self.save_state();
                    self.set_notice(format!("PIA signed in as {user}"));
                }

                WorkerEvent::PiaAccountUpdated(acc) => {
                    self.persisted.update_pia_by_username(acc);
                    self.save_state();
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
                    ui.allocate_exact_size(Vec2::new(100.0, 32.0), Sense::click());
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

                    // Provider status dots
                    let mv_on = self.persisted.is_logged_in(Provider::Mullvad);
                    let pia_on = self.persisted.is_logged_in(Provider::Pia);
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
                }
                if brand_resp.clicked() {
                    self.navigate(Screen::Dashboard);
                }

                // Right-aligned header actions: [Accounts] [Split Tunnel] [Settings]
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    let settings_active = self.screen == Screen::Settings;
                    if header_icon_button(ui, settings_active, accent_col, false, |p, c, fg| {
                        paint_gear_icon(p, c, 6.2, fg);
                    })
                    .on_hover_text("Settings & Appearance")
                    .clicked()
                    {
                        self.navigate(if settings_active {
                            Screen::Dashboard
                        } else {
                            Screen::Settings
                        });
                    }

                    let split_active = self.screen == Screen::SplitTunnel;
                    let split_enabled = self.persisted.settings.split_tunnel_enabled;
                    if header_icon_button(
                        ui,
                        split_active,
                        accent_col,
                        split_enabled,
                        |p, c, fg| {
                            paint_split_icon(p, c, 5.8, fg);
                        },
                    )
                    .on_hover_text(if split_enabled {
                        "Split Tunneling (Active)"
                    } else {
                        "Split Tunneling"
                    })
                    .clicked()
                    {
                        self.navigate(if split_active {
                            Screen::Dashboard
                        } else {
                            Screen::SplitTunnel
                        });
                    }

                    let accounts_active = self.screen == Screen::Accounts;
                    let total_acc = self.persisted.total_account_count();
                    let acc_label = if total_acc == 0 {
                        "Accounts".to_string()
                    } else {
                        format!("Accounts ({total_acc})")
                    };
                    if header_pill_button(ui, &acc_label, accounts_active).clicked() {
                        self.navigate(if accounts_active {
                            Screen::Dashboard
                        } else {
                            Screen::Accounts
                        });
                    }
                });
            });
        });
    }

    fn render_banner(&mut self, ctx: &egui::Context) {
        let Some((msg, is_error, _)) = self.banner.clone() else {
            return;
        };

        let (bg, fg, border) = if is_error {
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

        let mut dismiss = false;
        egui::TopBottomPanel::top("notification_banner")
            .frame(
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, border))
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| {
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
                        let hover_t = ui
                            .ctx()
                            .animate_bool_with_time(c_resp.id, c_resp.hovered(), 0.12);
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
            });

        if dismiss {
            self.banner = None;
        }
    }
}

impl eframe::App for RelayApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_worker_events();

        let in_transition = self.screen_changed_at.elapsed() < Duration::from_millis(220);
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

        // Top Header Panel
        egui::TopBottomPanel::top("top_header")
            .frame(egui::Frame::new().fill(BG_HEADER))
            .show_separator_line(false)
            .show(ctx, |ui| {
                self.render_top_header(ui);
            });

        self.render_banner(ctx);

        if self.screen == Screen::Dashboard {
            egui::TopBottomPanel::bottom("dashboard_dock")
                .frame(egui::Frame::new().fill(BG_BASE))
                .show_separator_line(false)
                .show(ctx, |ui| {
                    dashboard::render_dashboard_dock(self, ui);
                });
        }

        let transition_t = (self.screen_changed_at.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - transition_t).powi(3);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_BASE))
            .show(ctx, |ui| {
                ui.multiply_opacity(0.35 + 0.65 * ease);
                match self.screen {
                    Screen::Dashboard => dashboard::render_dashboard_hero(self, ui),
                    Screen::Locations => locations::render_locations(self, ui),
                    Screen::Accounts => accounts::render_accounts(self, ui),
                    Screen::SplitTunnel => split_tunnel::render_split_tunnel(self, ui),
                    Screen::Settings => settings::render_settings(self, ui),
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_state();
        self.bridge.send(WorkerCmd::Shutdown);
        std::thread::sleep(Duration::from_millis(220));
    }
}

fn header_icon_button(
    ui: &mut Ui,
    active: bool,
    accent: Color32,
    indicator_dot: bool,
    paint_icon: impl FnOnce(&egui::Painter, Pos2, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover_t = theme::ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.14),
        );
        let active_t = theme::ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), active, 0.16),
        );
        let down = resp.is_pointer_button_down_on();
        let press_t = theme::ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.14 },
        ));

        let base_bg = lerp_color(BG_CARD_ALT, Color32::from_rgb(32, 38, 54), active_t);
        let bg = lerp_color(base_bg, BG_HOVER, hover_t * (1.0 - active_t * 0.5));
        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, active_t.max(hover_t));
        let fg = if indicator_dot {
            lerp_color(accent, TEXT_PRIMARY, hover_t * 0.3)
        } else {
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, active_t.max(hover_t))
        };

        let draw_rect =
            egui::Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.04 * press_t));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        paint_icon(ui.painter(), draw_rect.center(), fg);

        if indicator_dot {
            ui.painter().circle_filled(
                Pos2::new(draw_rect.right() - 5.0, draw_rect.top() + 5.0),
                2.3,
                accent,
            );
        }
    }
    resp
}

fn header_pill_button(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let font = FontId::new(11.5, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY);
    let w = (galley.size().x + 20.0).max(70.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());

    if ui.is_rect_visible(rect) {
        let hover_t = theme::ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.14),
        );
        let active_t = theme::ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), active, 0.16),
        );
        let down = resp.is_pointer_button_down_on();
        let press_t = theme::ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.14 },
        ));

        let base_bg = lerp_color(BG_CARD_ALT, Color32::from_rgb(32, 38, 54), active_t);
        let bg = lerp_color(base_bg, BG_HOVER, hover_t * (1.0 - active_t * 0.5));
        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, active_t.max(hover_t));
        let fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, active_t.max(hover_t));

        let draw_rect =
            egui::Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * press_t));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter()
            .text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }
    resp
}
