//! Unit and wire-contract tests for `qris_listener`.

use super::*;

#[test]
fn test_dto_camel_case_serialization() {
    let status = QrisListenerStatusDto {
        is_supported: true,
        is_enabled: true,
        is_connected: true,
        platform: "android".to_string(),
    };

    let json = serde_json::to_string(&status).unwrap();
    assert!(json.contains("\"isSupported\":true"));
    assert!(json.contains("\"isEnabled\":true"));
    assert!(json.contains("\"isConnected\":true"));
    assert!(json.contains("\"platform\":\"android\""));

    let payment = QrisRecentPaymentDto {
        provider: "BCA".to_string(),
        amount_minor: 75_000,
        amount_formatted: "Rp 75.000".to_string(),
        raw_text: "QRIS Masuk: Rp 75.000".to_string(),
        package_name: "com.bca".to_string(),
        timestamp_ms: 1726400000000,
        sender_name: Some("BUDI".to_string()),
    };

    let p_json = serde_json::to_string(&payment).unwrap();
    assert!(p_json.contains("\"provider\":\"BCA\""));
    assert!(p_json.contains("\"amountMinor\":75000"));
    assert!(p_json.contains("\"amountFormatted\":\"Rp 75.000\""));
    assert!(p_json.contains("\"senderName\":\"BUDI\""));
    assert!(p_json.contains("\"timestampMs\":1726400000000"));
}

#[test]
fn test_conversion_from_bank_notification() {
    let notif = qris_core::parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 125.000 dari CITRA 15/09 10:00:00",
        1726400000000,
    )
    .expect("should parse");

    let dto: QrisRecentPaymentDto = notif.into();
    assert_eq!(dto.provider, "BCA");
    assert_eq!(dto.amount_minor, 125_000);
    assert_eq!(dto.amount_formatted, "Rp 125.000");
    assert_eq!(dto.sender_name.as_deref(), Some("CITRA"));
    assert_eq!(dto.package_name, "com.bca");
    assert_eq!(dto.timestamp_ms, 1726400000000);
}

#[test]
fn test_simulate_args_parsing() {
    let args = SimulateQrisNotificationArgs {
        package_name: Some("id.bmri.livin".to_string()),
        title: Some("Livin' by Mandiri".to_string()),
        text: "Pembayaran QRIS masuk sebesar Rp 50.000 berhasil diterima.".to_string(),
        timestamp_ms: Some(1726400000000),
    };

    let parsed = qris_core::parse_notification(
        args.package_name.as_deref().unwrap_or("com.bca"),
        args.title.as_deref(),
        &args.text,
        args.timestamp_ms.unwrap_or(0),
    )
    .expect("should parse simulation");

    let dto: QrisRecentPaymentDto = parsed.into();
    assert_eq!(dto.provider, "Mandiri");
    assert_eq!(dto.amount_minor, 50_000);
    assert_eq!(dto.package_name, "id.bmri.livin");
}

#[test]
fn simulation_is_refused_when_simulation_disabled() {
    // Release builds pass allow_simulation=false.
    assert!(ensure_simulation_allowed(false).is_err());
    assert!(ensure_simulation_allowed(true).is_ok());
}

// ── low15: scoped listener status + simulation refusals ─────────────

use crate::testing::TestBridge as Low15TestBridge;

fn low15_sim_args(
    package_name: Option<&str>,
    title: Option<&str>,
    text: &str,
    timestamp_ms: Option<u64>,
) -> SimulateQrisNotificationArgs {
    SimulateQrisNotificationArgs {
        package_name: package_name.map(str::to_string),
        title: title.map(str::to_string),
        text: text.to_string(),
        timestamp_ms,
    }
}

