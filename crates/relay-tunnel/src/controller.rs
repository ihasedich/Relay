//! Cross-platform unprivileged GUI-side tunnel controller.
//!
//! Prefers connecting directly to the persistent background daemon (zero password prompts!).
//! Falls back gracefully to an elevated session helper when the service is not installed.

use crate::daemon::is_daemon_available;
use crate::protocol::{HelperCommand, HelperResponse, TunnelStats};
use anyhow::{anyhow, Context, Result};
use relay_core::TunnelConfig;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

#[cfg(unix)]
use crate::daemon::DAEMON_SOCKET_PATH;
#[cfg(unix)]
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
#[cfg(unix)]
use tokio::net::UnixStream;

#[cfg(windows)]
use crate::daemon::WINDOWS_DAEMON_ADDR;
#[cfg(windows)]
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
#[cfg(windows)]
use tokio::net::TcpStream;

struct ElevatedHelperTransport {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

enum BackendTransport {
    Daemon {
        writer: OwnedWriteHalf,
        reader: BufReader<OwnedReadHalf>,
    },
    ElevatedHelper(Box<ElevatedHelperTransport>),
}

/// Ensures an in-flight transport is discarded rather than left half-read/desynchronized
/// if an I/O error occurs or the enclosing async future is cancelled/aborted mid-request.
struct TransportGuard<'a> {
    slot: &'a mut Option<BackendTransport>,
    transport: Option<BackendTransport>,
}

impl<'a> TransportGuard<'a> {
    fn take(slot: &'a mut Option<BackendTransport>) -> Option<Self> {
        let transport = slot.take()?;
        Some(Self {
            slot,
            transport: Some(transport),
        })
    }

    fn as_mut(&mut self) -> &mut BackendTransport {
        self.transport.as_mut().expect("transport present")
    }

    fn commit(mut self) {
        *self.slot = self.transport.take();
    }
}

impl Drop for TransportGuard<'_> {
    fn drop(&mut self) {
        drop(self.transport.take());
    }
}

pub struct TunnelController {
    transport: Option<BackendTransport>,
}

impl Default for TunnelController {
    fn default() -> Self {
        Self::new()
    }
}

impl TunnelController {
    pub fn new() -> Self {
        Self { transport: None }
    }

    pub fn is_using_daemon(&self) -> bool {
        matches!(self.transport, Some(BackendTransport::Daemon { .. })) || is_daemon_available()
    }

    async fn try_connect_daemon(&mut self) -> bool {
        #[cfg(unix)]
        if let Ok(stream) = UnixStream::connect(DAEMON_SOCKET_PATH).await {
            let (read_half, write_half) = stream.into_split();
            self.transport = Some(BackendTransport::Daemon {
                writer: write_half,
                reader: BufReader::new(read_half),
            });
            return true;
        }

        #[cfg(windows)]
        if let Ok(stream) = TcpStream::connect(WINDOWS_DAEMON_ADDR).await {
            let (read_half, write_half) = stream.into_split();
            self.transport = Some(BackendTransport::Daemon {
                writer: write_half,
                reader: BufReader::new(read_half),
            });
            return true;
        }

        false
    }

