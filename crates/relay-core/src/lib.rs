/// Canonical HTTP User-Agent derived from the crate version.
pub const APP_USER_AGENT: &str = concat!("Relay/", env!("CARGO_PKG_VERSION"));

pub mod catalog;
pub mod crypto;
pub mod ip_check;
pub mod models;
pub mod mullvad;
pub mod pia;
pub mod ping;
pub mod proton;
pub mod store;

pub use catalog::{country_centroid, CityGroup, CountryGroup, ServerCatalog};
pub use crypto::{generate_proton_keypair, ProtonKeyPair};
pub use ip_check::fetch_public_exit_ip;
pub use models::*;
pub use mullvad::MullvadClient;
pub use pia::PiaClient;
pub use ping::{
    probe_relays_batch, probe_relays_min_rtt, select_backup_targets, select_representative_targets,
};
pub use proton::{ProtonAuthInfo, ProtonClient};
pub use store::StateStore;
