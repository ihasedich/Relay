//! Cross-platform persistent background daemon (`relay --daemon`) + 1-click service installer.
//!
//! - **Linux:** `systemd` (`relay.service`) listening on `/run/relay/daemon.sock`
//! - **macOS:** `launchd` (`dev.relayvpn.daemon.plist`) listening on `/var/run/relay/daemon.sock`
//! - **Windows:** Elevated Scheduled Startup Service (`RelayDaemon`) listening on `127.0.0.1:49218`

use crate::helper::TunnelRuntimeState;
use crate::protocol::{HelperCommand, HelperResponse};
use anyhow::{anyhow, Context, Result};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[cfg(target_os = "linux")]
pub const DAEMON_SOCKET_DIR: &str = "/run/relay";
#[cfg(target_os = "linux")]
pub const DAEMON_SOCKET_PATH: &str = "/run/relay/daemon.sock";
#[cfg(target_os = "linux")]
pub const SYSTEMD_SERVICE_PATH: &str = "/etc/systemd/system/relay.service";

#[cfg(target_os = "macos")]
pub const DAEMON_SOCKET_DIR: &str = "/var/run/relay";
#[cfg(target_os = "macos")]
pub const DAEMON_SOCKET_PATH: &str = "/var/run/relay/daemon.sock";
#[cfg(target_os = "macos")]
pub const LAUNCHD_PLIST_PATH: &str = "/Library/LaunchDaemons/dev.relayvpn.daemon.plist";

#[cfg(target_os = "windows")]
pub const WINDOWS_DAEMON_ADDR: &str = "127.0.0.1:49218";
#[cfg(target_os = "windows")]
const WINDOWS_TASK_NAME: &str = "RelayDaemon";
#[cfg(target_os = "windows")]
const WINDOWS_MARKER_PATH: &str = r"C:\ProgramData\Relay\service.installed";

/// Returns a human-readable platform service label for the Settings UI.
pub fn service_display_name() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "relay.service (systemd)"
    }
    #[cfg(target_os = "macos")]
    {
        "dev.relayvpn.daemon (launchd)"
    }
    #[cfg(target_os = "windows")]
    {
        "RelayDaemon (Windows Service)"
    }
}

/// Returns true if the persistent Relay background daemon is actively listening.
pub fn is_daemon_available() -> bool {
    #[cfg(unix)]
    {
        std::os::unix::net::UnixStream::connect(DAEMON_SOCKET_PATH).is_ok()
    }
    #[cfg(windows)]
    {
        std::net::TcpStream::connect_timeout(
            &WINDOWS_DAEMON_ADDR.parse().unwrap(),
            Duration::from_millis(120),
        )
        .is_ok()
    }
}

/// Returns true if the platform background service definition is installed.
pub fn is_service_installed() -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new(SYSTEMD_SERVICE_PATH).exists()
    }
    #[cfg(target_os = "macos")]
    {
        Path::new(LAUNCHD_PLIST_PATH).exists()
    }
    #[cfg(target_os = "windows")]
    {
        Path::new(WINDOWS_MARKER_PATH).exists()
    }
}

#[cfg(unix)]
fn lookup_group_gid(name: &str) -> Option<u32> {
    let c_name = std::ffi::CString::new(name).ok()?;
    let grp = unsafe { libc::getgrnam(c_name.as_ptr()) };
    if grp.is_null() {
        None
    } else {
        Some(unsafe { (*grp).gr_gid })
    }
}

#[cfg(target_os = "linux")]
fn lookup_uid_gid(uid: u32) -> Option<u32> {
    let pw = unsafe { libc::getpwuid(uid) };
    if pw.is_null() {
        None
    } else {
        Some(unsafe { (*pw).pw_gid })
    }
}

#[cfg(unix)]
fn resolve_socket_gid() -> Option<u32> {
    if let Ok(raw) = std::env::var("RELAY_SOCKET_GID") {
        if let Ok(gid) = raw.trim().parse::<u32>() {
            return Some(gid);
        }
    }
    lookup_group_gid("wheel")
        .or_else(|| lookup_group_gid("sudo"))
        .or_else(|| lookup_group_gid("staff"))
}

#[cfg(unix)]
fn configure_socket_permissions(path: &str) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(gid) = resolve_socket_gid() {
        if let Ok(c_path) = std::ffi::CString::new(path) {
            unsafe {
                libc::chown(c_path.as_ptr(), 0, gid);
            }
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660));
            return;
        }
    }
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666));
}