#[tokio::test]
async fn low15_listener_status_scoped_shape_and_refusals() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let view_token = tb
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    let ctx = tb.ctx();

    let status = get_qris_listener_status_scoped(&ctx, &token).await.unwrap();
    let is_android = cfg!(target_os = "android");
    assert_eq!(status.is_supported, is_android);
    assert_eq!(status.is_enabled, is_android);
    assert_eq!(status.is_connected, is_android);
    assert_eq!(
        status.platform,
        if is_android { "android" } else { "desktop" }
    );

    assert!(matches!(
        get_qris_listener_status_scoped(&ctx, "low15-no-such-session").await,
        Err(BridgeError::InvalidSession)
    ));
    let err = get_qris_listener_status_scoped(&ctx, &view_token)
        .await
        .expect_err("sales:view must not read listener status");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn low15_simulate_scoped_parses_defaults_and_explicit_package() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let ctx = tb.ctx();

    // Simulation is a debug-only door (`ensure_simulation_allowed` is
    // passed `cfg!(debug_assertions)`): it emits the same payment event
    // as a real bank push, so release must refuse it outright. Fork at
    // runtime on the same predicate and pin the refusal in release --
    // asserting only the debug arm turned the release-profile CI job red.
    if cfg!(debug_assertions) {
        // Defaults: package falls back to com.bca, explicit timestamp is kept.
        let dto = simulate_qris_notification_scoped(
            &ctx,
            &token,
            low15_sim_args(
                None,
                None,
                "QRIS Masuk: Rp 75.000 dari BUDI 15/09 10:00:00",
                Some(1_726_400_000_000),
            ),
        )
        .await
        .unwrap()
        .expect("default-package BCA notification must parse");
        assert_eq!(dto.provider, "BCA");
        assert_eq!(dto.package_name, "com.bca");
        assert_eq!(dto.amount_minor, 75_000);
        assert_eq!(dto.amount_formatted, "Rp 75.000");
        assert_eq!(dto.sender_name.as_deref(), Some("BUDI"));
        assert_eq!(dto.timestamp_ms, 1_726_400_000_000);

        // Explicit package + title, no timestamp: stamped with system time.
        let dto = simulate_qris_notification_scoped(
            &ctx,
            &token,
            low15_sim_args(
                Some("id.bmri.livin"),
                Some("Livin' by Mandiri"),
                "Pembayaran QRIS masuk sebesar Rp 50.000 berhasil diterima.",
                None,
            ),
        )
        .await
        .unwrap()
        .expect("explicit Mandiri notification must parse");
        assert_eq!(dto.provider, "Mandiri");
        assert_eq!(dto.package_name, "id.bmri.livin");
        assert_eq!(dto.amount_minor, 50_000);
        assert!(dto.timestamp_ms > 0, "missing timestamp must be stamped");
    } else {
        let err = simulate_qris_notification_scoped(
            &ctx,
            &token,
            low15_sim_args(
                None,
                None,
                "QRIS Masuk: Rp 75.000 dari BUDI 15/09 10:00:00",
                Some(1_726_400_000_000),
            ),
        )
        .await
        .expect_err("simulation must be refused in a release build");
        assert!(
            matches!(&err, BridgeError::Invalid(message) if message.contains("simulation is disabled in release builds")),
            "got {err:?}"
        );
    }
}

#[tokio::test]
async fn low15_simulate_scoped_refuses_untrusted_or_unparseable() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let view_token = tb
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    let ctx = tb.ctx();
    let valid_text = "QRIS Masuk: Rp 75.000 dari BUDI";

    // Same debug-only simulation door as the sibling case: in release
    // every simulate call is refused before parsing, which is a stronger
    // refusal than the parse-level `None` the debug arm pins. The authz
    // tail below is common to both profiles (authz runs first).
    if cfg!(debug_assertions) {
        // Spoofed package: a prefix lookalike must never inherit BCA trust.
        let parsed = simulate_qris_notification_scoped(
            &ctx,
            &token,
            low15_sim_args(Some("com.bca.evil"), None, valid_text, Some(1)),
        )
        .await
        .unwrap();
        assert!(
            parsed.is_none(),
            "spoofed package must not parse as payment"
        );

        // Outgoing-debit wording from the real bank package is not a payment.
        let parsed = simulate_qris_notification_scoped(
            &ctx,
            &token,
            low15_sim_args(
                Some("com.bca"),
                None,
                "Transfer keluar QRIS Rp 75.000 berhasil",
                Some(1),
            ),
        )
        .await
        .unwrap();
        assert!(parsed.is_none(), "debit notification must not parse");

        // Zero amount and empty text carry no payment to confirm.
        for text in ["QRIS Masuk: Rp 0 dari BUDI", "", "promo cashback menanti"] {
            let parsed = simulate_qris_notification_scoped(
                &ctx,
                &token,
                low15_sim_args(None, None, text, Some(1)),
            )
            .await
            .unwrap();
            assert!(parsed.is_none(), "{text:?} must not parse as payment");
        }
    } else {
        for (package, text) in [
            (Some("com.bca.evil"), valid_text),
            (Some("com.bca"), "Transfer keluar QRIS Rp 75.000 berhasil"),
            (None, valid_text),
        ] {
            let err = simulate_qris_notification_scoped(
                &ctx,
                &token,
                low15_sim_args(package, None, text, Some(1)),
            )
            .await
            .expect_err("simulation must be refused in a release build");
            assert!(
                matches!(&err, BridgeError::Invalid(message) if message.contains("simulation is disabled in release builds")),
                "got {err:?}"
            );
        }
    }

    // Authz runs before parsing: unknown session and wrong permission
    // refuse even a perfectly valid notification.
    assert!(matches!(
        simulate_qris_notification_scoped(
            &ctx,
            "low15-no-such-session",
            low15_sim_args(None, None, valid_text, Some(1)),
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    let err = simulate_qris_notification_scoped(
        &ctx,
        &view_token,
        low15_sim_args(None, None, valid_text, Some(1)),
    )
    .await
    .expect_err("sales:view must not simulate payments");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
}

// ── Slice 35b: both platform status shapes ──────────────────────────

#[test]
fn s35b_listener_status_names_both_platforms() {
    // The scoped door answers for the host it runs on, so the Android
    // shape is pinned here directly: a tablet must report itself
    // supported/enabled/connected as "android", and a desktop must
    // report none of the three as "desktop" — never a mix.
    let android = listener_status(true);
    assert!(android.is_supported);
    assert!(android.is_enabled);
    assert!(android.is_connected);
    assert_eq!(android.platform, "android");

    let desktop = listener_status(false);
    assert!(!desktop.is_supported);
    assert!(!desktop.is_enabled);
    assert!(!desktop.is_connected);
    assert_eq!(desktop.platform, "desktop");
}
