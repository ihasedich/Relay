//! Cross-platform unprivileged GUI-side tunnel controller.
//!
//! Prefers connecting directly to the persistent background daemon (zero password prompts!).
//! Falls back gracefully to an elevated session helper when the service is not installed.

use crate::daemon::is_daemon_available;
use crate::protocol::{HelperCommand, HelperResponse, TunnelStats};
use anyhow::{anyhow, Context, Result};
use relay_core::TunnelConfig;
use std::process::Stdio;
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

    async fn ensure_transport(&mut self) -> Result<&mut BackendTransport> {
        if let Some(BackendTransport::ElevatedHelper(helper)) = &mut self.transport {
            if let Ok(Some(_)) = helper.child.try_wait() {
                self.transport = None;
            }
        }

        if self.transport.is_none() {
            let _ = self.try_connect_daemon().await;

            if self.transport.is_none() {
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
                    let mut c = Command::new(&exe);
                    c.arg("--tunnel-helper");
                    c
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

        self.transport.as_mut().ok_or_else(|| anyhow!("Tunnel backend transport unavailable"))
    }

    async fn send_command_once(&mut self, line: &str) -> Result<(String, bool)> {
        let transport = self.ensure_transport().await?;
        let was_daemon = matches!(transport, BackendTransport::Daemon { .. });
        let mut resp_line = String::new();

        let io_res: Result<usize> = match transport {
            BackendTransport::Daemon { writer, reader } => {
                writer.write_all(line.as_bytes()).await?;
                writer.flush().await?;
                Ok(reader.read_line(&mut resp_line).await?)
            }
            BackendTransport::ElevatedHelper(helper) => {
                helper.stdin.write_all(line.as_bytes()).await?;
                helper.stdin.flush().await?;
                Ok(helper.stdout.read_line(&mut resp_line).await?)
            }
        };

        let n = match io_res {
            Ok(n) => n,
            Err(e) => {
                self.transport = None;
                return Err(anyhow!("Tunnel backend communication error: {e}"));
            }
        };

        if n == 0 {
            self.transport = None;
            return Err(anyhow!(
                "Tunnel backend disconnected (authorization canceled or service stopped)"
            ));
        }

        Ok((resp_line, was_daemon))
    }

    async fn send_command(&mut self, cmd: HelperCommand) -> Result<HelperResponse> {
        let mut line = serde_json::to_string(&cmd)?;
        line.push('\n');

        let was_daemon_before = matches!(self.transport, Some(BackendTransport::Daemon { .. }));
        let resp_line = match self.send_command_once(&line).await {
            Ok((resp, _)) => resp,
            Err(first_err) if was_daemon_before => {
                // If the background daemon restarted or rotated its socket, reconnect once
                // transparently instead of surfacing a spurious disconnect error.
                if self.try_connect_daemon().await {
                    let (resp, _) = self.send_command_once(&line).await?;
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
            .send_command(HelperCommand::Connect {
                config: Box::new(config),
            })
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
        match self.send_command(HelperCommand::Disconnect).await? {
            HelperResponse::Ok { .. } => Ok(()),
            HelperResponse::Error { message } => Err(anyhow!(message)),
        }
    }

    pub async fn stats(&mut self) -> Result<TunnelStats> {
        if self.transport.is_none() && !is_daemon_available() {
            return Ok(TunnelStats::default());
        }
        match self.send_command(HelperCommand::Stats).await? {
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
        match self.send_command(HelperCommand::Status).await? {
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
            .send_command(HelperCommand::UpdateSplitTunnel {
                enabled,
                binaries,
                ips,
            })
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
        match self.send_command(HelperCommand::ExcludePid { pid }).await? {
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
                let _ = helper.child.wait().await;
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
        let ps_cmd = format!(
            "Start-Process -FilePath '{}' -ArgumentList '{}' -Verb RunAs -Wait",
            exe.display(),
            flag
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps_cmd])
            .output()
            .await?;
        if !out.status.success() {
            return Err(anyhow!(
                "Elevated service command failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(())
    }
}