async fn handle_client_lines<R, W>(
    read_half: R,
    mut write_half: W,
    state: Arc<Mutex<TunnelRuntimeState>>,
) where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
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
                        let st_inner = state.clone();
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
}

/// Runs the persistent privileged background daemon (`relay --daemon`).
#[cfg(unix)]
pub fn run_daemon() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::UnixListener;

    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!("relay --daemon must run as root (euid={euid})"));
    }

    std::fs::create_dir_all(DAEMON_SOCKET_DIR)
        .with_context(|| format!("Failed to create {DAEMON_SOCKET_DIR}"))?;
    let _ = std::fs::set_permissions(DAEMON_SOCKET_DIR, std::fs::Permissions::from_mode(0o755));
    if Path::new(DAEMON_SOCKET_PATH).exists() {
        let _ = std::fs::remove_file(DAEMON_SOCKET_PATH);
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
                                let (r, w) = stream.into_split();
                                handle_client_lines(r, w, st).await;
                            });
                        }
                        Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    }
                }
                _ = split_tick.tick() => {
                    let st = state.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Ok(mut guard) = st.lock() {
                            guard.sync_split_tunnel();
                        }
                    }).await;
                }
                _ = sigterm.recv() => break,
                _ = sigint.recv() => break,
            }
        }

        if let Ok(mut guard) = state.lock() {
            guard.teardown_if_active();
        }
        let _ = std::fs::remove_file(DAEMON_SOCKET_PATH);
        Ok(())
    })
}

/// Runs the persistent privileged background daemon on Windows (`relay.exe --daemon`).
#[cfg(windows)]
pub fn run_daemon() -> Result<()> {
    use tokio::net::TcpListener;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .context("Failed to start daemon Tokio runtime")?;

    rt.block_on(async move {
        let listener = TcpListener::bind(WINDOWS_DAEMON_ADDR)
            .await
            .with_context(|| format!("Failed to bind {WINDOWS_DAEMON_ADDR}"))?;
        let state = Arc::new(Mutex::new(TunnelRuntimeState::new()));

        loop {
            tokio::select! {
                accept_res = listener.accept() => {
                    if let Ok((stream, _addr)) = accept_res {
                        let st = state.clone();
                        tokio::spawn(async move {
                            let (r, w) = stream.into_split();
                            handle_client_lines(r, w, st).await;
                        });
                    }
                }
                _ = tokio::signal::ctrl_c() => break,
            }
        }

        if let Ok(mut guard) = state.lock() {
            guard.teardown_if_active();
        }
        Ok(())
    })
}

/// Installs and starts `relay.service` on Linux (cleaning up legacy `multivpn.service` if present).
#[cfg(target_os = "linux")]
pub fn install_background_service() -> Result<()> {
    use std::process::Command;

    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!(
            "relay --install-service must run as root (euid={euid})"
        ));
    }

    // Clean up legacy multivpn.service if it was installed earlier
    if Path::new("/etc/systemd/system/multivpn.service").exists() {
        let _ = Command::new("systemctl")
            .args(["disable", "--now", "multivpn.service"])
            .status();
        let _ = std::fs::remove_file("/etc/systemd/system/multivpn.service");
    }

    let exe = std::env::current_exe().context("Failed to determine relay executable path")?;
    let exe_str = exe
        .to_str()
        .ok_or_else(|| anyhow!("Executable path is not valid UTF-8"))?;

    let client_gid = std::env::var("PKEXEC_UID")
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .and_then(lookup_uid_gid)
        .or_else(|| lookup_group_gid("wheel"))
        .or_else(|| lookup_group_gid("sudo"));

    let env_line = match client_gid {
        Some(gid) => format!("Environment=RELAY_SOCKET_GID={gid}\n"),
        None => String::new(),
    };

    let unit = format!(
        "[Unit]\n\
         Description=Relay Privileged WireGuard Tunnel Daemon\n\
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

    std::fs::write(SYSTEMD_SERVICE_PATH, unit)
        .with_context(|| format!("Failed to write {SYSTEMD_SERVICE_PATH}"))?;

    let reload = Command::new("systemctl")
        .arg("daemon-reload")
        .status()
        .context("Failed to run `systemctl daemon-reload`")?;
    if !reload.success() {
        return Err(anyhow!("`systemctl daemon-reload` failed"));
    }

    let enable = Command::new("systemctl")
        .args(["enable", "--now", "relay.service"])
        .output()
        .context("Failed to enable relay.service")?;
    if !enable.status.success() {
        return Err(anyhow!(
            "Failed to start relay.service: {}",
            String::from_utf8_lossy(&enable.stderr).trim()
        ));
    }

    let _ = Command::new("systemctl")
        .args(["restart", "relay.service"])
        .status();

    Ok(())
}

