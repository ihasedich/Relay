use proton_srp::{SRPAuth, SRPProofB64, SrpHashVersion};
use relay_core::{
    MullvadClient, PiaClient, ProtonClient, Provider, ProviderFilter, ServerCatalog,
};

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

    let catalog = ServerCatalog::merge(mv_relays, pia_relays, vec![]);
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

#[tokio::test]
async fn live_proton_auth_info_and_pgp_srp_modulus_verification() {
    let proton = ProtonClient::new().expect("proton client");
    let info = proton
        .fetch_auth_info("test")
        .await
        .expect("fetch live Proton /auth/v4/info");

    assert_eq!(info.code, 1000);
    assert!(!info.modulus.is_empty(), "modulus should be non-empty");
    assert!(
        !info.server_ephemeral.is_empty(),
        "server_ephemeral should be non-empty"
    );
    assert!(
        !info.srp_session.is_empty(),
        "srp_session should be non-empty"
    );

    let version = SrpHashVersion::try_from(info.version).expect("valid Proton SRP hash version");
    let auth = SRPAuth::with_pgp(
        Some("test"),
        "dummy-password-for-modulus-check",
        version,
        &info.salt,
        &info.modulus,
        &info.server_ephemeral,
    )
    .expect("proton_srp::SRPAuth::with_pgp must validate Proton's live PGP-signed SRP modulus");

    let proofs: SRPProofB64 = auth
        .generate_proofs()
        .expect("generate SRP proofs from live Proton modulus")
        .into();
    assert!(!proofs.client_ephemeral.is_empty());
    assert!(!proofs.client_proof.is_empty());
    assert!(!proofs.expected_server_proof.is_empty());
}
