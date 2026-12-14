//! Unprivileged GUI-side tunnel controller.
//!
//! Prefers connecting directly to the persistent systemd daemon at `/run/multivpn/daemon.sock`
//! (ZERO password prompts!). If the daemon is not installed yet, gracefully falls back to
//! spawning `pkexec multivpn --tunnel-helper` once per session.

use crate::daemon::{DAEMON_SOCKET_PATH, is_daemon_available};
use crate::protocol::{HelperCommand, HelperResponse, TunnelStats};
use anyhow::{anyhow, Context, Result};
use multivpn_core::TunnelConfig;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::UnixStream;
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

enum BackendTransport {
    Daemon {
        writer: OwnedWriteHalf,
        reader: BufReader<OwnedReadHalf>,
    },
    PkexecHelper {
        child: Child,
        stdin: ChildStdin,
        stdout: BufReader<ChildStdout>,
    },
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

    async fn ensure_transport(&mut self) -> Result<&mut BackendTransport> {
        // Check if existing pkexec helper exited unexpectedly
        if let Some(BackendTransport::PkexecHelper { child, .. }) = &mut self.transport {
            if let Ok(Some(_)) = child.try_wait() {
                self.transport = None;
            }
        }

        // If we were using pkexec helper or had nothing, check if daemon is now available
        if self.transport.is_none() {
            if let Ok(stream) = UnixStream::connect(DAEMON_SOCKET_PATH).await {
                let (read_half, write_half) = stream.into_split();
                self.transport = Some(BackendTransport::Daemon {
                    writer: write_half,
                    reader: BufReader::new(read_half),
                });
            } else {
                let exe = std::env::current_exe()
                    .context("Failed to determine current multivpn executable path")?;
                let is_root = unsafe { libc::geteuid() } == 0;

                let mut cmd = if is_root {
                    let mut c = Command::new(&exe);
                    c.arg("--tunnel-helper");
                    c
                } else {
                    let mut c = Command::new("pkexec");
                    c.arg(&exe).arg("--tunnel-helper");
                    c
                };

                cmd.stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::inherit())
                    .kill_on_drop(true);

                let mut child = cmd.spawn().with_context(|| {
                    if is_root {
                        format!("Failed to spawn {} --tunnel-helper", exe.display())
                    } else {
                        "Failed to launch pkexec for privileged VPN tunnel helper (is polkit installed?)".to_string()
                    }
                })?;

                let stdin = child
                    .stdin
                    .take()
                    .ok_or_else(|| anyhow!("Helper stdin unavailable"))?;
                let stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| anyhow!("Helper stdout unavailable"))?;

                self.transport = Some(BackendTransport::PkexecHelper {
                    child,
                    stdin,
                    stdout: BufReader::new(stdout),
                });
            }
        }

        Ok(self.transport.as_mut().unwrap())
    }

    async fn send_command(&mut self, cmd: HelperCommand) -> Result<HelperResponse> {
        let mut line = serde_json::to_string(&cmd)?;
        line.push('\n');

        let transport = self.ensure_transport().await?;
        let mut resp_line = String::new();

        let io_res: Result<usize> = match transport {
            BackendTransport::Daemon { writer, reader } => {
                writer.write_all(line.as_bytes()).await?;
                writer.flush().await?;
                Ok(reader.read_line(&mut resp_line).await?)
            }
            BackendTransport::PkexecHelper { stdin, stdout, .. } => {
                stdin.write_all(line.as_bytes()).await?;
                stdin.flush().await?;
                Ok(stdout.read_line(&mut resp_line).await?)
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
            HelperResponse::Ok { stats } => Ok(stats.unwrap_or_default()),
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
            HelperResponse::Ok { stats } => Ok(stats.unwrap_or_default()),
            HelperResponse::Error { message } => Err(anyhow!(message)),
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

    /// Resets any cached transport (e.g. after installing or uninstalling the systemd daemon).
    pub async fn reset_transport(&mut self) {
        if let Some(BackendTransport::PkexecHelper { mut child, .. }) = self.transport.take() {
            let _ = child.kill().await;
        }
        self.transport = None;
    }

    pub async fn shutdown(&mut self) {
        match self.transport.take() {
            Some(BackendTransport::PkexecHelper {
                mut child,
                mut stdin,
                ..
            }) => {
                if let Ok(mut line) = serde_json::to_string(&HelperCommand::Shutdown) {
                    line.push('\n');
                    let _ = stdin.write_all(line.as_bytes()).await;
                    let _ = stdin.flush().await;
                }
                let _ = child.wait().await;
            }
            Some(BackendTransport::Daemon { .. }) => {
                // Keep the persistent systemd daemon running cleanly across GUI exits!
            }
            None => {}
        }
    }
}

/// Invokes `pkexec <current_exe> --install-service` once to set up the passwordless systemd daemon.
pub async fn install_service_via_pkexec() -> Result<()> {
    let exe = std::env::current_exe()
        .context("Failed to determine current multivpn executable path")?;
    let is_root = unsafe { libc::geteuid() } == 0;
    let out = if is_root {
        Command::new(&exe).arg("--install-service").output().await?
    } else {
        Command::new("pkexec")
            .arg(&exe)
            .arg("--install-service")
            .output()
            .await?
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(anyhow!(
            "Service install failed: {}{}",
            stderr.trim(),
            if stdout.trim().is_empty() {
                String::new()
            } else {
                format!(" {}", stdout.trim())
            }
        ));
    }
    Ok(())
}

/// Invokes `pkexec <current_exe> --uninstall-service` to remove the systemd daemon.
pub async fn uninstall_service_via_pkexec() -> Result<()> {
    let exe = std::env::current_exe()
        .context("Failed to determine current multivpn executable path")?;
    let is_root = unsafe { libc::geteuid() } == 0;
    let out = if is_root {
        Command::new(&exe)
            .arg("--uninstall-service")
            .output()
            .await?
    } else {
        Command::new("pkexec")
            .arg(&exe)
            .arg("--uninstall-service")
            .output()
            .await?
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!("Service uninstall failed: {}", stderr.trim()));
    }
    Ok(())
}
