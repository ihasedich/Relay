pub mod controller;
pub mod daemon;
pub mod helper;
pub mod netlink_wg;
pub mod protocol;
pub mod routing;

pub use controller::{install_service_via_pkexec, uninstall_service_via_pkexec, TunnelController};
pub use daemon::{
    install_systemd_service, is_daemon_available, is_service_installed, run_daemon,
    uninstall_systemd_service,
};
pub use helper::run_privileged_helper;
pub use protocol::TunnelStats;
