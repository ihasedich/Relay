use chrono::Utc;
use relay_core::{
    fetch_public_exit_ip, probe_relays_batch, probe_relays_min_rtt, select_backup_targets,
    select_representative_targets, AppSettings, MullvadAccountState, MullvadClient, MullvadDevice,
    MullvadLoginOutcome, MullvadPendingDeviceLimit, PiaAccountState, PiaClient, ProtonAccountState,
    ProtonClient, ProtonLoginOutcome, ProtonPending2Fa, Provider, ProviderFilter, Relay,
    ServerCatalog, TunnelConfig,
};
use relay_tunnel::{
    install_service_elevated, is_daemon_available, is_service_installed, service_display_name,
    uninstall_service_elevated, TunnelController, TunnelStats,
};
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Mutex};

const MAX_AUTO_RECONNECT_ATTEMPTS: u8 = 4;
const INITIAL_HANDSHAKE_TIMEOUT_SECS: u64 = 15;
const STALE_HANDSHAKE_REKEY_SECS: u64 = 145;
const EXPIRED_HANDSHAKE_SECS: u64 = 195;
const EXPIRED_HANDSHAKE_GRACE_TICKS: u8 = 4;
const BLACKHOLE_STALL_SECS: u64 = 15;
const BLACKHOLE_TX_DELTA_BYTES: u64 = 2048;
const INACTIVE_GRACE_TICKS: u8 = 2;
const STATS_ERROR_GRACE_TICKS: u8 = 3;
const PROTON_CERT_RENEW_LEAD_SECS: i64 = 900;

#[derive(Debug, Clone)]
pub enum WorkerCmd {
    RefreshRelays {
        proton_account: Option<ProtonAccountState>,
    },
    PingCatalog {
        relays: Vec<Relay>,
        allow_mv: bool,
        allow_pia: bool,
        allow_proton: bool,
    },
    PingTargets {
        targets: Vec<(String, Ipv4Addr)>,
    },
    FindFastest {
        candidates: Vec<Relay>,
        cached_pings: HashMap<String, u32>,
        city_pings: HashMap<(Provider, String, String), u32>,
    },
    CheckServiceStatus,
    SyncExistingTunnel {
        mullvad_account: Option<MullvadAccountState>,
        pia_account: Option<PiaAccountState>,
        proton_account: Option<ProtonAccountState>,
        settings: AppSettings,
    },
    InstallService,
    UninstallService,
    LoginMullvad {
        account_number: String,
    },
    KickPendingAndLoginMullvad {
        pending: MullvadPendingDeviceLimit,
        device_id: String,
    },
    LogoutMullvad {
        account: MullvadAccountState,
    },
    RotateMullvadKey {
        account: MullvadAccountState,
    },
    ListMullvadDevices {
        account: MullvadAccountState,
    },
    DeleteMullvadDevice {
        account: MullvadAccountState,
        device_id: String,
    },
    LoginPia {
        username: String,
        password: String,
    },
    LoginProton {
        username: String,
        password: String,
    },
    SubmitProton2Fa {
        pending: ProtonPending2Fa,
        code: String,
    },
    LogoutProton {
        account: ProtonAccountState,
    },
    Connect {
        relay: Relay,
        pia_siblings: Vec<Relay>,
        mullvad_account: Option<MullvadAccountState>,
        pia_account: Option<PiaAccountState>,
        proton_account: Option<ProtonAccountState>,
        settings: AppSettings,
    },
    Disconnect,
    ApplySplitTunnel {
        enabled: bool,
        binaries: Vec<String>,
        ips: Vec<String>,
    },
    ExcludePid {
        pid: u32,
    },
    ExportConfig {
        relay: Relay,
        pia_siblings: Vec<Relay>,
        mullvad_account: Option<MullvadAccountState>,
        pia_account: Option<PiaAccountState>,
        proton_account: Option<ProtonAccountState>,
        settings: AppSettings,
    },
    Shutdown {
        done: Option<std::sync::mpsc::SyncSender<()>>,
    },
}

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    RelaysLoaded {
        catalog: ServerCatalog,
        warnings: Vec<String>,
    },
    PingsUpdated {
        results: Vec<(String, u32)>,
        done: bool,
        is_full_scan: bool,
    },
    FastestFound {
        relay: Relay,
        ping_ms: u32,
    },
    FastestFailed(String),
    ServiceStatus {
        installed: bool,
        active: bool,
        notice: Option<String>,
    },
    MullvadLoggedIn(MullvadAccountState),
    MullvadMaxDevices(MullvadPendingDeviceLimit),
    MullvadLoggedOut {
        device_id: String,
    },
    MullvadKeyRotated(MullvadAccountState),
    MullvadDevicesLoaded {
        account_device_id: String,
        devices: Vec<MullvadDevice>,
    },
    MullvadDeviceDeleted {
        account_device_id: String,
        device_id: String,
    },
    PiaLoggedIn(PiaAccountState),
    PiaAccountUpdated(PiaAccountState),
    ProtonLoggedIn(ProtonAccountState),
    ProtonNeeds2Fa(ProtonPending2Fa),
    ProtonAccountUpdated(ProtonAccountState),
    ProtonLoggedOut {
        username: String,
    },
    Connecting {
        relay: Relay,
        stage: String,
    },
    Connected {
        relay: Relay,
        config: Box<TunnelConfig>,
        stats: TunnelStats,
    },
    ExitIpResolved {
        relay_id: String,
        ip: String,
    },
    Disconnected,
    StatsUpdated {
        rx_bytes: u64,
        tx_bytes: u64,
        rx_rate_bps: f64,
        tx_rate_bps: f64,
        last_handshake_epoch_secs: u64,
    },
    ConfigExported {
        label: String,
        wg_conf: String,
    },
    Error {
        context: String,
        message: String,
    },
    Log(String),
}

pub struct BackendBridge {
    pub tx: mpsc::UnboundedSender<WorkerCmd>,
    pub rx: mpsc::UnboundedReceiver<WorkerEvent>,
    _rt: tokio::runtime::Runtime,
}

impl BackendBridge {
    pub fn spawn(egui_ctx: egui::Context) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .expect("Failed to start Tokio runtime");

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel();

        rt.spawn(worker_loop(cmd_rx, evt_tx, egui_ctx));

        Self {
            tx: cmd_tx,
            rx: evt_rx,
            _rt: rt,
        }
    }

    pub fn send(&self, cmd: WorkerCmd) {
        let _ = self.tx.send(cmd);
    }

    /// Signals the worker loop to shut down cleanly and waits up to `timeout` for completion.
    pub fn shutdown(&self, timeout: Duration) {
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
        if self.tx.send(WorkerCmd::Shutdown { done: Some(done_tx) }).is_ok() {
            let _ = done_rx.recv_timeout(timeout);
        }
    }
}

fn emit(tx: &mpsc::UnboundedSender<WorkerEvent>, ctx: &egui::Context, evt: WorkerEvent) {
    let _ = tx.send(evt);
    ctx.request_repaint();
}

fn emit_log(tx: &mpsc::UnboundedSender<WorkerEvent>, ctx: &egui::Context, msg: impl Into<String>) {
    let ts = Utc::now().format("%H:%M:%S");
    emit(tx, ctx, WorkerEvent::Log(format!("[{ts}] {}", msg.into())));
}

fn proton_account_changed(before: &ProtonAccountState, after: &ProtonAccountState) -> bool {
    before.access_token != after.access_token
        || before.refresh_token != after.refresh_token
        || before.max_tier != after.max_tier
        || before.plan_title != after.plan_title
        || before.certificate_pem != after.certificate_pem
        || before.cert_expires_at != after.cert_expires_at
        || before.x25519_private_key != after.x25519_private_key
        || before.ed25519_pubkey_pem != after.ed25519_pubkey_pem
}

fn spawn_exit_ip_lookup(
    evt_tx: mpsc::UnboundedSender<WorkerEvent>,
    ctx: egui::Context,
    connect_gen: Arc<AtomicU64>,
    my_gen: u64,
    relay_id: String,
    waits_ms: [u64; 3],
    log_result: bool,
) {
    tokio::spawn(async move {
        for wait_ms in waits_ms {
            tokio::time::sleep(Duration::from_millis(wait_ms)).await;
            if connect_gen.load(Ordering::SeqCst) != my_gen {
                return;
            }
            if let Ok(ip) = fetch_public_exit_ip().await {
                if connect_gen.load(Ordering::SeqCst) == my_gen {
                    if log_result {
                        emit_log(&evt_tx, &ctx, format!("Public exit IP resolved: {ip}"));
                    }
                    emit(&evt_tx, &ctx, WorkerEvent::ExitIpResolved { relay_id, ip });
                }
                return;
            }
        }
    });
}

fn reconnect_backoff(attempt: u8) -> Duration {
    match attempt {
        0 => Duration::ZERO,
        1 => Duration::from_secs(2),
        2 => Duration::from_secs(5),
        3 => Duration::from_secs(10),
        _ => Duration::from_secs(15),
    }
}

fn effective_relay_score(relay: &Relay, ping_ms: u32) -> u32 {
    // Penalize heavily loaded Proton servers (weight = 100 - load) so Find Fastest
    // avoids saturated endpoints that drop packets even when ICMP ping looks low.
    let load_penalty = if relay.provider == Provider::Proton {
        if relay.weight <= 10 {
            35
        } else if relay.weight <= 20 {
            20
        } else if relay.weight <= 35 {
            8
        } else {
            0
        }
    } else {
        0
    };
    ping_ms.saturating_add(load_penalty)
}

#[derive(Clone)]
struct ConnectRequest {
    relay: Relay,
    pia_siblings: Vec<Relay>,
    mullvad_account: Option<MullvadAccountState>,
    pia_account: Option<PiaAccountState>,
    proton_account: Option<ProtonAccountState>,
    settings: AppSettings,
    live_split: Option<(bool, Vec<String>, Vec<String>)>,
    port_fallback_idx: usize,
}

impl ConnectRequest {
    fn rotate_pia_node(&mut self) {
        if self.relay.provider == Provider::Pia && self.pia_siblings.len() > 1 {
            self.pia_siblings.rotate_left(1);
            self.relay = self.pia_siblings[0].clone();
        }
    }