    async fn ensure_transport(&mut self, allow_spawn_helper: bool) -> Result<()> {
        if let Some(BackendTransport::ElevatedHelper(helper)) = &mut self.transport {
            if let Ok(Some(_)) = helper.child.try_wait() {
                self.transport = None;
            }
        }

        if self.transport.is_none() {
            let _ = self.try_connect_daemon().await;

            if self.transport.is_none() {
                if !allow_spawn_helper {
                    return Err(anyhow!("Tunnel backend daemon is not running"));
                }

                let exe = std::env::current_exe()
                    .context("Failed to determine current relay executable path")?;

                #[cfg(target_os = "linux")]
                let mut cmd = {
                    let is_root = unsafe { libc::geteuid() } == 0;
                    if is_root {
                        let mut c = Command::new(&exe);
                        c.arg("--tunnel-helper");
                        c
                    } else {
                        let mut c = Command::new("pkexec");
                        c.arg(&exe).arg("--tunnel-helper");
                        c
                    }
                };

                #[cfg(target_os = "macos")]
                let mut cmd = {
                    let is_root = unsafe { libc::geteuid() } == 0;
                    if is_root {
                        let mut c = Command::new(&exe);
                        c.arg("--tunnel-helper");
                        c
                    } else {
                        return Err(anyhow!(
                            "Install the background service in Settings (1-click) to connect on macOS without repeated prompts."
                        ));
                    }
                };

                #[cfg(target_os = "windows")]
                let mut cmd = {
                    let is_admin = Command::new("net")
                        .arg("session")
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .await
                        .is_ok_and(|s| s.success());
                    if is_admin {
                        let mut c = Command::new(&exe);
                        c.arg("--tunnel-helper");
                        c
                    } else {
                        return Err(anyhow!(
                            "Install the background service in Settings (1-click) to connect on Windows without UAC prompts."
                        ));
                    }
                };

                cmd.stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::inherit())
                    .kill_on_drop(true);

                let mut child = cmd.spawn().with_context(|| {
                    "Failed to launch privileged Relay tunnel helper (install the background service in Settings for zero-prompt operation)"
                })?;

                let stdin = child
                    .stdin
                    .take()
                    .ok_or_else(|| anyhow!("Helper stdin unavailable"))?;
                let stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| anyhow!("Helper stdout unavailable"))?;

                self.transport = Some(BackendTransport::ElevatedHelper(Box::new(
                    ElevatedHelperTransport {
                        child,
                        stdin,
                        stdout: BufReader::new(stdout),
                    },
                )));
            }
        }

        if self.transport.is_some() {
            Ok(())
        } else {
            Err(anyhow!("Tunnel backend transport unavailable"))
        }
    }

    async fn send_command_once(
        &mut self,
        line: &str,
        allow_spawn_helper: bool,
    ) -> Result<(String, bool)> {
        self.ensure_transport(allow_spawn_helper).await?;
        let mut guard = TransportGuard::take(&mut self.transport)
            .ok_or_else(|| anyhow!("Tunnel backend transport unavailable"))?;
        let was_daemon = matches!(guard.as_mut(), BackendTransport::Daemon { .. });
        let mut resp_line = String::new();

        let io_res: std::io::Result<usize> = async {
            match guard.as_mut() {
                BackendTransport::Daemon { writer, reader } => {
                    writer.write_all(line.as_bytes()).await?;
                    writer.flush().await?;
                    reader.read_line(&mut resp_line).await
                }
                BackendTransport::ElevatedHelper(helper) => {
                    helper.stdin.write_all(line.as_bytes()).await?;
                    helper.stdin.flush().await?;
                    helper.stdout.read_line(&mut resp_line).await
                }
            }
        }
        .await;

        let n = match io_res {
            Ok(n) => n,
            Err(e) => {
                // `guard` drops without commit(), clearing `self.transport`.
                return Err(anyhow!("Tunnel backend communication error: {e}"));
            }
        };

        if n == 0 {
            return Err(anyhow!(
                "Tunnel backend disconnected (authorization canceled or service stopped)"
            ));
        }

        guard.commit();
        Ok((resp_line, was_daemon))
    }

    async fn send_command(
        &mut self,
        cmd: HelperCommand,
        allow_spawn_helper: bool,
    ) -> Result<HelperResponse> {
        let mut line = serde_json::to_string(&cmd)?;
        line.push('\n');

        let was_daemon_before = matches!(self.transport, Some(BackendTransport::Daemon { .. }));
        let resp_line = match self.send_command_once(&line, allow_spawn_helper).await {
            Ok((resp, _)) => resp,
            Err(first_err) if was_daemon_before => {
                // If the background daemon restarted or rotated its socket, reconnect once
                // transparently instead of surfacing a spurious disconnect error.
                if self.try_connect_daemon().await {
                    let (resp, _) = self.send_command_once(&line, false).await?;
                    resp
                } else {
                    return Err(first_err);
                }
            }
            Err(e) => return Err(e),
        };

        let resp: HelperResponse = serde_json::from_str(resp_line.trim())
            .with_context(|| format!("Invalid response from tunnel backend: {}", resp_line.trim()))?;
        Ok(resp)
    }

    pub async fn connect(&mut self, config: TunnelConfig) -> Result<TunnelStats> {
        match self
            .send_command(
                HelperCommand::Connect {
                    config: Box::new(config),
                },
                true,
            )
            .await?
        {
            HelperResponse::Ok { stats, .. } => Ok(stats.unwrap_or_default()),
            HelperResponse::Error { message } => Err(anyhow!(message)),
        }
    }

    pub async fn disconnect(&mut self) -> Result<()> {
        if self.transport.is_none() && !is_daemon_available() {
            return Ok(());
        }
        match self.send_command(HelperCommand::Disconnect, false).await? {
            HelperResponse::Ok { .. } => Ok(()),
            HelperResponse::Error { message } => Err(anyhow!(message)),
        }
    }

    pub async fn stats(&mut self) -> Result<TunnelStats> {
        if self.transport.is_none() && !is_daemon_available() {
            return Ok(TunnelStats::default());
        }
        match self.send_command(HelperCommand::Stats, false).await? {
            HelperResponse::Ok { stats, .. } => Ok(stats.unwrap_or_default()),
            HelperResponse::Error { message } => Err(anyhow!(message)),
        }
    }

    /// Queries an already-running background daemon for an active tunnel session so a freshly
    /// launched GUI can reattach instead of showing Disconnected. Gracefully returns `Ok(None)`
    /// when no daemon is running or when talking to an older daemon that predates `Status`.
    pub async fn status(&mut self) -> Result<Option<(TunnelConfig, TunnelStats)>> {
        if self.transport.is_none() && !is_daemon_available() {
            return Ok(None);
        }
        match self.send_command(HelperCommand::Status, false).await? {
            HelperResponse::Ok {
                stats: Some(stats),
                config: Some(cfg),
            } if stats.active => Ok(Some((*cfg, stats))),
            HelperResponse::Ok { .. } | HelperResponse::Error { .. } => Ok(None),
        }
    }

    pub async fn update_split_tunnel(
        &mut self,
        enabled: bool,
        binaries: Vec<String>,
        ips: Vec<String>,
    ) -> Result<()> {
        if self.transport.is_none() && !is_daemon_available() {
            return Ok(());
        }
        match self
            .send_command(
                HelperCommand::UpdateSplitTunnel {
                    enabled,
                    binaries,
                    ips,
                },
                false,
            )
            .await?
        {
            HelperResponse::Ok { .. } => Ok(()),
            HelperResponse::Error { message } => Err(anyhow!(message)),
        }
    }

    pub async fn exclude_pid(&mut self, pid: u32) -> Result<()> {
        if self.transport.is_none() && !is_daemon_available() {
            return Ok(());
        }
        match self
            .send_command(HelperCommand::ExcludePid { pid }, false)
            .await?
        {
            HelperResponse::Ok { .. } => Ok(()),
            HelperResponse::Error { message } => Err(anyhow!(message)),
        }
    }

    pub async fn reset_transport(&mut self) {
        if let Some(BackendTransport::ElevatedHelper(mut helper)) = self.transport.take() {
            let _ = helper.child.kill().await;
        }
        self.transport = None;
    }

    pub async fn shutdown(&mut self) {
        match self.transport.take() {
            Some(BackendTransport::ElevatedHelper(mut helper)) => {
                if let Ok(mut line) = serde_json::to_string(&HelperCommand::Shutdown) {
                    line.push('\n');
                    let _ = helper.stdin.write_all(line.as_bytes()).await;
                    let _ = helper.stdin.flush().await;
                }
                drop(helper.stdin);
                if tokio::time::timeout(Duration::from_secs(2), helper.child.wait())
                    .await
                    .is_err()
                {
                    let _ = helper.child.kill().await;
                    let _ = helper.child.wait().await;
                }
            }
            Some(BackendTransport::Daemon { .. }) | None => {}
        }
    }
}

