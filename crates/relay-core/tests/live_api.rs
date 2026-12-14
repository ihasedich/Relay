use relay_core::{MullvadClient, PiaClient, Provider, ProviderFilter, ServerCatalog};

#[tokio::test]
async fn live_mullvad_and_pia_catalog_merge_and_pia_tls() {
    let mv = MullvadClient::new().expect("mullvad client");
    let pia = PiaClient::new().expect("pia client");

    let (mv_relays, pia_relays) = tokio::try_join!(mv.fetch_relays(), pia.fetch_relays())
        .expect("fetch live relay lists from Mullvad and PIA");

    assert!(
        mv_relays.len() > 200,
        "Expected >200 Mullvad relays, got {}",
        mv_relays.len()
    );
    assert!(
        pia_relays.len() > 100,
        "Expected >100 PIA relays, got {}",
        pia_relays.len()
    );

    let catalog = ServerCatalog::from_providers(mv_relays, pia_relays);
    let groups = catalog.grouped(ProviderFilter::All, "");
    let dual_provider_countries = groups
        .iter()
        .filter(|g| g.has_mullvad && g.has_pia)
        .count();
    assert!(
        dual_provider_countries >= 35,
        "Expected >=35 shared countries across Mullvad & PIA, got {dual_provider_countries}"
    );

    // Verify PIA's pinned RSA-4096 CA TLS handshake against a live PIA WireGuard gateway.
    // Sending an intentionally invalid token should complete TLS and return PIA's JSON rejection,
    // NOT a certificate/TLS failure, and must NEVER leak the `?pt=` token in error text.
    let sample_pia = catalog
        .relays
        .iter()
        .find(|r| r.provider == Provider::Pia)
        .expect("at least one PIA relay");
    let cn = sample_pia
        .pia_cn
        .as_deref()
        .unwrap_or(&sample_pia.hostname);
    let kp = relay_core::crypto::generate_wg_keypair();
    let err = pia
        .register_wireguard_key("invalid_test_token", sample_pia.ipv4_addr, cn, &kp.public_key)
        .await
        .expect_err("invalid token must be rejected by PIA gateway");

    let msg = format!("{err:#}");
    assert!(
        !msg.contains("invalid_test_token") && !msg.contains("pt="),
        "PIA error message must never leak auth tokens: {msg}"
    );
    assert!(
        msg.contains("PIA /addKey rejected key"),
        "Expected verified TLS response with PIA JSON rejection, instead got: {msg}"
    );
}