    fn sync_selected_pia_sibling(&mut self, chosen_relay_id: &str) {
        if self.relay.provider == Provider::Pia && self.relay.id != chosen_relay_id {
            if let Some(pos) = self
                .pia_siblings
                .iter()
                .position(|s| s.id == chosen_relay_id)
            {
                self.pia_siblings.rotate_left(pos);
                self.relay = self.pia_siblings[0].clone();
            }
        }
    }

    /// When port is set to Auto (`wireguard_port == 0`) and initial handshake times out
    /// (common on hotel/school/mobile networks blocking UDP 51820), cycles to the next
    /// supported alternate UDP port (e.g. 443, 53, 500).
    fn advance_wg_port(&mut self) -> Option<u16> {
        if self.settings.wireguard_port != 0 {
            return None;
        }
        let ports = AppSettings::fallback_wg_ports(self.relay.provider);
        if ports.len() <= 1 {
            return None;
        }
        self.port_fallback_idx = (self.port_fallback_idx + 1) % ports.len();
        let next_port = ports[self.port_fallback_idx];
        self.relay.default_port = next_port;
        Some(next_port)
    }

    fn proton_cert_expires_at(&self) -> Option<i64> {
        if self.relay.provider == Provider::Proton {
            self.proton_account.as_ref().and_then(|a| a.cert_expires_at)
        } else {
            None
        }
    }
}

