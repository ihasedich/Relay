//! Cross-platform persistent background daemon (`relay --daemon`) + 1-click service installer.
//!
//! - **Linux:** `systemd` (`relay.service`) listening on `/run/relay/daemon.sock`
//! - **macOS:** `launchd` (`dev.relayvpn.daemon.plist`) listening on `/var/run/relay/daemon.sock`
//! - **Windows:** Elevated Scheduled Startup Service (`RelayDaemon`) listening on `127.0.0.1:49218`

use crate::helper::TunnelRuntimeState;
use crate::protocol::{HelperCommand, HelperResponse};
use anyhow::{anyhow, Context, Result};
#[cfg(unix)]
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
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
#[cfg(target_os = "macos")]
pub const LAUNCHD_LOG_PATH: &str = "/var/log/relay-daemon.log";
#[cfg(target_os = "macos")]
const MACOS_INSTALL_BIN_PATH: &str = "/usr/local/bin/relay";

#[cfg(target_os = "windows")]
pub const WINDOWS_DAEMON_PORT: u16 = 49218;
#[cfg(target_os = "windows")]
pub const WINDOWS_DAEMON_ADDR: &str = "127.0.0.1:49218";
#[cfg(target_os = "windows")]
const WINDOWS_TASK_NAME: &str = "RelayDaemon";

#[cfg(target_os = "windows")]
fn windows_data_dir() -> std::path::PathBuf {
    let base = std::env::var_os("ProgramData")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\ProgramData"));
    base.join("Relay")
}

#[cfg(target_os = "windows")]
fn windows_marker_path() -> std::path::PathBuf {
    windows_data_dir().join("service.installed")
}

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
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], WINDOWS_DAEMON_PORT));
        std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok()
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
        windows_marker_path().exists()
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
    #[cfg(target_os = "macos")]
    {
        // On macOS, `wheel` (GID 0) only contains root; interactive users belong to `staff` (20)
        // and administrators belong to `admin` (80). Using `staff` lets the desktop GUI connect.
        lookup_group_gid("staff").or_else(|| lookup_group_gid("admin"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        lookup_group_gid("wheel")
            .or_else(|| lookup_group_gid("sudo"))
            .or_else(|| lookup_group_gid("staff"))
    }
}

#[cfg(unix)]
fn configure_socket_permissions(path: &str) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(gid) = resolve_socket_gid() {
        if let Ok(c_path) = std::ffi::CString::new(path) {
            let rc = unsafe { libc::chown(c_path.as_ptr(), 0, gid) };
            if rc == 0 {
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660));
                return;
            }
        }
    }
    // Fail closed (root-only 0600) rather than exposing a privileged control socket world-writable.
    eprintln!(
        "Warning: failed to resolve/assign daemon socket group for {path}; restricting to mode 0600 (set RELAY_SOCKET_GID to grant group access)"
    );
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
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
                            let mut guard = st_inner.lock().unwrap_or_else(|e| e.into_inner());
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

fn spawn_periodic_maintenance(
    state: &Arc<Mutex<TunnelRuntimeState>>,
    maintaining: &Arc<AtomicBool>,
) {
    if maintaining.swap(true, Ordering::AcqRel) {
        return;
    }
    let st = state.clone();
    let flag = maintaining.clone();
    tokio::task::spawn_blocking(move || {
        match st.try_lock() {
            Ok(mut guard) => guard.periodic_maintain(),
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner().periodic_maintain(),
            Err(TryLockError::WouldBlock) => {}
        }
        flag.store(false, Ordering::Release);
    });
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
    // Recover cleanly if a previous daemon exited uncleanly (crash / SIGKILL / power loss)
    crate::routing::cleanup_stale_state();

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
        let maintaining = Arc::new(AtomicBool::new(false));
        let mut sigterm =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        let mut sigint =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
        let mut split_tick = tokio::time::interval(Duration::from_millis(1500));
        split_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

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
                    spawn_periodic_maintenance(&state, &maintaining);
                }
                _ = sigterm.recv() => break,
                _ = sigint.recv() => break,
            }
        }

        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        guard.teardown_if_active();
        let _ = std::fs::remove_file(DAEMON_SOCKET_PATH);
        Ok(())
    })
}

