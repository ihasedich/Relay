//! Platform-dispatched tunnel routing, firewall, DNS, and split-tunnel backend.

#[cfg(target_os = "linux")]
pub use crate::routing_linux::{
    apply_firewall_and_split, bring_up_tunnel, cleanup_stale_state, exclude_pid_in_cgroup,
    maintain_tunnel, query_stats, sync_excluded_binaries, teardown_tunnel, DEFAULT_IFACE,
};

#[cfg(target_os = "macos")]
pub use crate::routing_macos::{
    apply_firewall_and_split, bring_up_tunnel, cleanup_stale_state, exclude_pid_in_cgroup,
    maintain_tunnel, query_stats, sync_excluded_binaries, teardown_tunnel, DEFAULT_IFACE,
};

#[cfg(target_os = "windows")]
pub use crate::routing_windows::{
    apply_firewall_and_split, bring_up_tunnel, cleanup_stale_state, exclude_pid_in_cgroup,
    maintain_tunnel, query_stats, sync_excluded_binaries, teardown_tunnel, DEFAULT_IFACE,
};
