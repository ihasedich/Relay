use multivpn_core::TunnelConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum HelperCommand {
    Connect {
        config: Box<TunnelConfig>,
    },
    Disconnect,
    Stats,
    UpdateSplitTunnel {
        enabled: bool,
        binaries: Vec<String>,
        ips: Vec<String>,
    },
    ExcludePid {
        pid: u32,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HelperResponse {
    Ok {
        #[serde(default)]
        stats: Option<TunnelStats>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TunnelStats {
    pub active: bool,
    pub interface_name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub last_handshake_epoch_secs: u64,
}