/// Runs the persistent privileged background daemon on Windows (`relay.exe --daemon`).
#[cfg(windows)]
pub fn run_daemon() -> Result<()> {
    use tokio::net::TcpListener;

    crate::routing::cleanup_stale_state();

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
        let maintaining = Arc::new(AtomicBool::new(false));
        let mut maintain_tick = tokio::time::interval(Duration::from_millis(1500));
        maintain_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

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
                _ = maintain_tick.tick() => {
                    spawn_periodic_maintenance(&state, &maintaining);
                }
                _ = tokio::signal::ctrl_c() => break,
            }
        }

        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        guard.teardown_if_active();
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

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Atomically installs the running `relay` binary to `/usr/local/bin/relay` so `launchd`
/// never fails on macOS TCC-protected folders (`~/Downloads`, `~/Desktop`, `~/Documents`)
/// or Apple Silicon code-signature cache invalidation when replacing an existing binary.
#[cfg(target_os = "macos")]
fn install_macos_daemon_binary(current_exe: &Path) -> Result<String> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let target = Path::new(MACOS_INSTALL_BIN_PATH);
    let src_canon = std::fs::canonicalize(current_exe).unwrap_or_else(|_| current_exe.to_path_buf());
    let dst_canon = std::fs::canonicalize(target).ok();

    if dst_canon.as_deref() != Some(src_canon.as_path()) {
        std::fs::create_dir_all("/usr/local/bin")
            .context("Failed to create /usr/local/bin")?;
        let _ = std::fs::set_permissions("/usr/local/bin", std::fs::Permissions::from_mode(0o755));

        let tmp_path = format!("/usr/local/bin/.relay.tmp.{}", std::process::id());
        std::fs::copy(&src_canon, &tmp_path).with_context(|| {
            format!(
                "Failed to copy {} to {tmp_path}",
                src_canon.display()
            )
        })?;
        std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("Failed to chmod {tmp_path}"))?;
        if let Ok(c_tmp) = std::ffi::CString::new(tmp_path.as_str()) {
            unsafe {
                libc::chown(c_tmp.as_ptr(), 0, 0);
            }
        }
        // Best-effort ad-hoc codesign so Apple Silicon never rejects the copied binary
        let _ = Command::new("codesign")
            .args(["--force", "--sign", "-", &tmp_path])
            .output();
        std::fs::rename(&tmp_path, target).with_context(|| {
            let _ = std::fs::remove_file(&tmp_path);
            format!("Failed to install daemon binary to {MACOS_INSTALL_BIN_PATH}")
        })?;
    }

    Ok(MACOS_INSTALL_BIN_PATH.to_string())
}

