mod app;
mod desktop_apps;
mod theme;
mod views;
mod worker;

use anyhow::Result;
use app::RelayApp;
use relay_core::{MullvadClient, PiaClient, ServerCatalog, StateStore};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();

    // Privileged CLI modes must execute BEFORE any GUI / Wayland / X11 initialization.
    if args.iter().any(|a| a == "--tunnel-helper") {
        return relay_tunnel::run_privileged_helper();
    }
    if args.iter().any(|a| a == "--daemon") {
        return relay_tunnel::run_daemon();
    }
    if args.iter().any(|a| a == "--install-service") {
        return relay_tunnel::install_background_service();
    }
    if args.iter().any(|a| a == "--uninstall-service") {
        return relay_tunnel::uninstall_background_service();
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        let svc = relay_tunnel::service_display_name();
        println!(
            "Relay — Unified Mullvad + Private Internet Access + Proton VPN WireGuard Client\n\n\
             USAGE:\n\
               relay                     Launch the obsidian desktop UI\n\
               relay --list-servers      Fetch & print live Mullvad + PIA relay summary (Proton loads after login)\n\
               relay --daemon            Run persistent privileged background daemon\n\
               relay --install-service   Install & start {svc} (admin/root)\n\
               relay --uninstall-service Remove {svc} (admin/root)\n\
               relay --tunnel-helper     Internal ephemeral tunnel helper (admin/root)\n"
        );
        return Ok(());
    }

    if args.iter().any(|a| a == "--list-servers") {
        let rt = tokio::runtime::Runtime::new()?;
        return rt.block_on(async {
            let mv = MullvadClient::new()?;
            let pia = PiaClient::new()?;
            let (mv_relays, pia_relays) = tokio::try_join!(mv.fetch_relays(), pia.fetch_relays())?;
            let catalog = ServerCatalog::merge(mv_relays, pia_relays, vec![]);
            let groups = catalog.grouped(relay_core::ProviderFilter::All, "");
            println!(
                "Loaded {} total WireGuard servers ({} Mullvad, {} PIA, {} Proton) across {} countries:",
                catalog.total_count(),
                catalog.mullvad_count,
                catalog.pia_count,
                catalog.proton_count,
                groups.len()
            );
            for g in &groups {
                let mut providers = Vec::new();
                if g.has_mullvad {
                    providers.push("Mullvad");
                }
                if g.has_pia {
                    providers.push("PIA");
                }
                if g.has_proton {
                    providers.push("Proton");
                }
                println!(
                    "  [{:<2}] {:<24} {:>3} servers  ({})",
                    g.country_code,
                    g.country_name,
                    g.total_relays,
                    providers.join(" + ")
                );
            }
            Ok(())
        });
    }

    let store = StateStore::default_location().unwrap_or_else(|_| {
        StateStore::at_path(std::env::temp_dir().join("relay-state.json"))
    });
    let persisted = match store.load() {
        Ok(state) => state,
        Err(err) => {
            if let Some(backup) = store.backup_corrupt() {
                tracing::error!(
                    "Failed to parse {}; backed up corrupt state to {}: {err:#}",
                    store.path().display(),
                    backup.display()
                );
            } else {
                tracing::error!("Failed to load {}: {err:#}", store.path().display());
            }
            Default::default()
        }
    };

    let icon = theme::logo_icon(&persisted.settings);

    // Compact portrait default (360 x 630), freely resizable & centered at any width
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Relay")
            .with_app_id("relay")
            .with_icon(icon.clone())
            .with_decorations(!persisted.settings.hide_title_bar)
            .with_inner_size([360.0, 630.0])
            .with_min_inner_size([320.0, 520.0])
            .with_resizable(true),
        ..Default::default()
    };

    eframe::run_native(
        "Relay",
        native_options,
        Box::new(move |cc| Ok(Box::new(RelayApp::new(cc, store, persisted, &icon)))),
    )
    .map_err(|e| anyhow::anyhow!("GUI error: {e}"))?;

    Ok(())
}
