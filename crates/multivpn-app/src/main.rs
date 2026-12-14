mod app;
mod desktop_apps;
mod theme;
mod views;
mod worker;

use anyhow::Result;
use app::MultiVpnApp;
use multivpn_core::{MullvadClient, PiaClient, ServerCatalog};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();

    // Privileged CLI modes must execute BEFORE any GUI / Wayland / X11 initialization.
    if args.iter().any(|a| a == "--tunnel-helper") {
        return multivpn_tunnel::run_privileged_helper();
    }
    if args.iter().any(|a| a == "--daemon") {
        return multivpn_tunnel::run_daemon();
    }
    if args.iter().any(|a| a == "--install-service") {
        return multivpn_tunnel::install_systemd_service();
    }
    if args.iter().any(|a| a == "--uninstall-service") {
        return multivpn_tunnel::uninstall_systemd_service();
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "MultiVPN — Unified Mullvad + Private Internet Access WireGuard Client\n\n\
             USAGE:\n\
               multivpn                     Launch the obsidian desktop UI\n\
               multivpn --list-servers      Fetch & print live Mullvad + PIA relay summary\n\
               multivpn --daemon            Run persistent privileged daemon (systemd)\n\
               multivpn --install-service   Install & enable multivpn.service (root)\n\
               multivpn --uninstall-service Remove multivpn.service (root)\n\
               multivpn --tunnel-helper     Internal ephemeral tunnel helper (root)\n"
        );
        return Ok(());
    }

    if args.iter().any(|a| a == "--list-servers") {
        let rt = tokio::runtime::Runtime::new()?;
        return rt.block_on(async {
            let mv = MullvadClient::new()?;
            let pia = PiaClient::new()?;
            let (mv_relays, pia_relays) = tokio::try_join!(mv.fetch_relays(), pia.fetch_relays())?;
            let catalog = ServerCatalog::from_providers(mv_relays, pia_relays);
            let groups = catalog.grouped(multivpn_core::ProviderFilter::All, "");
            println!(
                "Loaded {} total WireGuard servers ({} Mullvad, {} PIA) across {} countries:",
                catalog.total_count(),
                catalog.mullvad_count,
                catalog.pia_count,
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

    // Mullvad-inspired compact default portrait size (360 x 630), freely resizable to any size
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MultiVPN")
            .with_inner_size([360.0, 630.0])
            .with_min_inner_size([320.0, 520.0])
            .with_resizable(true),
        ..Default::default()
    };

    eframe::run_native(
        "MultiVPN",
        native_options,
        Box::new(|cc| Ok(Box::new(MultiVpnApp::new(cc)))),
    )
    .map_err(|e| anyhow::anyhow!("GUI error: {e}"))?;

    Ok(())
}