/// Stops, disables, and removes `relay.service` on Linux.
#[cfg(target_os = "linux")]
pub fn uninstall_background_service() -> Result<()> {
    use std::process::Command;

    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!(
            "relay --uninstall-service must run as root (euid={euid})"
        ));
    }

    let _ = Command::new("systemctl")
        .args(["disable", "--now", "relay.service"])
        .status();
    if Path::new(SYSTEMD_SERVICE_PATH).exists() {
        std::fs::remove_file(SYSTEMD_SERVICE_PATH)?;
    }
    let _ = Command::new("systemctl").arg("daemon-reload").status();
    let _ = std::fs::remove_file(DAEMON_SOCKET_PATH);
    Ok(())
}

/// Installs and loads the macOS `launchd` LaunchDaemon (`dev.relayvpn.daemon`).
#[cfg(target_os = "macos")]
pub fn install_background_service() -> Result<()> {
    use std::process::Command;

    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!("relay --install-service must run as root"));
    }

    let exe = std::env::current_exe().context("Failed to determine relay executable path")?;
    let exe_str = exe
        .to_str()
        .ok_or_else(|| anyhow!("Executable path is not valid UTF-8"))?;

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>dev.relayvpn.daemon</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe_str}</string>
    <string>--daemon</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
  </dict>
</dict>
</plist>
"#
    );

    let _ = Command::new("launchctl")
        .args(["bootout", "system/dev.relayvpn.daemon"])
        .status();
    std::fs::write(LAUNCHD_PLIST_PATH, plist)
        .with_context(|| format!("Failed to write {LAUNCHD_PLIST_PATH}"))?;
    let out = Command::new("launchctl")
        .args(["bootstrap", "system", LAUNCHD_PLIST_PATH])
        .output()
        .context("Failed to run launchctl bootstrap")?;
    if !out.status.success() {
        return Err(anyhow!(
            "launchctl bootstrap failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Unloads and removes the macOS LaunchDaemon.
#[cfg(target_os = "macos")]
pub fn uninstall_background_service() -> Result<()> {
    use std::process::Command;

    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!("relay --uninstall-service must run as root"));
    }

    let _ = Command::new("launchctl")
        .args(["bootout", "system/dev.relayvpn.daemon"])
        .status();
    if Path::new(LAUNCHD_PLIST_PATH).exists() {
        std::fs::remove_file(LAUNCHD_PLIST_PATH)?;
    }
    let _ = std::fs::remove_file(DAEMON_SOCKET_PATH);
    Ok(())
}

/// Installs and starts the elevated Windows background daemon via Task Scheduler (`SYSTEM`).
#[cfg(target_os = "windows")]
pub fn install_background_service() -> Result<()> {
    use std::process::Command;

    let exe = std::env::current_exe().context("Failed to determine relay.exe path")?;
    let exe_str = exe
        .to_str()
        .ok_or_else(|| anyhow!("Executable path is not valid UTF-8"))?;

    let _ = std::fs::create_dir_all(r"C:\ProgramData\Relay");
    let tr = format!("\"{exe_str}\" --daemon");

    let out = Command::new("schtasks")
        .args([
            "/Create",
            "/TN",
            WINDOWS_TASK_NAME,
            "/TR",
            &tr,
            "/SC",
            "ONSTART",
            "/RU",
            "SYSTEM",
            "/RL",
            "HIGHEST",
            "/F",
        ])
        .output()
        .context("Failed to register RelayDaemon scheduled task")?;
    if !out.status.success() {
        return Err(anyhow!(
            "Failed to install RelayDaemon: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let _ = Command::new("schtasks")
        .args(["/Run", "/TN", WINDOWS_TASK_NAME])
        .status();
    let _ = std::fs::write(WINDOWS_MARKER_PATH, "installed\n");
    Ok(())
}

/// Stops and removes the Windows background daemon.
#[cfg(target_os = "windows")]
pub fn uninstall_background_service() -> Result<()> {
    use std::process::Command;

    let _ = Command::new("schtasks")
        .args(["/End", "/TN", WINDOWS_TASK_NAME])
        .status();
    let _ = Command::new("schtasks")
        .args(["/Delete", "/TN", WINDOWS_TASK_NAME, "/F"])
        .status();
    let _ = std::fs::remove_file(WINDOWS_MARKER_PATH);
    Ok(())
}
