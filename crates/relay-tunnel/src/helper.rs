//! Privileged tunnel helper loop (`relay --tunnel-helper`) and shared runtime state.

use crate::protocol::{HelperCommand, HelperResponse};
use crate::routing::{
    apply_firewall_and_split, bring_up_tunnel, exclude_pid_in_cgroup, maintain_tunnel, query_stats,
    sync_excluded_binaries, teardown_tunnel, DEFAULT_IFACE,
};
use anyhow::{anyhow, Result};
use relay_core::TunnelConfig;
use std::collections::HashSet;
use std::io::{self, BufRead, Write};

pub struct TunnelRuntimeState {
    pub active_iface: String,
    pub active_config: Option<TunnelConfig>,
    pub pinned_pids: HashSet<u32>,
    maintain_tick_counter: u32,
}

impl Default for TunnelRuntimeState {
    fn default() -> Self {
        Self::new()
    }
}

impl TunnelRuntimeState {
    pub fn new() -> Self {
        Self {
            active_iface: DEFAULT_IFACE.to_string(),
            active_config: None,
            pinned_pids: HashSet::new(),
            maintain_tick_counter: 0,
        }
    }

    pub fn teardown_if_active(&mut self) {
        if self.active_config.is_some() {
            teardown_tunnel(&self.active_iface);
            self.active_config = None;
            self.pinned_pids.clear();
        }
    }

    pub fn sync_split_tunnel(&mut self) {
        if let Some(cfg) = &self.active_config {
            if cfg.split_tunnel_enabled {
                #[cfg(target_os = "linux")]
                self.pinned_pids
                    .retain(|pid| std::path::Path::new(&format!("/proc/{pid}")).exists());
                sync_excluded_binaries(&cfg.split_tunnel_binaries, &self.pinned_pids);
            }
        }
    }

    /// Periodic maintenance hook called by the background daemon (~every 1.5s):
    /// - syncs split-tunnel binary PIDs every tick
    /// - every 3rd tick (~4.5s), runs platform tunnel maintenance (Linux `/etc/resolv.conf`
    ///   drift guard, macOS gateway roam update, etc.).
    pub fn periodic_maintain(&mut self) {
        self.sync_split_tunnel();
        self.maintain_tick_counter = self.maintain_tick_counter.wrapping_add(1);
        if self.maintain_tick_counter.is_multiple_of(3) {
            if let Some(cfg) = &self.active_config {
                maintain_tunnel(cfg, &self.active_iface);
            }
        }
    }

    pub fn handle_command(&mut self, cmd: HelperCommand, is_daemon: bool) -> (HelperResponse, bool) {
        match cmd {
            HelperCommand::Connect { config } => {
                let next_iface = if config.interface_name.is_empty() {
                    DEFAULT_IFACE.to_string()
                } else {
                    config.interface_name.clone()
                };
                if self.active_config.is_some() && self.active_iface != next_iface {
                    teardown_tunnel(&self.active_iface);
                    self.active_config = None;
                }
                self.active_iface = next_iface;
                match bring_up_tunnel(&config, &self.pinned_pids) {
                    Ok(stats) => {
                        self.active_config = Some(*config);
                        self.maintain_tick_counter = 0;
                        (HelperResponse::ok(Some(stats)), false)
                    }
                    Err(e) => {
                        self.active_config = None;
                        (
                            HelperResponse::Error {
                                message: format!("{e:#}"),
                            },
                            false,
                        )
                    }
                }
            }
            HelperCommand::Disconnect => {
                teardown_tunnel(&self.active_iface);
                self.active_config = None;
                self.pinned_pids.clear();
                (HelperResponse::ok(None), false)
            }
            HelperCommand::Stats => {
                // In ephemeral helper mode (no daemon tick loop), drive periodic sync &
                // tunnel maintenance from the GUI's 1s Stats poll.
                if !is_daemon {
                    self.periodic_maintain();
                }
                match query_stats(&self.active_iface) {
                    Ok(stats) => (HelperResponse::ok(Some(stats)), false),
                    Err(e) => (
                        HelperResponse::Error {
                            message: format!("{e:#}"),
                        },
                        false,
                    ),
                }
            }
            HelperCommand::Status => match query_stats(&self.active_iface) {
                Ok(stats) => {
                    let config = if stats.active {
                        self.active_config.clone().map(Box::new)
                    } else {
                        None
                    };
                    (
                        HelperResponse::Ok {
                            stats: Some(stats),
                            config,
                        },
                        false,
                    )
                }
                Err(e) => (
                    HelperResponse::Error {
                        message: format!("{e:#}"),
                    },
                    false,
                ),
            },
            HelperCommand::UpdateSplitTunnel {
                enabled,
                binaries,
                ips,
            } => {
                if let Some(cfg) = &self.active_config {
                    let mut next_cfg = cfg.clone();
                    next_cfg.split_tunnel_enabled = enabled;
                    next_cfg.split_tunnel_binaries = binaries;
                    next_cfg.split_tunnel_ips = ips;
                    match apply_firewall_and_split(&next_cfg, &self.active_iface, &self.pinned_pids)
                    {
                        Ok(()) => {
                            self.active_config = Some(next_cfg);
                            (HelperResponse::ok(None), false)
                        }
                        Err(e) => (
                            HelperResponse::Error {
                                message: format!("{e:#}"),
                            },
                            false,
                        ),
                    }
                } else {
                    (HelperResponse::ok(None), false)
                }
            }
            HelperCommand::ExcludePid { pid } => {
                if pid <= 2 {
                    return (
                        HelperResponse::Error {
                            message: format!("Refusing to exclude system PID {pid}"),
                        },
                        false,
                    );
                }
                self.pinned_pids.insert(pid);
                if self.active_config.is_some() {
                    match exclude_pid_in_cgroup(pid) {
                        Ok(()) => (HelperResponse::ok(None), false),
                        Err(e) => (
                            HelperResponse::Error {
                                message: format!("{e:#}"),
                            },
                            false,
                        ),
                    }
                } else {
                    (HelperResponse::ok(None), false)
                }
            }
            HelperCommand::Shutdown => {
                if !is_daemon {
                    self.teardown_if_active();
                }
                (HelperResponse::ok(None), !is_daemon)
            }
        }
    }
}

struct CleanupGuard {
    state: TunnelRuntimeState,
}

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        self.state.teardown_if_active();
    }
}

pub fn run_privileged_helper() -> Result<()> {
    #[cfg(unix)]
    {
        let euid = unsafe { libc::geteuid() };
        if euid != 0 {
            return Err(anyhow!(
                "relay --tunnel-helper must run as root (euid={euid})"
            ));
        }
    }

    let mut guard = CleanupGuard {
        state: TunnelRuntimeState::new(),
    };
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let cmd: HelperCommand = match serde_json::from_str(trimmed) {
            Ok(c) => c,
            Err(e) => {
                let resp = HelperResponse::Error {
                    message: format!("Invalid helper command JSON: {e}"),
                };
                let _ = writeln!(stdout, "{}", serde_json::to_string(&resp)?);
                let _ = stdout.flush();
                continue;
            }
        };

        let (resp, should_exit) = guard.state.handle_command(cmd, false);

        if writeln!(stdout, "{}", serde_json::to_string(&resp)?).is_err() {
            break;
        }
        if stdout.flush().is_err() {
            break;
        }
        if should_exit {
            break;
        }
    }

    Ok(())
}