fn synthetic_relay_from_config(cfg: &TunnelConfig) -> Relay {
    let (city, country_name) = match cfg.relay_location.split_once(", ") {
        Some((c, country)) => (c.to_string(), country.to_string()),
        None => (cfg.relay_location.clone(), cfg.relay_location.clone()),
    };
    let ipv4_addr = match cfg.endpoint_ip {
        std::net::IpAddr::V4(v4) => v4,
        std::net::IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
    };
    Relay {
        id: cfg.relay_id.clone(),
        provider: cfg.provider,
        country_code: String::new(),
        country_name,
        city,
        hostname: cfg.relay_hostname.clone(),
        display_label: cfg.relay_hostname.clone(),
        ipv4_addr,
        ipv6_addr: None,
        default_port: cfg.endpoint_port,
        public_key: Some(cfg.peer_public_key.clone()),
        pia_region_id: None,
        pia_cn: None,
        latitude: None,
        longitude: None,
        owned: false,
        daita: false,
        port_forward: false,
        geo_located: false,
        secure_core: false,
        tor: false,
        hosting_provider: None,
        weight: 100,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TunnelHealthAction {
    Healthy,
    Reconnect {
        reason: &'static str,
        rotate_pia_node: bool,
        try_alt_port: bool,
    },
}

struct TunnelHealthTracker {
    connected_at: Instant,
    connected_epoch_secs: u64,
    last_rx_bytes: u64,
    tx_at_last_rx: u64,
    last_rx_progress_at: Instant,
    inactive_ticks: u8,
    stale_hs_ticks: u8,
    stats_error_ticks: u8,
    ever_handshaked: bool,
}

impl TunnelHealthTracker {
    fn new(stats: &TunnelStats, now: Instant, now_epoch: u64) -> Self {
        Self {
            connected_at: now,
            connected_epoch_secs: now_epoch,
            last_rx_bytes: stats.rx_bytes,
            tx_at_last_rx: stats.tx_bytes,
            last_rx_progress_at: now,
            inactive_ticks: 0,
            stale_hs_ticks: 0,
            stats_error_ticks: 0,
            ever_handshaked: false,
        }
    }

    /// Evaluates current WireGuard tunnel health.
    /// Returns `(action, newly_confirmed_handshake)`.
    fn on_stats(
        &mut self,
        stats: &TunnelStats,
        now: Instant,
        now_epoch: u64,
        proton_cert_expires_at: Option<i64>,
    ) -> (TunnelHealthAction, bool) {
        self.stats_error_ticks = 0;

        if !stats.active {
            self.inactive_ticks = self.inactive_ticks.saturating_add(1);
            if self.inactive_ticks >= INACTIVE_GRACE_TICKS {
                return (
                    TunnelHealthAction::Reconnect {
                        reason: "tunnel interface dropped",
                        rotate_pia_node: false,
                        try_alt_port: false,
                    },
                    false,
                );
            }
            return (TunnelHealthAction::Healthy, false);
        }
        self.inactive_ticks = 0;

        if stats.rx_bytes > self.last_rx_bytes {
            self.last_rx_bytes = stats.rx_bytes;
            self.tx_at_last_rx = stats.tx_bytes;
            self.last_rx_progress_at = now;
        }

        let fresh_hs = stats.last_handshake_epoch_secs > 0
            && stats.last_handshake_epoch_secs >= self.connected_epoch_secs.saturating_sub(2);
        let newly_confirmed = fresh_hs && !self.ever_handshaked;
        if fresh_hs {
            self.ever_handshaked = true;
        }

        if stats.last_handshake_epoch_secs == 0 {
            self.stale_hs_ticks = 0;
            if now.duration_since(self.connected_at)
                >= Duration::from_secs(INITIAL_HANDSHAKE_TIMEOUT_SECS)
            {
                return (
                    TunnelHealthAction::Reconnect {
                        reason: "initial WireGuard handshake timed out",
                        rotate_pia_node: true,
                        try_alt_port: true,
                    },
                    false,
                );
            }
            return (TunnelHealthAction::Healthy, false);
        }

        let hs_age = now_epoch.saturating_sub(stats.last_handshake_epoch_secs);
        if hs_age >= EXPIRED_HANDSHAKE_SECS {
            self.stale_hs_ticks = self.stale_hs_ticks.saturating_add(1);
            if self.stale_hs_ticks >= EXPIRED_HANDSHAKE_GRACE_TICKS {
                return (
                    TunnelHealthAction::Reconnect {
                        reason: "WireGuard session expired (no handshake reply)",
                        rotate_pia_node: true,
                        try_alt_port: false,
                    },
                    newly_confirmed,
                );
            }
        } else {
            self.stale_hs_ticks = 0;
        }

        if hs_age >= STALE_HANDSHAKE_REKEY_SECS
            && stats.tx_bytes.saturating_sub(self.tx_at_last_rx) >= BLACKHOLE_TX_DELTA_BYTES
            && now.duration_since(self.last_rx_progress_at)
                >= Duration::from_secs(BLACKHOLE_STALL_SECS)
        {
            return (
                TunnelHealthAction::Reconnect {
                    reason: "tunnel stalled (outgoing traffic gets no response)",
                    rotate_pia_node: true,
                    try_alt_port: false,
                },
                newly_confirmed,
            );
        }

        if let Some(exp) = proton_cert_expires_at {
            if exp <= (now_epoch as i64) + PROTON_CERT_RENEW_LEAD_SECS
                && now.duration_since(self.connected_at) >= Duration::from_secs(60)
            {
                return (
                    TunnelHealthAction::Reconnect {
                        reason: "renewing expiring Proton WireGuard certificate",
                        rotate_pia_node: false,
                        try_alt_port: false,
                    },
                    newly_confirmed,
                );
            }
        }

        (TunnelHealthAction::Healthy, newly_confirmed)
    }

    fn on_stats_error(&mut self) -> TunnelHealthAction {
        self.stats_error_ticks = self.stats_error_ticks.saturating_add(1);
        if self.stats_error_ticks >= STATS_ERROR_GRACE_TICKS {
            TunnelHealthAction::Reconnect {
                reason: "lost contact with tunnel daemon",
                rotate_pia_node: false,
                try_alt_port: false,
            }
        } else {
            TunnelHealthAction::Healthy
        }
    }
}

struct ActiveSession {
    request: ConnectRequest,
    config: Box<TunnelConfig>,
    health: TunnelHealthTracker,
    reconnect_attempts: u8,
}

impl ActiveSession {
    fn new(
        request: ConnectRequest,
        config: Box<TunnelConfig>,
        reconnect_attempts: u8,
        stats: &TunnelStats,
        now: Instant,
        now_epoch: u64,
    ) -> Self {
        Self {
            request,
            config,
            health: TunnelHealthTracker::new(stats, now, now_epoch),
            reconnect_attempts,
        }
    }
}

enum InternalConnectMsg {
    Established {
        generation: u64,
        tracker: StatsTracker,
        session: ActiveSession,
    },
    Failed {
        generation: u64,
        request: ConnectRequest,
        attempt: u8,
        error: String,
    },
    ConfigFailedKeepPrevious {
        generation: u64,
        error: String,
    },
}

struct StatsTracker {
    prev_rx: u64,
    prev_tx: u64,
    last_handshake_epoch_secs: u64,
    prev_sample: Instant,
}

impl StatsTracker {
    fn new(stats: &TunnelStats, now: Instant) -> Self {
        Self {
            prev_rx: stats.rx_bytes,
            prev_tx: stats.tx_bytes,
            last_handshake_epoch_secs: stats.last_handshake_epoch_secs,
            prev_sample: now,
        }
    }

    fn sample(&mut self, stats: &TunnelStats, now: Instant) -> WorkerEvent {
        let elapsed = now.duration_since(self.prev_sample).as_secs_f64().max(0.001);
        let rx_rate_bps = stats.rx_bytes.saturating_sub(self.prev_rx) as f64 / elapsed;
        let tx_rate_bps = stats.tx_bytes.saturating_sub(self.prev_tx) as f64 / elapsed;
        *self = Self::new(stats, now);
        WorkerEvent::StatsUpdated {
            rx_bytes: stats.rx_bytes,
            tx_bytes: stats.tx_bytes,
            rx_rate_bps,
            tx_rate_bps,
            last_handshake_epoch_secs: stats.last_handshake_epoch_secs,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_connect_task(
    mut request: ConnectRequest,
    attempt: u8,
    disconnect_first: bool,
    delay: Duration,
    reason: Option<&'static str>,
    my_gen: u64,
    pia: Arc<PiaClient>,
    proton: Arc<ProtonClient>,
    controller: Arc<Mutex<TunnelController>>,
    is_connected: Arc<AtomicBool>,
    connect_gen: Arc<AtomicU64>,
    session_tx: mpsc::UnboundedSender<InternalConnectMsg>,
    evt_tx: mpsc::UnboundedSender<WorkerEvent>,
    ctx: egui::Context,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let is_stale = || connect_gen.load(Ordering::SeqCst) != my_gen;

        if attempt > 0 {
            if let Some(why) = reason {
                emit_log(
                    &evt_tx,
                    &ctx,
                    format!(
                        "Watchdog: {why} — auto-reconnecting ({attempt}/{MAX_AUTO_RECONNECT_ATTEMPTS}) to {} ({})",
                        request.relay.location_title(),
                        request.relay.display_label
                    ),
                );
            }
            if !delay.is_zero() {
                emit(
                    &evt_tx,
                    &ctx,
                    WorkerEvent::Connecting {
                        relay: request.relay.clone(),
                        stage: format!(
                            "Reconnecting in {}s ({attempt}/{MAX_AUTO_RECONNECT_ATTEMPTS})...",
                            delay.as_secs()
                        ),
                    },
                );
                tokio::time::sleep(delay).await;
                if is_stale() {
                    return;
                }
            }
        }

        emit(
            &evt_tx,
            &ctx,
            WorkerEvent::Connecting {
                relay: request.relay.clone(),
                stage: if attempt > 0 {
                    format!("Reconnecting ({attempt}/{MAX_AUTO_RECONNECT_ATTEMPTS})...")
                } else {
                    match request.relay.provider {
                        Provider::Mullvad => "Preparing Mullvad WireGuard tunnel...".into(),
                        Provider::Pia => "Registering ephemeral PIA WireGuard key...".into(),
                        Provider::Proton => "Preparing Proton WireGuard session...".into(),
                    }
                },
            },
        );
        if attempt == 0 {
            emit_log(
                &evt_tx,
                &ctx,
                format!(
                    "Connecting to {} ({} / {})",
                    request.relay.location_title(),
                    request.relay.provider.display_name(),
                    request.relay.display_label
                ),
            );
        }

        if disconnect_first {
            // Always tear down a stalled/dead tunnel BEFORE calling PIA/Proton HTTP APIs
            // so key registration or certificate renewal never hangs on a broken route.
            let _ = controller.lock().await.disconnect().await;
            is_connected.store(false, Ordering::SeqCst);
            if is_stale() {
                return;
            }
        }

        let tunnel_cfg_res = match request.relay.provider {
            Provider::Mullvad => match &request.mullvad_account {
                Some(acc) => MullvadClient::build_tunnel_config(acc, &request.relay, &request.settings),
                None => Err(anyhow::anyhow!(
                    "Sign in to Mullvad first to connect to Mullvad servers"
                )),
            },
            Provider::Pia => match request.pia_account.clone() {
                Some(mut acc) => {
                    let candidates = if request.pia_siblings.is_empty() {
                        vec![request.relay.clone()]
                    } else {
                        request.pia_siblings.clone()
                    };
                    let was_connected = is_connected.load(Ordering::SeqCst);
                    let first_try = if was_connected {
                        // Fast single-node probe when switching tunnels (4s instead of 24s)
                        pia.prepare_tunnel_config_with_limit(&mut acc, &candidates, &request.settings, 1)
                            .await
                    } else {
                        pia.prepare_tunnel_config(&mut acc, &candidates, &request.settings)
                            .await
                    };
                    if is_stale() {
                        return;
                    }
                    let final_res = match first_try {
                        Ok(cfg) => Ok(cfg),
                        Err(e) if was_connected => {
                            // PIA :1337/addKey frequently drops requests routed from another VPN exit IP.
                            // Clear the old tunnel cleanly and retry over the direct connection.
                            emit_log(
                                &evt_tx,
                                &ctx,
                                format!("Retrying PIA key registration after clearing previous tunnel ({e})"),
                            );
                            emit(
                                &evt_tx,
                                &ctx,
                                WorkerEvent::Connecting {
                                    relay: request.relay.clone(),
                                    stage: "Refreshing route & retrying PIA gateway...".into(),
                                },
                            );
                            let _ = controller.lock().await.disconnect().await;
                            is_connected.store(false, Ordering::SeqCst);
                            if is_stale() {
                                return;
                            }
                            pia.prepare_tunnel_config(&mut acc, &candidates, &request.settings)
                                .await
                        }
                        Err(e) => Err(e),
                    };
                    if is_stale() {
                        return;
                    }
                    request.pia_account = Some(acc.clone());
                    emit(&evt_tx, &ctx, WorkerEvent::PiaAccountUpdated(acc));
                    final_res
                }
                None => Err(anyhow::anyhow!(
                    "Sign in to PIA first to connect to PIA servers"
                )),
            },
            Provider::Proton => match request.proton_account.clone() {
                Some(orig_acc) => {
                    let mut acc = orig_acc.clone();
                    let was_connected = is_connected.load(Ordering::SeqCst);
                    let first_try = proton
                        .prepare_tunnel_config(&mut acc, &request.relay, &request.settings)
                        .await;
                    if proton_account_changed(&orig_acc, &acc) {
                        request.proton_account = Some(acc.clone());
                        emit(&evt_tx, &ctx, WorkerEvent::ProtonAccountUpdated(acc.clone()));
                    }
                    if is_stale() {
                        return;
                    }
                    let final_res = match first_try {
                        Ok((cfg, _)) => Ok(cfg),
                        Err(e) if was_connected => {
                            emit_log(
                                &evt_tx,
                                &ctx,
                                format!("Retrying Proton session after clearing previous tunnel ({e})"),
                            );
                            emit(
                                &evt_tx,
                                &ctx,
                                WorkerEvent::Connecting {
                                    relay: request.relay.clone(),
                                    stage: "Refreshing route & retrying Proton API...".into(),
                                },
                            );
                            let _ = controller.lock().await.disconnect().await;
                            is_connected.store(false, Ordering::SeqCst);
                            if is_stale() {
                                return;
                            }
                            let before_retry = acc.clone();
                            let retry = proton
                                .prepare_tunnel_config(&mut acc, &request.relay, &request.settings)
                                .await;
                            if proton_account_changed(&before_retry, &acc) {
                                request.proton_account = Some(acc.clone());
                                emit(&evt_tx, &ctx, WorkerEvent::ProtonAccountUpdated(acc.clone()));
                            }
                            retry.map(|(cfg, _)| cfg)
                        }
                        Err(e) => Err(e),
                    };
                    if is_stale() {
                        return;
                    }
                    final_res
                }
                None => Err(anyhow::anyhow!(
                    "Sign in to Proton VPN first to connect to Proton servers"
                )),
            },
        };

        if is_stale() {
            return;
        }

        match tunnel_cfg_res {
            Ok(mut cfg) => {
                request.sync_selected_pia_sibling(&cfg.relay_id);

                if let Some((enabled, binaries, ips)) = &request.live_split {
                    cfg.split_tunnel_enabled = *enabled;
                    cfg.split_tunnel_binaries = binaries.clone();
                    cfg.split_tunnel_ips = ips.clone();
                }

                let using_daemon = controller.lock().await.is_using_daemon();
                if is_stale() {
                    return;
                }
                emit(
                    &evt_tx,
                    &ctx,
                    WorkerEvent::Connecting {
                        relay: request.relay.clone(),
                        stage: if using_daemon {
                            "Configuring WireGuard via background daemon...".into()
                        } else {
                            "Configuring WireGuard & routes...".into()
                        },
                    },
                );

                let mut ctrl = controller.lock().await;
                if is_stale() {
                    return;
                }
                let connect_res = ctrl.connect(cfg.clone()).await;
                drop(ctrl);

                if is_stale() {
                    // User cancelled right while the daemon was finishing setup — clean up!
                    let _ = controller.lock().await.disconnect().await;
                    is_connected.store(false, Ordering::SeqCst);
                    return;
                }

                match connect_res {
                    Ok(stats) => {
                        is_connected.store(true, Ordering::SeqCst);
                        let relay = request.relay.clone();
                        let relay_id = relay.id.clone();
                        emit_log(
                            &evt_tx,
                            &ctx,
                            format!(
                                "Connected via {} -> {}:{} (tunnel {}, MTU {})",
                                cfg.provider.display_name(),
                                cfg.endpoint_ip,
                                cfg.endpoint_port,
                                cfg.address_v4,
                                cfg.mtu
                            ),
                        );
                        let now = Instant::now();
                        let now_epoch = Utc::now().timestamp().max(0) as u64;
                        let tracker = StatsTracker::new(&stats, now);
                        let cfg_box = Box::new(cfg);
                        let session = ActiveSession::new(
                            request,
                            cfg_box.clone(),
                            attempt,
                            &stats,
                            now,
                            now_epoch,
                        );
                        emit(
                            &evt_tx,
                            &ctx,
                            WorkerEvent::Connected {
                                relay,
                                config: cfg_box,
                                stats,
                            },
                        );
                        let _ = session_tx.send(InternalConnectMsg::Established {
                            generation: my_gen,
                            tracker,
                            session,
                        });

                        spawn_exit_ip_lookup(
                            evt_tx.clone(),
                            ctx.clone(),
                            Arc::clone(&connect_gen),
                            my_gen,
                            relay_id,
                            [450, 1800, 3500],
                            true,
                        );
                    }
                    Err(e) => {
                        is_connected.store(false, Ordering::SeqCst);
                        let msg = format!("{e:#}");
                        emit_log(&evt_tx, &ctx, format!("Tunnel setup failed: {msg}"));
                        if attempt > 0
                            && request.settings.auto_reconnect
                            && attempt < MAX_AUTO_RECONNECT_ATTEMPTS
                        {
                            let _ = session_tx.send(InternalConnectMsg::Failed {
                                generation: my_gen,
                                request,
                                attempt,
                                error: msg,
                            });
                        } else {
                            emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                            emit(
                                &evt_tx,
                                &ctx,
                                WorkerEvent::Error {
                                    context: "Connection Failed".into(),
                                    message: msg,
                                },
                            );
                        }
                    }
                }
            }
            Err(e) => {
                let msg = format!("{e:#}");
                emit_log(&evt_tx, &ctx, format!("Key/config error: {msg}"));
                if attempt > 0
                    && request.settings.auto_reconnect
                    && attempt < MAX_AUTO_RECONNECT_ATTEMPTS
                {
                    let _ = session_tx.send(InternalConnectMsg::Failed {
                        generation: my_gen,
                        request,
                        attempt,
                        error: msg,
                    });
                } else if is_connected.load(Ordering::SeqCst) {
                    let _ = session_tx.send(InternalConnectMsg::ConfigFailedKeepPrevious {
                        generation: my_gen,
                        error: msg,
                    });
                } else {
                    emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                    emit(
                        &evt_tx,
                        &ctx,
                        WorkerEvent::Error {
                            context: "Connection Failed".into(),
                            message: msg,
                        },
                    );
                }
            }
        }
    })
}

async fn worker_loop(
    mut cmd_rx: mpsc::UnboundedReceiver<WorkerCmd>,
    evt_tx: mpsc::UnboundedSender<WorkerEvent>,
    ctx: egui::Context,
) {
    let mullvad = match MullvadClient::new() {
        Ok(c) => Arc::new(c),
        Err(e) => {
            emit(
                &evt_tx,
                &ctx,
                WorkerEvent::Error {
                    context: "Init".into(),
                    message: format!("Failed to init Mullvad HTTP client: {e:#}"),
                },
            );
            return;
        }
    };
    let pia = match PiaClient::new() {
        Ok(c) => Arc::new(c),
        Err(e) => {
            emit(
                &evt_tx,
                &ctx,
                WorkerEvent::Error {
                    context: "Init".into(),
                    message: format!("Failed to init PIA HTTP client: {e:#}"),
                },
            );
            return;
        }
    };
    let proton_client = match ProtonClient::new() {
        Ok(c) => Arc::new(c),
        Err(e) => {
            emit(
                &evt_tx,
                &ctx,
                WorkerEvent::Error {
                    context: "Init".into(),
                    message: format!("Failed to init Proton HTTP client: {e:#}"),
                },
            );
            return;
        }
    };

    let controller = Arc::new(Mutex::new(TunnelController::new()));
    let is_connected = Arc::new(AtomicBool::new(false));
    let connect_gen = Arc::new(AtomicU64::new(0));
    let ping_gen = Arc::new(AtomicU64::new(0));
    let fastest_gen = Arc::new(AtomicU64::new(0));
    // Updating an atomic in the connect task cannot wake a disabled select! branch.
    // Send session state to the worker so it starts the watchdog/stats timer immediately.
    let (session_tx, mut session_rx) = mpsc::unbounded_channel::<InternalConnectMsg>();
    let mut stats_tracker: Option<StatsTracker> = None;
    let mut active_session: Option<ActiveSession> = None;
    let mut previous_session: Option<(ActiveSession, StatsTracker)> = None;
    let mut active_connect_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut active_ping_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut active_fastest_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut stats_interval = tokio::time::interval(Duration::from_secs(1));
    stats_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    WorkerCmd::CheckServiceStatus => {
                        let installed = is_service_installed();
                        let active = is_daemon_available();
                        emit(&evt_tx, &ctx, WorkerEvent::ServiceStatus {
                            installed,
                            active,
                            notice: None,
                        });
                    }

                    WorkerCmd::SyncExistingTunnel {
                        mullvad_account,
                        pia_account,
                        proton_account,
                        settings,
                    } => {
                        if !is_connected.load(Ordering::SeqCst) && is_daemon_available() {
                            if let Ok(Some((cfg, stats))) = controller.lock().await.status().await {
                                let my_gen = connect_gen.fetch_add(1, Ordering::SeqCst) + 1;
                                is_connected.store(true, Ordering::SeqCst);
                                let relay = synthetic_relay_from_config(&cfg);
                                let relay_id = relay.id.clone();
                                let now = Instant::now();
                                let now_epoch = Utc::now().timestamp().max(0) as u64;
                                emit_log(
                                    &evt_tx,
                                    &ctx,
                                    format!(
                                        "Reattached to active daemon tunnel: {} ({} -> {}:{})",
                                        cfg.relay_location,
                                        cfg.provider.display_name(),
                                        cfg.endpoint_ip,
                                        cfg.endpoint_port
                                    ),
                                );
                                stats_tracker = Some(StatsTracker::new(&stats, now));
                                let request = ConnectRequest {
                                    relay: relay.clone(),
                                    pia_siblings: Vec::new(),
                                    mullvad_account,
                                    pia_account,
                                    proton_account,
                                    settings,
                                    live_split: None,
                                    port_fallback_idx: 0,
                                };
                                let cfg_box = Box::new(cfg);
                                active_session = Some(ActiveSession::new(
                                    request,
                                    cfg_box.clone(),
                                    0,
                                    &stats,
                                    now,
                                    now_epoch,
                                ));
                                previous_session = None;
                                stats_interval.reset();
                                emit(
                                    &evt_tx,
                                    &ctx,
                                    WorkerEvent::Connected {
                                        relay,
                                        config: cfg_box,
                                        stats,
                                    },
                                );

                                spawn_exit_ip_lookup(
                                    evt_tx.clone(),
                                    ctx.clone(),
                                    Arc::clone(&connect_gen),
                                    my_gen,
                                    relay_id,
                                    [250, 1500, 3500],
                                    false,
                                );
                            }
                        }
                    }

                    WorkerCmd::InstallService => {
                        let svc_name = service_display_name();
                        emit_log(&evt_tx, &ctx, format!("Installing {svc_name} background daemon..."));
                        match install_service_elevated().await {
                            Ok(()) => {
                                for _ in 0..25 {
                                    if is_daemon_available() {
                                        break;
                                    }
                                    tokio::time::sleep(Duration::from_millis(120)).await;
                                }
                                controller.lock().await.reset_transport().await;
                                let installed = is_service_installed();
                                let active = is_daemon_available();
                                if active {
                                    emit_log(&evt_tx, &ctx, format!("{svc_name} installed & running — no more password prompts!"));
                                    emit(&evt_tx, &ctx, WorkerEvent::ServiceStatus {
                                        installed,
                                        active,
                                        notice: Some("Background service installed! No more password prompts on launch.".into()),
                                    });
                                } else {
                                    emit_log(&evt_tx, &ctx, format!("{svc_name} installed, but daemon socket is not reachable"));
                                    emit(&evt_tx, &ctx, WorkerEvent::ServiceStatus {
                                        installed,
                                        active,
                                        notice: None,
                                    });
                                    emit(&evt_tx, &ctx, WorkerEvent::Error {
                                        context: "Background Service".into(),
                                        message: format!("{svc_name} failed to start or its socket is unreachable."),
                                    });
                                }
                            }
                            Err(e) => {
                                emit_log(&evt_tx, &ctx, format!("Service install failed: {e:#}"));
                                emit(&evt_tx, &ctx, WorkerEvent::ServiceStatus {
                                    installed: is_service_installed(),
                                    active: is_daemon_available(),
                                    notice: None,
                                });
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Background Service".into(),
                                    message: format!("{e:#}"),
                                });
                            }
                        }
                    }

                    WorkerCmd::UninstallService => {
                        let svc_name = service_display_name();
                        emit_log(&evt_tx, &ctx, format!("Uninstalling {svc_name}..."));
                        match uninstall_service_elevated().await {
                            Ok(()) => {
                                controller.lock().await.reset_transport().await;
                                emit_log(&evt_tx, &ctx, "Background service removed");
                                emit(&evt_tx, &ctx, WorkerEvent::ServiceStatus {
                                    installed: is_service_installed(),
                                    active: is_daemon_available(),
                                    notice: Some("Background service uninstalled".into()),
                                });
                            }
                            Err(e) => {
                                emit(&evt_tx, &ctx, WorkerEvent::ServiceStatus {
                                    installed: is_service_installed(),
                                    active: is_daemon_available(),
                                    notice: None,
                                });
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Background Service".into(),
                                    message: format!("{e:#}"),
                                });
                            }
                        }
                    }

                    WorkerCmd::RefreshRelays { proton_account } => {
                        if proton_account.is_some() {
                            emit_log(&evt_tx, &ctx, "Fetching Mullvad, PIA, and Proton server lists...");
                        } else {
                            emit_log(&evt_tx, &ctx, "Fetching Mullvad and PIA server lists...");
                        }
                        let (mv_res, pia_res, proton_res) = tokio::join!(
                            mullvad.fetch_relays(),
                            pia.fetch_relays(),
                            async {
                                if let Some(orig_acc) = proton_account {
                                    let mut acc = orig_acc.clone();
                                    let res = proton_client.fetch_relays(&mut acc).await;
                                    let updated = proton_account_changed(&orig_acc, &acc)
                                        .then_some(acc);
                                    Some((res, updated))
                                } else {
                                    None
                                }
                            }
                        );
                        let mut warnings = Vec::new();
                        let mv_relays = match mv_res {
                            Ok(r) => {
                                emit_log(&evt_tx, &ctx, format!("Loaded {} Mullvad WireGuard relays", r.len()));
                                r
                            }
                            Err(e) => {
                                let w = format!("Mullvad relays: {e:#}");
                                emit_log(&evt_tx, &ctx, &w);
                                warnings.push(w);
                                Vec::new()
                            }
                        };
                        let pia_relays = match pia_res {
                            Ok(r) => {
                                emit_log(&evt_tx, &ctx, format!("Loaded {} PIA WireGuard servers", r.len()));
                                r
                            }
                            Err(e) => {
                                let w = format!("PIA relays: {e:#}");
                                emit_log(&evt_tx, &ctx, &w);
                                warnings.push(w);
                                Vec::new()
                            }
                        };
                        let proton_relays = match proton_res {
                            Some((res, updated)) => {
                                if let Some(acc) = updated {
                                    emit(&evt_tx, &ctx, WorkerEvent::ProtonAccountUpdated(acc));
                                }
                                match res {
                                    Ok((r, _)) => {
                                        emit_log(&evt_tx, &ctx, format!("Loaded {} Proton VPN WireGuard servers", r.len()));
                                        r
                                    }
                                    Err(e) => {
                                        let w = format!("Proton relays: {e:#}");
                                        emit_log(&evt_tx, &ctx, &w);
                                        warnings.push(w);
                                        Vec::new()
                                    }
                                }
                            }
                            None => Vec::new(),
                        };
                        let catalog = ServerCatalog::merge(mv_relays, pia_relays, proton_relays);
                        emit(&evt_tx, &ctx, WorkerEvent::RelaysLoaded { catalog, warnings });
                    }

                    WorkerCmd::PingCatalog {
                        relays,
                        allow_mv,
                        allow_pia,
                        allow_proton,
                    } => {
                        if let Some(prev) = active_ping_task.take() {
                            prev.abort();
                        }
                        let my_gen = ping_gen.fetch_add(1, Ordering::SeqCst) + 1;
                        let ping_gen = Arc::clone(&ping_gen);
                        let evt_tx = evt_tx.clone();
                        let ctx = ctx.clone();

                        active_ping_task = Some(tokio::spawn(async move {
                            let targets = select_representative_targets(
                                &relays,
                                allow_mv,
                                allow_pia,
                                allow_proton,
                                ProviderFilter::All,
                            );
                            if targets.is_empty() {
                                emit(
                                    &evt_tx,
                                    &ctx,
                                    WorkerEvent::PingsUpdated {
                                        results: Vec::new(),
                                        done: true,
                                        is_full_scan: true,
                                    },
                                );
                                return;
                            }
                            let first_wave_ids: HashSet<String> =
                                targets.iter().map(|(id, _)| id.clone()).collect();

                            let tx1 = evt_tx.clone();
                            let ctx1 = ctx.clone();
                            let gen1 = Arc::clone(&ping_gen);
                            let wave1 = probe_relays_batch(
                                targets,
                                Duration::from_millis(1150),
                                move |batch| {
                                    if gen1.load(Ordering::SeqCst) == my_gen {
                                        emit(
                                            &tx1,
                                            &ctx1,
                                            WorkerEvent::PingsUpdated {
                                                results: batch,
                                                done: false,
                                                is_full_scan: true,
                                            },
                                        );
                                    }
                                },
                            )
                            .await;

                            if ping_gen.load(Ordering::SeqCst) != my_gen {
                                return;
                            }

                            // Quick backup wave for any city whose first representative drops ICMP
                            let answered_ids: HashSet<String> = wave1.keys().cloned().collect();
                            let backups = select_backup_targets(
                                &relays,
                                allow_mv,
                                allow_pia,
                                allow_proton,
                                ProviderFilter::All,
                                &answered_ids,
                                &first_wave_ids,
                            );
                            if !backups.is_empty() {
                                let tx2 = evt_tx.clone();
                                let ctx2 = ctx.clone();
                                let gen2 = Arc::clone(&ping_gen);
                                let _ = probe_relays_batch(
                                    backups,
                                    Duration::from_millis(900),
                                    move |batch| {
                                        if gen2.load(Ordering::SeqCst) == my_gen {
                                            emit(
                                                &tx2,
                                                &ctx2,
                                                WorkerEvent::PingsUpdated {
                                                    results: batch,
                                                    done: false,
                                                    is_full_scan: true,
                                                },
                                            );
                                        }
                                    },
                                )
                                .await;
                            }

                            if ping_gen.load(Ordering::SeqCst) == my_gen {
                                emit(
                                    &evt_tx,
                                    &ctx,
                                    WorkerEvent::PingsUpdated {
                                        results: Vec::new(),
                                        done: true,
                                        is_full_scan: true,
                                    },
                                );
                            }
                        }));
                    }

                    WorkerCmd::PingTargets { targets } => {
                        if targets.is_empty() {
                            continue;
                        }
                        let evt_tx = evt_tx.clone();
                        let ctx = ctx.clone();
                        tokio::spawn(async move {
                            let tx1 = evt_tx.clone();
                            let ctx1 = ctx.clone();
                            let _ = probe_relays_batch(
                                targets,
                                Duration::from_millis(950),
                                move |batch| {
                                    emit(
                                        &tx1,
                                        &ctx1,
                                        WorkerEvent::PingsUpdated {
                                            results: batch,
                                            done: false,
                                            is_full_scan: false,
                                        },
                                    );
                                },
                            )
                            .await;
                            emit(
                                &evt_tx,
                                &ctx,
                                WorkerEvent::PingsUpdated {
                                    results: Vec::new(),
                                    done: true,
                                    is_full_scan: false,
                                },
                            );
                        });
                    }

                    WorkerCmd::FindFastest {
                        candidates,
                        cached_pings,
                        mut city_pings,
                    } => {
                        // Pause any background catalog scan so both probers never compete for
                        // router/VPN ICMP rate limits.
                        ping_gen.fetch_add(1, Ordering::SeqCst);
                        if let Some(prev_ping) = active_ping_task.take() {
                            prev_ping.abort();
                            emit(
                                &evt_tx,
                                &ctx,
                                WorkerEvent::PingsUpdated {
                                    results: Vec::new(),
                                    done: true,
                                    is_full_scan: true,
                                },
                            );
                        }
                        if let Some(prev) = active_fastest_task.take() {
                            prev.abort();
                        }
                        let my_gen = fastest_gen.fetch_add(1, Ordering::SeqCst) + 1;
                        let fastest_gen = Arc::clone(&fastest_gen);
                        let evt_tx = evt_tx.clone();
                        let ctx = ctx.clone();

                        active_fastest_task = Some(tokio::spawn(async move {
                            if candidates.is_empty() {
                                emit(
                                    &evt_tx,
                                    &ctx,
                                    WorkerEvent::FastestFailed(
                                        "No servers available for signed-in accounts".into(),
                                    ),
                                );
                                return;
                            }

                            // Exclude Proton Tor & Secure Core double-hop servers from Fastest Connect
                            // unless the candidate pool contains nothing else.
                            let standard_candidates: Vec<Relay> = candidates
                                .iter()
                                .filter(|r| r.is_standard_routing())
                                .cloned()
                                .collect();
                            let candidates = if standard_candidates.is_empty() {
                                candidates
                            } else {
                                standard_candidates
                            };

                            emit_log(
                                &evt_tx,
                                &ctx,
                                format!("Measuring ping across {} servers...", candidates.len()),
                            );

                            let mut known = cached_pings;

                            // Count how many candidate cities already have a measured latency
                            let mut measured_cities: HashSet<(Provider, String, String)> =
                                HashSet::new();
                            let mut total_cities: HashSet<(Provider, String, String)> =
                                HashSet::new();
                            for r in &candidates {
                                let k = (r.provider, r.country_code.clone(), r.city.clone());
                                total_cities.insert(k.clone());
                                if known.contains_key(&r.id) || city_pings.contains_key(&k) {
                                    measured_cities.insert(k);
                                }
                            }

                            // Probe any unmeasured cities so we never miss a closer region
                            let unmeasured_candidates: Vec<Relay> = candidates
                                .iter()
                                .filter(|r| {
                                    let k = (r.provider, r.country_code.clone(), r.city.clone());
                                    !measured_cities.contains(&k)
                                })
                                .cloned()
                                .collect();
                            if !unmeasured_candidates.is_empty() {
                                let reps = select_representative_targets(
                                    &unmeasured_candidates,
                                    true,
                                    true,
                                    true,
                                    ProviderFilter::All,
                                );
                                let tx1 = evt_tx.clone();
                                let ctx1 = ctx.clone();
                                let gen1 = Arc::clone(&fastest_gen);
                                let wave = probe_relays_batch(
                                    reps,
                                    Duration::from_millis(1050),
                                    move |batch| {
                                        if gen1.load(Ordering::SeqCst) == my_gen {
                                            emit(
                                                &tx1,
                                                &ctx1,
                                                WorkerEvent::PingsUpdated {
                                                    results: batch,
                                                    done: false,
                                                    is_full_scan: true,
                                                },
                                            );
                                        }
                                    },
                                )
                                .await;
                                if fastest_gen.load(Ordering::SeqCst) != my_gen {
                                    return;
                                }
                                for (id, ms) in wave {
                                    known.insert(id, ms);
                                }
                                emit(
                                    &evt_tx,
                                    &ctx,
                                    WorkerEvent::PingsUpdated {
                                        results: Vec::new(),
                                        done: true,
                                        is_full_scan: true,
                                    },
                                );
                            }

                            // Update city-level best RTT from any exact relay pings
                            for r in &candidates {
                                if let Some(&ms) = known.get(&r.id) {
                                    let k = (r.provider, r.country_code.clone(), r.city.clone());
                                    city_pings
                                        .entry(k)
                                        .and_modify(|cur| *cur = (*cur).min(ms))
                                        .or_insert(ms);
                                }
                            }

                            // Pick top 10 lowest-ping cities (up to 2 highest-weight / lowest-load
                            // relays per city, max 18 relays) for a 2-round minimum-RTT verification pass
                            let mut ranked_cities: Vec<((Provider, String, String), u32)> =
                                city_pings
                                    .iter()
                                    .filter(|(k, _)| total_cities.contains(*k))
                                    .map(|(k, &ms)| (k.clone(), ms))
                                    .collect();
                            ranked_cities.sort_by_key(|(_, ms)| *ms);
                            ranked_cities.truncate(10);

                            let mut refine_targets: Vec<(String, Ipv4Addr)> = Vec::new();
                            for (city_key, _) in &ranked_cities {
                                let mut city_relays: Vec<&Relay> = candidates
                                    .iter()
                                    .filter(|r| {
                                        r.provider == city_key.0
                                            && r.country_code == city_key.1
                                            && r.city == city_key.2
                                    })
                                    .collect();
                                city_relays.sort_by_key(|r| std::cmp::Reverse(r.weight));
                                for r in city_relays.into_iter().take(2) {
                                    refine_targets.push((r.id.clone(), r.ipv4_addr));
                                    if refine_targets.len() >= 18 {
                                        break;
                                    }
                                }
                                if refine_targets.len() >= 18 {
                                    break;
                                }
                            }

                            if !refine_targets.is_empty() {
                                let refined = probe_relays_min_rtt(
                                    refine_targets,
                                    2,
                                    Duration::from_millis(800),
                                )
                                .await;
                                if fastest_gen.load(Ordering::SeqCst) != my_gen {
                                    return;
                                }
                                if !refined.is_empty() {
                                    let batch: Vec<(String, u32)> =
                                        refined.iter().map(|(k, &v)| (k.clone(), v)).collect();
                                    emit(
                                        &evt_tx,
                                        &ctx,
                                        WorkerEvent::PingsUpdated {
                                            results: batch,
                                            done: true,
                                            is_full_scan: false,
                                        },
                                    );
                                    for (id, ms) in refined {
                                        known.insert(id, ms);
                                    }
                                }
                            }

                            // Choose the candidate relay with the lowest load-adjusted RTT
                            let best = candidates
                                .iter()
                                .filter_map(|r| {
                                    let exact = known.get(&r.id).copied();
                                    let ms = exact.or_else(|| {
                                        city_pings
                                            .get(&(
                                                r.provider,
                                                r.country_code.clone(),
                                                r.city.clone(),
                                            ))
                                            .copied()
                                    })?;
                                    let score = effective_relay_score(r, ms);
                                    Some((score, ms, exact.is_none(), std::cmp::Reverse(r.weight), r))
                                })
                                .min_by_key(|(score, ms, is_est, rev_weight, _)| {
                                    (*score, *is_est, *ms, *rev_weight)
                                });

                            if fastest_gen.load(Ordering::SeqCst) != my_gen {
                                return;
                            }

                            if let Some((_, ping_ms, _, _, relay)) = best {
                                emit_log(
                                    &evt_tx,
                                    &ctx,
                                    format!(
                                        "Fastest server: {} ({} / {}) — {} ms",
                                        relay.location_title(),
                                        relay.provider.display_name(),
                                        relay.display_label,
                                        ping_ms
                                    ),
                                );
                                emit(
                                    &evt_tx,
                                    &ctx,
                                    WorkerEvent::FastestFound {
                                        relay: relay.clone(),
                                        ping_ms,
                                    },
                                );
                            } else {
                                emit(
                                    &evt_tx,
                                    &ctx,
                                    WorkerEvent::FastestFailed(
                                        "Could not measure ping to any server — check your connection"
                                            .into(),
                                    ),
                                );
                            }
                        }));
                    }

                    WorkerCmd::LoginMullvad { account_number } => {
                        emit_log(&evt_tx, &ctx, "Authenticating with Mullvad API & registering WireGuard device...");
                        match mullvad.login(&account_number).await {
                            Ok(MullvadLoginOutcome::LoggedIn(state)) => {
                                emit_log(&evt_tx, &ctx, format!("Mullvad logged in as device '{}'", state.device_name));
                                emit(&evt_tx, &ctx, WorkerEvent::MullvadLoggedIn(state));
                            }
                            Ok(MullvadLoginOutcome::MaxDevicesReached(pending)) => {
                                emit_log(&evt_tx, &ctx, format!(
                                    "Mullvad account at device limit ({} devices) - awaiting device kick",
                                    pending.devices.len()
                                ));
                                emit(&evt_tx, &ctx, WorkerEvent::MullvadMaxDevices(pending));
                            }
                            Err(e) => {
                                emit_log(&evt_tx, &ctx, format!("Mullvad login error: {e:#}"));
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Mullvad Login".into(),
                                    message: format!("{e:#}"),
                                });
                            }
                        }
                    }

                    WorkerCmd::KickPendingAndLoginMullvad { pending, device_id } => {
                        emit_log(&evt_tx, &ctx, format!("Kicking device {device_id} and completing Mullvad login..."));
                        match mullvad.kick_and_complete_login(&pending, &device_id).await {
                            Ok(state) => {
                                emit_log(&evt_tx, &ctx, format!("Kicked old device and signed in as '{}'", state.device_name));
                                emit(&evt_tx, &ctx, WorkerEvent::MullvadLoggedIn(state));
                            }
                            Err(e) => {
                                emit_log(&evt_tx, &ctx, format!("Kick & login failed: {e:#}"));
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Mullvad Kick Device".into(),
                                    message: format!("{e:#}"),
                                });
                            }
                        }
                    }

                    WorkerCmd::LogoutMullvad { mut account } => {
                        let dev_id = account.device_id.clone();
                        emit_log(&evt_tx, &ctx, format!("Revoking Mullvad device '{}'...", account.device_name));
                        let _ = mullvad.logout(&mut account).await;
                        emit(&evt_tx, &ctx, WorkerEvent::MullvadLoggedOut { device_id: dev_id });
                    }

                    WorkerCmd::RotateMullvadKey { mut account } => {
                        emit_log(&evt_tx, &ctx, "Rotating Mullvad WireGuard keypair...");
                        match mullvad.rotate_device_key(&mut account).await {
                            Ok(_) => {
                                emit_log(&evt_tx, &ctx, "Mullvad WireGuard key rotated successfully");
                                emit(&evt_tx, &ctx, WorkerEvent::MullvadKeyRotated(account));
                            }
                            Err(e) => {
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Mullvad Key Rotation".into(),
                                    message: format!("{e:#}"),
                                });
                            }
                        }
                    }

                    WorkerCmd::ListMullvadDevices { mut account } => {
                        let account_device_id = account.device_id.clone();
                        match mullvad.ensure_token(&mut account).await {
                            Ok(token) => match mullvad.list_devices(&token).await {
                                Ok(devices) => emit(&evt_tx, &ctx, WorkerEvent::MullvadDevicesLoaded {
                                    account_device_id,
                                    devices,
                                }),
                                Err(e) => emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Mullvad Devices".into(),
                                    message: format!("{e:#}"),
                                }),
                            },
                            Err(e) => emit(&evt_tx, &ctx, WorkerEvent::Error {
                                context: "Mullvad Devices".into(),
                                message: format!("{e:#}"),
                            }),
                        }
                    }

                    WorkerCmd::DeleteMullvadDevice { mut account, device_id } => {
                        let account_device_id = account.device_id.clone();
                        match mullvad.ensure_token(&mut account).await {
                            Ok(token) => match mullvad.delete_device(&token, &device_id).await {
                                Ok(()) => {
                                    emit_log(&evt_tx, &ctx, format!("Kicked Mullvad device {device_id}"));
                                    emit(&evt_tx, &ctx, WorkerEvent::MullvadDeviceDeleted {
                                        account_device_id,
                                        device_id,
                                    });
                                }
                                Err(e) => emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Kick Device".into(),
                                    message: format!("{e:#}"),
                                }),
                            },
                            Err(e) => emit(&evt_tx, &ctx, WorkerEvent::Error {
                                context: "Kick Device".into(),
                                message: format!("{e:#}"),
                            }),
                        }
                    }

                    WorkerCmd::LoginPia { username, password } => {
                        emit_log(&evt_tx, &ctx, "Authenticating with Private Internet Access...");
                        match pia.login(&username, &password).await {
                            Ok(state) => {
                                emit_log(&evt_tx, &ctx, format!("PIA logged in as '{}'", state.username));
                                emit(&evt_tx, &ctx, WorkerEvent::PiaLoggedIn(state));
                            }
                            Err(e) => {
                                emit_log(&evt_tx, &ctx, format!("PIA login error: {e:#}"));
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "PIA Login".into(),
                                    message: format!("{e:#}"),
                                });
                            }
                        }
                    }

                    WorkerCmd::LoginProton { username, password } => {
                        emit_log(&evt_tx, &ctx, "Authenticating with Proton VPN...");
                        match proton_client.login(&username, &password).await {
                            Ok(ProtonLoginOutcome::LoggedIn(state)) => {
                                emit_log(&evt_tx, &ctx, format!("Proton VPN logged in as '{}'", state.username));
                                emit(&evt_tx, &ctx, WorkerEvent::ProtonLoggedIn(state));
                            }
                            Ok(ProtonLoginOutcome::NeedsTwoFactor(pending)) => {
                                emit_log(&evt_tx, &ctx, "Proton VPN requires 2FA verification code");
                                emit(&evt_tx, &ctx, WorkerEvent::ProtonNeeds2Fa(pending));
                            }
                            Err(e) => {
                                emit_log(&evt_tx, &ctx, format!("Proton login error: {e:#}"));
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Proton Login".into(),
                                    message: format!("{e:#}"),
                                });
                            }
                        }
                    }

                    WorkerCmd::SubmitProton2Fa { pending, code } => {
                        emit_log(&evt_tx, &ctx, "Verifying Proton VPN 2FA code...");
                        match proton_client.submit_2fa(&pending, &code).await {
                            Ok(state) => {
                                emit_log(&evt_tx, &ctx, format!("Proton VPN logged in as '{}'", state.username));
                                emit(&evt_tx, &ctx, WorkerEvent::ProtonLoggedIn(state));
                            }
                            Err(e) => {
                                emit_log(&evt_tx, &ctx, format!("Proton 2FA error: {e:#}"));
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Proton 2FA".into(),
                                    message: format!("{e:#}"),
                                });
                            }
                        }
                    }

                    WorkerCmd::LogoutProton { account } => {
                        let username = account.username.clone();
                        emit_log(&evt_tx, &ctx, format!("Signing out of Proton VPN ({username})..."));
                        let _ = proton_client.logout(&account).await;
                        emit(&evt_tx, &ctx, WorkerEvent::ProtonLoggedOut { username });
                    }

                    // Spawned as an abortable background task so Cancel / Disconnect / switching
                    // servers is INSTANT even if a gateway HTTP call is timing out!
                    WorkerCmd::Connect {
                        relay,
                        pia_siblings,
                        mullvad_account,
                        pia_account,
                        proton_account,
                        settings,
                    } => {
                        ping_gen.fetch_add(1, Ordering::SeqCst);
                        if let Some(prev_ping) = active_ping_task.take() {
                            prev_ping.abort();
                        }
                        fastest_gen.fetch_add(1, Ordering::SeqCst);
                        if let Some(prev) = active_fastest_task.take() {
                            prev.abort();
                        }
                        if let Some(prev) = active_connect_task.take() {
                            prev.abort();
                        }
                        let my_gen = connect_gen.fetch_add(1, Ordering::SeqCst) + 1;
                        if let (Some(sess), Some(tracker)) =
                            (active_session.take(), stats_tracker.take())
                        {
                            previous_session = Some((sess, tracker));
                        } else if !is_connected.load(Ordering::SeqCst) {
                            previous_session = None;
                        }

                        let request = ConnectRequest {
                            relay,
                            pia_siblings,
                            mullvad_account,
                            pia_account,
                            proton_account,
                            settings,
                            live_split: None,
                            port_fallback_idx: 0,
                        };
                        active_connect_task = Some(spawn_connect_task(
                            request,
                            0,
                            false,
                            Duration::ZERO,
                            None,
                            my_gen,
                            Arc::clone(&pia),
                            Arc::clone(&proton_client),
                            Arc::clone(&controller),
                            Arc::clone(&is_connected),
                            Arc::clone(&connect_gen),
                            session_tx.clone(),
                            evt_tx.clone(),
                            ctx.clone(),
                        ));
                    }

                    WorkerCmd::Disconnect => {
                        // Invalidate any in-flight Connect or FindFastest immediately so Cancel is 100% instant!
                        connect_gen.fetch_add(1, Ordering::SeqCst);
                        fastest_gen.fetch_add(1, Ordering::SeqCst);
                        if let Some(h) = active_fastest_task.take() {
                            h.abort();
                        }
                        let had_connect_task = if let Some(h) = active_connect_task.take() {
                            let unfinished = !h.is_finished();
                            h.abort();
                            unfinished
                        } else {
                            false
                        };

                        let was_connected = is_connected.swap(false, Ordering::SeqCst);
                        if had_connect_task && !was_connected {
                            // Snap UI back immediately when cancelling a pending handshake/addKey!
                            emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                            emit_log(&evt_tx, &ctx, "Connection cancelled");
                        } else {
                            emit_log(&evt_tx, &ctx, "Disconnecting tunnel...");
                        }

                        if was_connected || had_connect_task {
                            if let Err(e) = controller.lock().await.disconnect().await {
                                emit_log(&evt_tx, &ctx, format!("Disconnect warning: {e:#}"));
                            }
                        }

                        stats_tracker = None;
                        active_session = None;
                        previous_session = None;
                        emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                        if was_connected {
                            emit_log(&evt_tx, &ctx, "Disconnected cleanly");
                        }
                    }

                    WorkerCmd::ApplySplitTunnel { enabled, binaries, ips } => {
                        if let Some(session) = &mut active_session {
                            session.request.live_split = Some((enabled, binaries.clone(), ips.clone()));
                        }
                        if is_connected.load(Ordering::SeqCst) {
                            match controller.lock().await.update_split_tunnel(enabled, binaries, ips).await {
                                Ok(()) => emit_log(&evt_tx, &ctx, "Updated live split tunneling rules"),
                                Err(e) => emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Split Tunnel".into(),
                                    message: format!("{e:#}"),
                                }),
                            }
                        }
                    }

                    WorkerCmd::ExcludePid { pid } => {
                        if is_connected.load(Ordering::SeqCst) {
                            if let Err(e) = controller.lock().await.exclude_pid(pid).await {
                                emit_log(&evt_tx, &ctx, format!("Split exclude PID {pid} warning: {e:#}"));
                            } else {
                                emit_log(&evt_tx, &ctx, format!("Excluded launched PID {pid} from VPN"));
                            }
                        }
                    }

                    WorkerCmd::ExportConfig {
                        relay,
                        pia_siblings,
                        mullvad_account,
                        pia_account,
                        proton_account,
                        settings,
                    } => {
                        let res = match relay.provider {
                            Provider::Mullvad => match mullvad_account {
                                Some(acc) => MullvadClient::build_tunnel_config(&acc, &relay, &settings),
                                None => Err(anyhow::anyhow!("Log into Mullvad first to export a Mullvad config")),
                            },
                            Provider::Pia => match pia_account {
                                Some(mut acc) => {
                                    let candidates = if pia_siblings.is_empty() {
                                        vec![relay.clone()]
                                    } else {
                                        pia_siblings
                                    };
                                    let out = pia.prepare_tunnel_config(&mut acc, &candidates, &settings).await;
                                    emit(&evt_tx, &ctx, WorkerEvent::PiaAccountUpdated(acc));
                                    out
                                }
                                None => Err(anyhow::anyhow!("Log into PIA first to export a PIA config")),
                            },
                            Provider::Proton => match proton_account {
                                Some(orig_acc) => {
                                    let mut acc = orig_acc.clone();
                                    let out = proton_client
                                        .prepare_tunnel_config(&mut acc, &relay, &settings)
                                        .await;
                                    if proton_account_changed(&orig_acc, &acc) {
                                        emit(&evt_tx, &ctx, WorkerEvent::ProtonAccountUpdated(acc));
                                    }
                                    out.map(|(cfg, _)| cfg)
                                }
                                None => Err(anyhow::anyhow!("Log into Proton VPN first to export a Proton config")),
                            },
                        };
                        match res {
                            Ok(cfg) => emit(&evt_tx, &ctx, WorkerEvent::ConfigExported {
                                label: format!("{} - {}", cfg.provider.display_name(), cfg.relay_location),
                                wg_conf: cfg.to_wg_quick_conf(),
                            }),
                            Err(e) => emit(&evt_tx, &ctx, WorkerEvent::Error {
                                context: "Export Config".into(),
                                message: format!("{e:#}"),
                            }),
                        }
                    }

                    WorkerCmd::Shutdown { done } => {
                        connect_gen.fetch_add(1, Ordering::SeqCst);
                        ping_gen.fetch_add(1, Ordering::SeqCst);
                        fastest_gen.fetch_add(1, Ordering::SeqCst);
                        if let Some(h) = active_ping_task.take() {
                            h.abort();
                        }
                        if let Some(h) = active_fastest_task.take() {
                            h.abort();
                        }
                        if let Some(h) = active_connect_task.take() {
                            h.abort();
                        }
                        controller.lock().await.shutdown().await;
                        if let Some(tx) = done {
                            let _ = tx.try_send(());
                        }
                        break;
                    }
                }
            }

            Some(msg) = session_rx.recv() => {
                match msg {
                    InternalConnectMsg::Established { generation, tracker, session } => {
                        if generation == connect_gen.load(Ordering::SeqCst) {
                            previous_session = None;
                            stats_tracker = Some(tracker);
                            active_session = Some(session);
                            stats_interval.reset();
                        }
                    }
                    InternalConnectMsg::Failed { generation, mut request, attempt, error } => {
                        if generation == connect_gen.load(Ordering::SeqCst) {
                            previous_session = None;
                            let next_attempt = attempt + 1;
                            if request.settings.auto_reconnect && next_attempt <= MAX_AUTO_RECONNECT_ATTEMPTS {
                                request.rotate_pia_node();
                                let my_gen = connect_gen.fetch_add(1, Ordering::SeqCst) + 1;
                                if let Some(prev) = active_connect_task.take() {
                                    prev.abort();
                                }
                                active_connect_task = Some(spawn_connect_task(
                                    request,
                                    next_attempt,
                                    true,
                                    reconnect_backoff(next_attempt),
                                    None,
                                    my_gen,
                                    Arc::clone(&pia),
                                    Arc::clone(&proton_client),
                                    Arc::clone(&controller),
                                    Arc::clone(&is_connected),
                                    Arc::clone(&connect_gen),
                                    session_tx.clone(),
                                    evt_tx.clone(),
                                    ctx.clone(),
                                ));
                            } else {
                                emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                                emit(&evt_tx, &ctx, WorkerEvent::Error {
                                    context: "Reconnect Failed".into(),
                                    message: error,
                                });
                            }
                        }
                    }
                    InternalConnectMsg::ConfigFailedKeepPrevious { generation, error } => {
                        if generation == connect_gen.load(Ordering::SeqCst) {
                            if is_connected.load(Ordering::SeqCst) {
                                if let Some((prev_sess, prev_tracker)) = previous_session.take() {
                                    let relay = prev_sess.request.relay.clone();
                                    let relay_id = relay.id.clone();
                                    let config = prev_sess.config.clone();
                                    let stats = TunnelStats {
                                        interface_name: config.interface_name.clone(),
                                        active: true,
                                        rx_bytes: prev_tracker.prev_rx,
                                        tx_bytes: prev_tracker.prev_tx,
                                        last_handshake_epoch_secs: prev_tracker.last_handshake_epoch_secs,
                                    };
                                    stats_tracker = Some(prev_tracker);
                                    active_session = Some(prev_sess);
                                    stats_interval.reset();
                                    emit(
                                        &evt_tx,
                                        &ctx,
                                        WorkerEvent::Connected {
                                            relay,
                                            config,
                                            stats,
                                        },
                                    );
                                    spawn_exit_ip_lookup(
                                        evt_tx.clone(),
                                        ctx.clone(),
                                        Arc::clone(&connect_gen),
                                        generation,
                                        relay_id,
                                        [200, 1200, 3000],
                                        false,
                                    );
                                } else {
                                    is_connected.store(false, Ordering::SeqCst);
                                    emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                                }
                            } else {
                                previous_session = None;
                                emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                            }
                            emit(
                                &evt_tx,
                                &ctx,
                                WorkerEvent::Error {
                                    context: "Connection Failed".into(),
                                    message: error,
                                },
                            );
                        }
                    }
                }
            }

            _ = stats_interval.tick(), if stats_tracker.is_some() => {
                let mut health_action = TunnelHealthAction::Healthy;
                if let (Some(tracker), Some(session), Ok(mut ctrl)) = (
                    &mut stats_tracker,
                    &mut active_session,
                    controller.try_lock(),
                ) {
                    let now = Instant::now();
                    let now_epoch = Utc::now().timestamp().max(0) as u64;
                    match ctrl.stats().await {
                        Ok(stats) => {
                            if stats.active {
                                emit(&evt_tx, &ctx, tracker.sample(&stats, now));
                            }
                            let proton_cert_exp = if session.request.settings.auto_reconnect {
                                session.request.proton_cert_expires_at()
                            } else {
                                None
                            };
                            let (action, confirmed) = session.health.on_stats(
                                &stats,
                                now,
                                now_epoch,
                                proton_cert_exp,
                            );
                            if confirmed && session.reconnect_attempts > 0 {
                                session.reconnect_attempts = 0;
                                emit_log(&evt_tx, &ctx, "WireGuard handshake verified after reconnect");
                            }
                            health_action = action;
                        }
                        Err(e) => {
                            health_action = session.health.on_stats_error();
                            if matches!(health_action, TunnelHealthAction::Reconnect { .. }) {
                                emit_log(&evt_tx, &ctx, format!("Stats poll error: {e:#}"));
                            }
                        }
                    }
                }

                if let TunnelHealthAction::Reconnect {
                    reason,
                    rotate_pia_node,
                    try_alt_port,
                } = health_action
                {
                    stats_tracker = None;
                    previous_session = None;
                    if let Some(mut session) = active_session.take() {
                        let next_attempt = session.reconnect_attempts.saturating_add(1);
                        if session.request.settings.auto_reconnect
                            && next_attempt <= MAX_AUTO_RECONNECT_ATTEMPTS
                        {
                            if rotate_pia_node {
                                session.request.rotate_pia_node();
                            }
                            if try_alt_port {
                                if let Some(alt_port) = session.request.advance_wg_port() {
                                    emit_log(
                                        &evt_tx,
                                        &ctx,
                                        format!(
                                            "Watchdog: trying alternate WireGuard UDP port {alt_port} for {}",
                                            session.request.relay.provider.display_name()
                                        ),
                                    );
                                }
                            }
                            let my_gen = connect_gen.fetch_add(1, Ordering::SeqCst) + 1;
                            if let Some(prev) = active_connect_task.take() {
                                prev.abort();
                            }
                            active_connect_task = Some(spawn_connect_task(
                                session.request,
                                next_attempt,
                                true,
                                reconnect_backoff(next_attempt),
                                Some(reason),
                                my_gen,
                                Arc::clone(&pia),
                                Arc::clone(&proton_client),
                                Arc::clone(&controller),
                                Arc::clone(&is_connected),
                                Arc::clone(&connect_gen),
                                session_tx.clone(),
                                evt_tx.clone(),
                                ctx.clone(),
                            ));
                        } else {
                            is_connected.store(false, Ordering::SeqCst);
                            let _ = controller.lock().await.disconnect().await;
                            let detail = if !session.request.settings.auto_reconnect {
                                format!("Disconnected: {reason} (auto-reconnect is off)")
                            } else {
                                format!(
                                    "Disconnected after {MAX_AUTO_RECONNECT_ATTEMPTS} reconnect attempts: {reason}"
                                )
                            };
                            emit_log(&evt_tx, &ctx, &detail);
                            emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                            emit(&evt_tx, &ctx, WorkerEvent::Error {
                                context: "Connection Lost".into(),
                                message: detail,
                            });
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_use_elapsed_time_and_totals_survive_idle_ticks() {
        let start = Instant::now();
        let mut stats = TunnelStats {
            active: true,
            rx_bytes: 100,
            tx_bytes: 20,
            ..Default::default()
        };
        let mut tracker = StatsTracker::new(&stats, start);
        stats.rx_bytes += 4096;
        stats.tx_bytes += 512;
        for (seconds, expected) in [(2, (2048.0, 256.0)), (3, (0.0, 0.0))] {
            let WorkerEvent::StatsUpdated {
                rx_bytes,
                tx_bytes,
                rx_rate_bps,
                tx_rate_bps,
                ..
            } = tracker.sample(&stats, start + Duration::from_secs(seconds))
            else {
                unreachable!()
            };
            assert_eq!((rx_rate_bps, tx_rate_bps), expected);
            assert_eq!((rx_bytes, tx_bytes), (4196, 532));
        }
    }

    #[test]
    fn health_tracker_detects_initial_handshake_timeout() {
        let start = Instant::now();
        let base_epoch = 1_700_000_000u64;
        let stats = TunnelStats {
            active: true,
            last_handshake_epoch_secs: 0,
            ..Default::default()
        };
        let mut health = TunnelHealthTracker::new(&stats, start, base_epoch);

        let (action, _) = health.on_stats(
            &stats,
            start + Duration::from_secs(10),
            base_epoch + 10,
            None,
        );
        assert_eq!(action, TunnelHealthAction::Healthy);

        let (action, _) = health.on_stats(
            &stats,
            start + Duration::from_secs(INITIAL_HANDSHAKE_TIMEOUT_SECS),
            base_epoch + INITIAL_HANDSHAKE_TIMEOUT_SECS,
            None,
        );
        assert!(matches!(
            action,
            TunnelHealthAction::Reconnect {
                rotate_pia_node: true,
                try_alt_port: true,
                ..
            }
        ));
    }

    #[test]
    fn health_tracker_detects_expired_handshake_after_grace_ticks() {
        let start = Instant::now();
        let base_epoch = 1_700_000_000u64;
        let mut stats = TunnelStats {
            active: true,
            last_handshake_epoch_secs: base_epoch + 1,
            rx_bytes: 1024,
            tx_bytes: 1024,
            ..Default::default()
        };
        let mut health = TunnelHealthTracker::new(&stats, start, base_epoch);

        let (action, confirmed) =
            health.on_stats(&stats, start + Duration::from_secs(2), base_epoch + 2, None);
        assert_eq!(action, TunnelHealthAction::Healthy);
        assert!(confirmed);

        // Simulate handshake ageing past EXPIRED_HANDSHAKE_SECS without renewal
        for tick in 1..EXPIRED_HANDSHAKE_GRACE_TICKS {
            let t = EXPIRED_HANDSHAKE_SECS + u64::from(tick);
            let (action, confirmed) = health.on_stats(
                &stats,
                start + Duration::from_secs(t),
                base_epoch + 1 + t,
                None,
            );
            assert_eq!(action, TunnelHealthAction::Healthy);
            assert!(!confirmed);
        }

        let t = EXPIRED_HANDSHAKE_SECS + u64::from(EXPIRED_HANDSHAKE_GRACE_TICKS);
        let (action, _) = health.on_stats(
            &stats,
            start + Duration::from_secs(t),
            base_epoch + 1 + t,
            None,
        );
        assert!(matches!(
            action,
            TunnelHealthAction::Reconnect {
                rotate_pia_node: true,
                ..
            }
        ));

        // If a fresh handshake arrives, stale counter resets cleanly
        stats.last_handshake_epoch_secs = base_epoch + 1 + t;
        let (action, _) = health.on_stats(
            &stats,
            start + Duration::from_secs(t + 1),
            base_epoch + 2 + t,
            None,
        );
        assert_eq!(action, TunnelHealthAction::Healthy);
    }

    #[test]
    fn health_tracker_detects_tx_growing_rx_stalled_blackhole() {
        let start = Instant::now();
        let base_epoch = 1_700_000_000u64;
        let mut stats = TunnelStats {
            active: true,
            last_handshake_epoch_secs: base_epoch + 1,
            rx_bytes: 5000,
            tx_bytes: 5000,
            ..Default::default()
        };
        let mut health = TunnelHealthTracker::new(&stats, start, base_epoch);

        // Record RX progress at t=130s
        stats.rx_bytes = 6000;
        let (action, _) = health.on_stats(
            &stats,
            start + Duration::from_secs(130),
            base_epoch + 130,
            None,
        );
        assert_eq!(action, TunnelHealthAction::Healthy);

        // Now TX grows by >= 2048 while RX stays stuck at 6000 past 145s handshake age and 15s stall
        stats.tx_bytes += BLACKHOLE_TX_DELTA_BYTES + 100;
        let (action, _) = health.on_stats(
            &stats,
            start + Duration::from_secs(150),
            base_epoch + 150,
            None,
        );
        assert!(matches!(
            action,
            TunnelHealthAction::Reconnect {
                rotate_pia_node: true,
                ..
            }
        ));
    }

    #[test]
    fn health_tracker_detects_dropped_interface() {
        let start = Instant::now();
        let base_epoch = 1_700_000_000u64;
        let mut stats = TunnelStats {
            active: true,
            last_handshake_epoch_secs: base_epoch + 1,
            ..Default::default()
        };
        let mut health = TunnelHealthTracker::new(&stats, start, base_epoch);

        stats.active = false;
        let (action1, _) = health.on_stats(
            &stats,
            start + Duration::from_secs(5),
            base_epoch + 5,
            None,
        );
        assert_eq!(action1, TunnelHealthAction::Healthy);

        let (action2, _) = health.on_stats(
            &stats,
            start + Duration::from_secs(6),
            base_epoch + 6,
            None,
        );
        assert!(matches!(
            action2,
            TunnelHealthAction::Reconnect {
                rotate_pia_node: false,
                ..
            }
        ));
    }

    #[test]
    fn port_fallback_cycles_in_auto_mode_and_respects_manual_override() {
        let relay = Relay {
            id: "mullvad:se-got-wg-001".into(),
            provider: Provider::Mullvad,
            country_code: "SE".into(),
            country_name: "Sweden".into(),
            city: "Gothenburg".into(),
            hostname: "se-got-wg-001".into(),
            display_label: "se-got-wg-001".into(),
            ipv4_addr: Ipv4Addr::new(193, 138, 218, 74),
            ipv6_addr: None,
            default_port: 51820,
            public_key: Some("abc".into()),
            pia_region_id: None,
            pia_cn: None,
            latitude: None,
            longitude: None,
            owned: true,
            daita: false,
            port_forward: false,
            geo_located: false,
            secure_core: false,
            tor: false,
            hosting_provider: None,
            weight: 100,
        };

        let mut req = ConnectRequest {
            relay,
            pia_siblings: Vec::new(),
            mullvad_account: None,
            pia_account: None,
            proton_account: None,
            settings: AppSettings::default(),
            live_split: None,
            port_fallback_idx: 0,
        };
        assert_eq!(req.advance_wg_port(), Some(443));
        assert_eq!(req.relay.default_port, 443);
        assert_eq!(req.advance_wg_port(), Some(53));
        assert_eq!(req.relay.default_port, 53);

        // Explicit user port override disables automatic port fallback
        req.settings.wireguard_port = 51820;
        assert_eq!(req.advance_wg_port(), None);
    }
}
