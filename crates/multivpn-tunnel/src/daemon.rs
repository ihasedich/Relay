//! Persistent Linux systemd background daemon (`multivpn --daemon`) + 1-click service installer.
//!
//! Installing the systemd service once eliminates repeated `pkexec` password prompts on every launch,
//! just like Mullvad's `mullvad-daemon` and PIA's `pia-daemon`.

use crate::helper::TunnelRuntimeState;
use crate::protocol::{HelperCommand, HelperResponse};
use anyhow::{anyhow, Context, Result};
use std::ffi::CString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

pub const DAEMON_SOCKET_DIR: &str = "/run/multivpn";
pub const DAEMON_SOCKET_PATH: &str = "/run/multivpn/daemon.sock";
pub const SYSTEMD_SERVICE_PATH: &str = "/etc/systemd/system/multivpn.service";

/// Returns true if the persistent MultiVPN background daemon is actively listening on its socket.
pub fn is_daemon_available() -> bool {
    std::os::unix::net::UnixStream::connect(DAEMON_SOCKET_PATH).is_ok()
}

/// Returns true if `/etc/systemd/system/multivpn.service` is installed.
pub fn is_service_installed() -> bool {
    Path::new(SYSTEMD_SERVICE_PATH).exists()
}

fn lookup_group_gid(name: &str) -> Option<u32> {
    let c_name = CString::new(name).ok()?;
    let grp = unsafe { libc::getgrnam(c_name.as_ptr()) };
    if grp.is_null() {
        None
    } else {
        Some(unsafe { (*grp).gr_gid })
    }
}

fn lookup_uid_gid(uid: u32) -> Option<u32> {
    let pw = unsafe { libc::getpwuid(uid) };
    if pw.is_null() {
        None
    } else {
        Some(unsafe { (*pw).pw_gid })
    }
}

fn resolve_socket_gid() -> Option<u32> {
    if let Ok(raw) = std::env::var("MULTIVPN_SOCKET_GID") {
        if let Ok(gid) = raw.trim().parse::<u32>() {
            return Some(gid);
        }
    }
    lookup_group_gid("wheel").or_else(|| lookup_group_gid("sudo"))
}

fn configure_socket_permissions(path: &str) {
    if let Some(gid) = resolve_socket_gid() {
        if let Ok(c_path) = CString::new(path) {
            unsafe {
                libc::chown(c_path.as_ptr(), 0, gid);
            }
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o660));
            return;
        }
    }
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o666));
}

/// Runs the persistent privileged background daemon (`multivpn --daemon`).
pub fn run_daemon() -> Result<()> {
    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!("multivpn --daemon must run as root (euid={euid})"));
    }

    fs::create_dir_all(DAEMON_SOCKET_DIR)
        .with_context(|| format!("Failed to create {DAEMON_SOCKET_DIR}"))?;
    let _ = fs::set_permissions(DAEMON_SOCKET_DIR, fs::Permissions::from_mode(0o755));
    if Path::new(DAEMON_SOCKET_PATH).exists() {
        let _ = fs::remove_file(DAEMON_SOCKET_PATH);
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .context("Failed to start daemon Tokio runtime")?;

    rt.block_on(async move {
        let listener = UnixListener::bind(DAEMON_SOCKET_PATH)
            .with_context(|| format!("Failed to bind {DAEMON_SOCKET_PATH}"))?;
        configure_socket_permissions(DAEMON_SOCKET_PATH);

        let state = Arc::new(Mutex::new(TunnelRuntimeState::new()));

        let mut sigterm =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        let mut sigint =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
        let mut split_tick = tokio::time::interval(Duration::from_millis(1500));

        loop {
            tokio::select! {
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _addr)) => {
                            let st = state.clone();
                            tokio::spawn(async move {
                                let (read_half, mut write_half) = stream.into_split();
                                let mut reader = BufReader::new(read_half);
                                let mut line = String::new();
                                loop {
                                    line.clear();
                                    match reader.read_line(&mut line).await {
                                        Ok(0) | Err(_) => break,
                                        Ok(_) => {
                                            let trimmed = line.trim();
                                            if trimmed.is_empty() {
                                                continue;
                                            }
                                            let resp = match serde_json::from_str::<HelperCommand>(trimmed) {
                                                Ok(cmd) => {
                                                    let st_inner = st.clone();
                                                    let (r, _) = tokio::task::spawn_blocking(move || {
                                                        let mut guard = st_inner.lock().unwrap();
                                                        guard.handle_command(cmd, true)
                                                    })
                                                    .await
                                                    .unwrap_or_else(|e| {
                                                        (
                                                            HelperResponse::Error {
                                                                message: format!("Daemon task failed: {e}"),
                                                            },
                                                            false,
                                                        )
                                                    });
                                                    r
                                                }
                                                Err(e) => HelperResponse::Error {
                                                    message: format!("Invalid command JSON: {e}"),
                                                },
                                            };
                                            if let Ok(mut out) = serde_json::to_string(&resp) {
                                                out.push('\n');
                                                if write_half.write_all(out.as_bytes()).await.is_err() {
                                                    break;
                                                }
                                                let _ = write_half.flush().await;
                                            }
                                        }
                                    }
                                }
                            });
                        }
                        Err(_) => {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    }
                }
                _ = split_tick.tick() => {
                    let st = state.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Ok(mut guard) = st.lock() {
                            guard.sync_split_tunnel();
                        }
                    })
                    .await;
                }
                _ = sigterm.recv() => {
                    break;
                }
                _ = sigint.recv() => {
                    break;
                }
            }
        }

        // Clean teardown on daemon stop
        if let Ok(mut guard) = state.lock() {
            guard.teardown_if_active();
        }
        let _ = fs::remove_file(DAEMON_SOCKET_PATH);
        Ok(())
    })
}

