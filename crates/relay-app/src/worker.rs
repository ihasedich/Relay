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
    Shutdown,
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
        config: TunnelConfig,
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
}

fn emit(tx: &mpsc::UnboundedSender<WorkerEvent>, ctx: &egui::Context, evt: WorkerEvent) {
    let _ = tx.send(evt);
    ctx.request_repaint();
}

fn emit_log(tx: &mpsc::UnboundedSender<WorkerEvent>, ctx: &egui::Context, msg: impl Into<String>) {
    let ts = Utc::now().format("%H:%M:%S");
    emit(tx, ctx, WorkerEvent::Log(format!("[{ts}] {}", msg.into())));
}

struct StatsTracker {
    prev_rx: u64,
    prev_tx: u64,
    prev_sample: Instant,
}

impl StatsTracker {
    fn new(stats: &TunnelStats, now: Instant) -> Self {
        Self {
            prev_rx: stats.rx_bytes,
            prev_tx: stats.tx_bytes,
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
    // Send the initial sample to the worker so it starts the timer without another UI command.
    let (stats_tx, mut stats_rx) = mpsc::unbounded_channel();
    let mut stats_tracker: Option<StatsTracker> = None;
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
                                if let Some(acc) = proton_account.as_ref() {
                                    Some(proton_client.fetch_relays(acc).await)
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
                            Some(Ok((r, updated))) => {
                                if let Some(acc) = updated {
                                    emit(&evt_tx, &ctx, WorkerEvent::ProtonAccountUpdated(acc));
                                }
                                emit_log(&evt_tx, &ctx, format!("Loaded {} Proton VPN WireGuard servers", r.len()));
                                r
                            }
                            Some(Err(e)) => {
                                let w = format!("Proton relays: {e:#}");
                                emit_log(&evt_tx, &ctx, &w);
                                warnings.push(w);
                                Vec::new()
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

                            // Pick top 10 lowest-ping cities (up to 2 relays per city, max 18 relays)
                            // for a precise 2-round minimum-RTT verification pass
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
                                let mut picked_in_city = 0usize;
                                for r in &candidates {
                                    if r.provider == city_key.0
                                        && r.country_code == city_key.1
                                        && r.city == city_key.2
                                    {
                                        refine_targets.push((r.id.clone(), r.ipv4_addr));
                                        picked_in_city += 1;
                                        if picked_in_city >= 2 || refine_targets.len() >= 18 {
                                            break;
                                        }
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

                            // Choose the candidate relay with the lowest exact RTT (or city RTT fallback)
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
                                    Some((ms, exact.is_none(), r))
                                })
                                .min_by_key(|(ms, is_est, _)| (*ms, *is_est));

                            if fastest_gen.load(Ordering::SeqCst) != my_gen {
                                return;
                            }

                            if let Some((ping_ms, _, relay)) = best {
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

                        let pia = Arc::clone(&pia);
                        let proton = Arc::clone(&proton_client);
                        let controller = Arc::clone(&controller);
                        let is_connected = Arc::clone(&is_connected);
                        let connect_gen = Arc::clone(&connect_gen);
                        stats_tracker = None;
                        let stats_tx = stats_tx.clone();
                        let evt_tx = evt_tx.clone();
                        let ctx = ctx.clone();

                        active_connect_task = Some(tokio::spawn(async move {
                            let is_stale = || connect_gen.load(Ordering::SeqCst) != my_gen;

                            emit(&evt_tx, &ctx, WorkerEvent::Connecting {
                                relay: relay.clone(),
                                stage: match relay.provider {
                                    Provider::Mullvad => "Preparing Mullvad WireGuard tunnel...".into(),
                                    Provider::Pia => "Registering ephemeral PIA WireGuard key...".into(),
                                    Provider::Proton => "Preparing Proton WireGuard session...".into(),
                                },
                            });
                            emit_log(&evt_tx, &ctx, format!(
                                "Connecting to {} ({} / {})",
                                relay.location_title(),
                                relay.provider.display_name(),
                                relay.display_label
                            ));

                            let tunnel_cfg_res = match relay.provider {
                                Provider::Mullvad => match mullvad_account {
                                    Some(acc) => MullvadClient::build_tunnel_config(&acc, &relay, &settings),
                                    None => Err(anyhow::anyhow!("Sign in to Mullvad first to connect to Mullvad servers")),
                                },
                                Provider::Pia => match pia_account {
                                    Some(mut acc) => {
                                        let candidates = if pia_siblings.is_empty() {
                                            vec![relay.clone()]
                                        } else {
                                            pia_siblings
                                        };
                                        let first_try = pia.prepare_tunnel_config(&mut acc, &candidates, &settings).await;
                                        if is_stale() {
                                            return;
                                        }
                                        let final_res = match first_try {
                                            Ok(cfg) => Ok(cfg),
                                            Err(e) if is_connected.load(Ordering::SeqCst) => {
                                                // PIA :1337/addKey frequently drops requests routed from another PIA exit IP.
                                                // Clear the old tunnel cleanly and retry once over the direct connection.
                                                emit_log(&evt_tx, &ctx, format!("Retrying PIA key registration after clearing previous tunnel ({e})"));
                                                emit(&evt_tx, &ctx, WorkerEvent::Connecting {
                                                    relay: relay.clone(),
                                                    stage: "Refreshing route & retrying PIA gateway...".into(),
                                                });
                                                let _ = controller.lock().await.disconnect().await;
                                                is_connected.store(false, Ordering::SeqCst);
                                                if is_stale() {
                                                    return;
                                                }
                                                pia.prepare_tunnel_config(&mut acc, &candidates, &settings).await
                                            }
                                            Err(e) => Err(e),
                                        };
                                        if is_stale() {
                                            return;
                                        }
                                        emit(&evt_tx, &ctx, WorkerEvent::PiaAccountUpdated(acc));
                                        final_res
                                    }
                                    None => Err(anyhow::anyhow!("Sign in to PIA first to connect to PIA servers")),
                                },
                                Provider::Proton => match proton_account {
                                    Some(acc) => {
                                        let res = proton.prepare_tunnel_config(&acc, &relay, &settings).await;
                                        if is_stale() {
                                            return;
                                        }
                                        match res {
                                            Ok((cfg, maybe_updated)) => {
                                                if let Some(updated) = maybe_updated {
                                                    emit(&evt_tx, &ctx, WorkerEvent::ProtonAccountUpdated(updated));
                                                }
                                                Ok(cfg)
                                            }
                                            Err(e) => Err(e),
                                        }
                                    }
                                    None => Err(anyhow::anyhow!("Sign in to Proton VPN first to connect to Proton servers")),
                                },
                            };

                            if is_stale() {
                                return;
                            }

                            match tunnel_cfg_res {
                                Ok(cfg) => {
                                    let using_daemon = controller.lock().await.is_using_daemon();
                                    if is_stale() {
                                        return;
                                    }
                                    emit(&evt_tx, &ctx, WorkerEvent::Connecting {
                                        relay: relay.clone(),
                                        stage: if using_daemon {
                                            "Configuring WireGuard via background daemon...".into()
                                        } else {
                                            "Configuring WireGuard & routes...".into()
                                        },
                                    });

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
                                            let relay_id = relay.id.clone();
                                            emit_log(&evt_tx, &ctx, format!(
                                                "Connected via {} -> {}:{} (tunnel {})",
                                                cfg.provider.display_name(),
                                                cfg.endpoint_ip,
                                                cfg.endpoint_port,
                                                cfg.address_v4
                                            ));
                                            let tracker = StatsTracker::new(&stats, Instant::now());
                                            emit(&evt_tx, &ctx, WorkerEvent::Connected { relay, config: cfg, stats });
                                            let _ = stats_tx.send((my_gen, tracker));

                                            let tx_ip = evt_tx.clone();
                                            let ctx_ip = ctx.clone();
                                            let gen_ip = Arc::clone(&connect_gen);
                                            tokio::spawn(async move {
                                                tokio::time::sleep(Duration::from_millis(450)).await;
                                                if gen_ip.load(Ordering::SeqCst) != my_gen {
                                                    return;
                                                }
                                                if let Ok(ip) = fetch_public_exit_ip().await {
                                                    if gen_ip.load(Ordering::SeqCst) == my_gen {
                                                        emit_log(&tx_ip, &ctx_ip, format!("Public exit IP resolved: {ip}"));
                                                        emit(&tx_ip, &ctx_ip, WorkerEvent::ExitIpResolved { relay_id, ip });
                                                    }
                                                }
                                            });
                                        }
                                        Err(e) => {
                                            is_connected.store(false, Ordering::SeqCst);
                                            emit_log(&evt_tx, &ctx, format!("Tunnel setup failed: {e:#}"));
                                            emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                                            emit(&evt_tx, &ctx, WorkerEvent::Error {
                                                context: "Connection Failed".into(),
                                                message: format!("{e:#}"),
                                            });
                                        }
                                    }
                                }
                                Err(e) => {
                                    emit_log(&evt_tx, &ctx, format!("Key/config error: {e:#}"));
                                    if !is_connected.load(Ordering::SeqCst) {
                                        emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                                    }
                                    emit(&evt_tx, &ctx, WorkerEvent::Error {
                                        context: "Connection Failed".into(),
                                        message: format!("{e:#}"),
                                    });
                                }
                            }
                        }));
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
                        emit(&evt_tx, &ctx, WorkerEvent::Disconnected);
                        if was_connected {
                            emit_log(&evt_tx, &ctx, "Disconnected cleanly");
                        }
                    }

                    WorkerCmd::ApplySplitTunnel { enabled, binaries, ips } => {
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
                                Some(acc) => match proton_client.prepare_tunnel_config(&acc, &relay, &settings).await {
                                    Ok((cfg, maybe_updated)) => {
                                        if let Some(updated) = maybe_updated {
                                            emit(&evt_tx, &ctx, WorkerEvent::ProtonAccountUpdated(updated));
                                        }
                                        Ok(cfg)
                                    }
                                    Err(e) => Err(e),
                                },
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

                    WorkerCmd::Shutdown => {
                        connect_gen.fetch_add(1, Ordering::SeqCst);
                        if let Some(h) = active_connect_task.take() {
                            h.abort();
                        }
                        controller.lock().await.shutdown().await;
                        break;
                    }
                }
            }

            Some((generation, tracker)) = stats_rx.recv() => {
                if generation == connect_gen.load(Ordering::SeqCst) {
                    stats_tracker = Some(tracker);
                    stats_interval.reset();
                }
            }
            _ = stats_interval.tick(), if stats_tracker.is_some() => {
                if let (Some(tracker), Ok(mut ctrl)) = (&mut stats_tracker, controller.try_lock()) {
                    if let Ok(stats) = ctrl.stats().await {
                        if stats.active {
                            emit(&evt_tx, &ctx, tracker.sample(&stats, Instant::now()));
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
                rx_bytes, tx_bytes, rx_rate_bps, tx_rate_bps, ..
            } = tracker.sample(&stats, start + Duration::from_secs(seconds)) else {
                unreachable!()
            };
            assert_eq!((rx_rate_bps, tx_rate_bps), expected);
            assert_eq!((rx_bytes, tx_bytes), (4196, 532));
        }
    }
}
