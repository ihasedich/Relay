pub mod cidr;
pub mod controller;
pub mod daemon;
pub mod helper;
#[cfg(target_os = "linux")]
pub mod netlink_wg;
pub mod protocol;
pub mod routing;
#[cfg(target_os = "linux")]
pub mod routing_linux;
#[cfg(target_os = "macos")]
pub mod routing_macos;
#[cfg(target_os = "windows")]
pub mod routing_windows;

pub use controller::{install_service_elevated, uninstall_service_elevated, TunnelController};
pub use daemon::{
    install_background_service, is_daemon_available, is_service_installed, run_daemon,
    service_display_name, uninstall_background_service,
};
pub use helper::run_privileged_helper;
pub use protocol::TunnelStats;