/// Elevates once to install the persistent background service (Linux `pkexec`, macOS `osascript`, Windows UAC).
pub async fn install_service_elevated() -> Result<()> {
    run_elevated_flag("--install-service").await
}

/// Elevates once to uninstall the persistent background service.
pub async fn uninstall_service_elevated() -> Result<()> {
    run_elevated_flag("--uninstall-service").await
}

async fn run_elevated_flag(flag: &str) -> Result<()> {
    let exe = std::env::current_exe().context("Failed to determine current relay executable path")?;

    #[cfg(target_os = "linux")]
    {
        let is_root = unsafe { libc::geteuid() } == 0;
        let out = if is_root {
            Command::new(&exe).arg(flag).output().await?
        } else {
            Command::new("pkexec").arg(&exe).arg(flag).output().await?
        };
        if !out.status.success() {
            return Err(anyhow!(
                "Service command failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let is_root = unsafe { libc::geteuid() } == 0;
        let out = if is_root {
            Command::new(&exe).arg(flag).output().await?
        } else {
            let sh_escaped = exe.display().to_string().replace('\'', "'\\''");
            let cmd_str = format!("'{sh_escaped}' {flag}");
            let as_escaped = cmd_str.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!("do shell script \"{as_escaped}\" with administrator privileges");
            Command::new("osascript")
                .args(["-e", &script])
                .output()
                .await?
        };
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if !stderr.is_empty() { stderr } else { stdout };
            return Err(anyhow!("Service command failed: {detail}"));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let exe_escaped = exe.display().to_string().replace('\'', "''");
        let flag_escaped = flag.replace('\'', "''");
        let ps_cmd = format!(
            "$p = Start-Process -FilePath '{exe_escaped}' -ArgumentList '{flag_escaped}' -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps_cmd])
            .output()
            .await?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let detail = if stderr.is_empty() {
                format!("exit status {}", out.status)
            } else {
                stderr
            };
            return Err(anyhow!("Elevated service command failed: {detail}"));
        }
        Ok(())
    }
}