/// Installs and starts `multivpn.service` so the GUI never prompts for `pkexec` again.
pub fn install_systemd_service() -> Result<()> {
    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!(
            "multivpn --install-service must run as root (euid={euid})"
        ));
    }

    let exe = std::env::current_exe()
        .context("Failed to determine current multivpn executable path")?;
    let exe_str = exe
        .to_str()
        .ok_or_else(|| anyhow!("Executable path is not valid UTF-8"))?;

    // Restrict socket access to the installing desktop user's group (or wheel/sudo)
    let client_gid = std::env::var("PKEXEC_UID")
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .and_then(lookup_uid_gid)
        .or_else(|| lookup_group_gid("wheel"))
        .or_else(|| lookup_group_gid("sudo"));

    let env_line = match client_gid {
        Some(gid) => format!("Environment=MULTIVPN_SOCKET_GID={gid}\n"),
        None => String::new(),
    };

    let unit = format!(
        "[Unit]\n\
         Description=MultiVPN Privileged WireGuard Tunnel Daemon\n\
         After=network-online.target\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         {env_line}\
         ExecStart=\"{exe_str}\" --daemon\n\
         Restart=on-failure\n\
         RestartSec=2\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n"
    );

    fs::write(SYSTEMD_SERVICE_PATH, unit)
        .with_context(|| format!("Failed to write {SYSTEMD_SERVICE_PATH}"))?;

    let reload = Command::new("systemctl")
        .arg("daemon-reload")
        .status()
        .context("Failed to execute `systemctl daemon-reload`")?;
    if !reload.success() {
        return Err(anyhow!("`systemctl daemon-reload` failed"));
    }

    let enable = Command::new("systemctl")
        .args(["enable", "--now", "multivpn.service"])
        .output()
        .context("Failed to execute `systemctl enable --now multivpn.service`")?;
    if !enable.status.success() {
        return Err(anyhow!(
            "Failed to start multivpn.service: {}",
            String::from_utf8_lossy(&enable.stderr).trim()
        ));
    }

    // Restart in case an older unit was already active
    let _ = Command::new("systemctl")
        .args(["restart", "multivpn.service"])
        .status();

    Ok(())
}

/// Stops, disables, and removes `multivpn.service`.
pub fn uninstall_systemd_service() -> Result<()> {
    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!(
            "multivpn --uninstall-service must run as root (euid={euid})"
        ));
    }

    let _ = Command::new("systemctl")
        .args(["disable", "--now", "multivpn.service"])
        .status();

    if Path::new(SYSTEMD_SERVICE_PATH).exists() {
        fs::remove_file(SYSTEMD_SERVICE_PATH)
            .with_context(|| format!("Failed to remove {SYSTEMD_SERVICE_PATH}"))?;
    }

    let _ = Command::new("systemctl").arg("daemon-reload").status();
    let _ = fs::remove_file(DAEMON_SOCKET_PATH);
    Ok(())
}