#[cfg(target_os = "macos")]
fn launchd_service_loaded() -> bool {
    std::process::Command::new("launchctl")
        .args(["print", "system/dev.relayvpn.daemon"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn macos_bootout_and_wait() {
    use std::process::{Command, Stdio};

    let _ = Command::new("launchctl")
        .args(["bootout", "system/dev.relayvpn.daemon"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if Path::new(LAUNCHD_PLIST_PATH).exists() {
        let _ = Command::new("launchctl")
            .args(["bootout", "system", LAUNCHD_PLIST_PATH])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    // `launchctl bootout` completes asynchronously; wait until launchd finishes unloading
    // so the subsequent `bootstrap` does not fail with EIO (error 5) or EINPROGRESS (37).
    for _ in 0..25 {
        if !launchd_service_loaded() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Installs and loads the macOS `launchd` LaunchDaemon (`dev.relayvpn.daemon`).
#[cfg(target_os = "macos")]
pub fn install_background_service() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!("relay --install-service must run as root"));
    }

    let current_exe = std::env::current_exe().context("Failed to determine relay executable path")?;
    let exe_str = install_macos_daemon_binary(&current_exe)?;
    let exe_xml = xml_escape(&exe_str);

    let socket_gid_xml = match resolve_socket_gid() {
        Some(gid) => format!(
            "    <key>RELAY_SOCKET_GID</key>\n    <string>{gid}</string>\n"
        ),
        None => String::new(),
    };

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>dev.relayvpn.daemon</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe_xml}</string>
    <string>--daemon</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>{LAUNCHD_LOG_PATH}</string>
  <key>StandardErrorPath</key>
  <string>{LAUNCHD_LOG_PATH}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
{socket_gid_xml}  </dict>
</dict>
</plist>
"#
    );

    // Unload any previously running instance and clear stale socket before bootstrapping.
    macos_bootout_and_wait();
    let _ = std::fs::remove_file(DAEMON_SOCKET_PATH);
    let _ = std::fs::write(LAUNCHD_LOG_PATH, "");

    std::fs::write(LAUNCHD_PLIST_PATH, plist)
        .with_context(|| format!("Failed to write {LAUNCHD_PLIST_PATH}"))?;

    // launchd strictly requires LaunchDaemon plists to be owned by root:wheel (0:0) with mode 0644.
    std::fs::set_permissions(LAUNCHD_PLIST_PATH, std::fs::Permissions::from_mode(0o644))
        .with_context(|| format!("Failed to set permissions on {LAUNCHD_PLIST_PATH}"))?;
    if let Ok(c_plist) = std::ffi::CString::new(LAUNCHD_PLIST_PATH) {
        unsafe {
            libc::chown(c_plist.as_ptr(), 0, 0);
        }
    }

    // Re-enable in case the service label was previously disabled in launchd overrides.
    let _ = Command::new("launchctl")
        .args(["enable", "system/dev.relayvpn.daemon"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    let mut last_err = String::new();
    let mut bootstrapped = false;
    for attempt in 0..4 {
        let out = Command::new("launchctl")
            .args(["bootstrap", "system", LAUNCHD_PLIST_PATH])
            .output()
            .context("Failed to run launchctl bootstrap")?;
        if out.status.success() || launchd_service_loaded() {
            bootstrapped = true;
            break;
        }
        last_err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if last_err.is_empty() {
            last_err = String::from_utf8_lossy(&out.stdout).trim().to_string();
        }
        if attempt + 1 < 4 {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    if !bootstrapped {
        return Err(anyhow!("launchctl bootstrap failed: {last_err}"));
    }

    // Force an immediate start in case the job was already loaded and idle.
    let _ = Command::new("launchctl")
        .args(["kickstart", "-k", "system/dev.relayvpn.daemon"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    // Wait up to 3s for the daemon to bind its socket so we can surface real startup failures.
    for _ in 0..30 {
        if is_daemon_available() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let log_tail = std::fs::read_to_string(LAUNCHD_LOG_PATH)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match log_tail {
        Some(log) => Err(anyhow!(
            "Background daemon did not start cleanly: {log}"
        )),
        None => Err(anyhow!(
            "Background daemon loaded but did not bind {DAEMON_SOCKET_PATH} (check {LAUNCHD_LOG_PATH})"
        )),
    }
}

/// Unloads and removes the macOS LaunchDaemon.
#[cfg(target_os = "macos")]
pub fn uninstall_background_service() -> Result<()> {
    let euid = unsafe { libc::geteuid() };
    if euid != 0 {
        return Err(anyhow!("relay --uninstall-service must run as root"));
    }

    macos_bootout_and_wait();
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
    let exe_xml = xml_escape(exe_str);

    let data_dir = windows_data_dir();
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("Failed to create {}", data_dir.display()))?;

    // Register via XML so the daemon runs indefinitely (`PT0S`), never stops on laptop battery,
    // and automatically restarts on failure.
    let task_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Relay Privileged WireGuard Tunnel Daemon</Description>
  </RegistrationInfo>
  <Triggers>
    <BootTrigger>
      <Enabled>true</Enabled>
    </BootTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
      <LogonType>ServiceAccount</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>true</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>999</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe_xml}</Command>
      <Arguments>--daemon</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    );

    // Windows schtasks /XML expects UTF-16LE with BOM when encoding="UTF-16".
    let xml_path = data_dir.join("relay-daemon-task.xml");
    let mut utf16_bytes = Vec::with_capacity(2 + task_xml.len() * 2);
    utf16_bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in task_xml.encode_utf16() {
        utf16_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&xml_path, &utf16_bytes)
        .with_context(|| format!("Failed to write {}", xml_path.display()))?;

    let xml_str = xml_path
        .to_str()
        .ok_or_else(|| anyhow!("Task XML path is not valid UTF-8"))?;

    let out = Command::new("schtasks")
        .args(["/Create", "/TN", WINDOWS_TASK_NAME, "/XML", xml_str, "/F"])
        .output()
        .context("Failed to register RelayDaemon scheduled task")?;
    let _ = std::fs::remove_file(&xml_path);
    if !out.status.success() {
        return Err(anyhow!(
            "Failed to install RelayDaemon: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let _ = Command::new("schtasks")
        .args(["/Run", "/TN", WINDOWS_TASK_NAME])
        .status();
    let _ = std::fs::write(windows_marker_path(), "installed\n");
    Ok(())
}

/// Stops and removes the Windows background daemon and tears down any active tunnel.
#[cfg(target_os = "windows")]
pub fn uninstall_background_service() -> Result<()> {
    use std::process::Command;

    let _ = Command::new("schtasks")
        .args(["/End", "/TN", WINDOWS_TASK_NAME])
        .status();
    let _ = Command::new("schtasks")
        .args(["/Delete", "/TN", WINDOWS_TASK_NAME, "/F"])
        .status();
    crate::routing::teardown_tunnel(crate::routing::DEFAULT_IFACE);
    let _ = std::fs::remove_file(windows_marker_path());
    Ok(())
}
