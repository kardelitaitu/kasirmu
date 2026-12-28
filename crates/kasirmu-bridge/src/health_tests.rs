//! Unit tests for the health command surface.
//!
//! Relocated from `apps/desktop-client/src/commands/health_tests.rs`, since renamed to desktop-tauri
//! (Wave F); `version`'s per-crate identity strings are supplied at the
//! call site exactly as the desktop shim threads them (see `super`'s doc).

use super::*;

#[tokio::test]
async fn ping_returns_pong() {
    assert_eq!(ping().await.unwrap(), "pong");
}

#[tokio::test]
async fn version_has_populated_fields() {
    let v = version(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_RUST_VERSION"),
        option_env!("TARGET").unwrap_or("unknown"),
    )
    .await
    .unwrap();
    assert_ne!(v.name, "");
    assert_ne!(v.version, "");
    assert_ne!(v.target, "");
}

// ── VersionInfo struct tests ─────────────────────────────────────

#[test]
fn version_info_debug() {
    let v = VersionInfo {
        name: "test-app",
        version: "1.0.0",
        rust_version: "1.80",
        target: "x86_64-linux",
    };
    let debug = format!("{v:?}");
    assert!(debug.contains("test-app"));
    assert!(debug.contains("1.0.0"));
    assert!(debug.contains("x86_64-linux"));
}

#[test]
fn version_info_serde_json() {
    let v = VersionInfo {
        name: "test-app",
        version: "1.0.0",
        rust_version: "1.80",
        target: "x86_64-linux",
    };
    let json = serde_json::to_value(&v).unwrap();
    assert_eq!(json["name"], "test-app");
    assert_eq!(json["version"], "1.0.0");
    assert_eq!(json["target"], "x86_64-linux");
}

#[test]
fn version_info_field_access() {
    let v = VersionInfo {
        name: "kasirmu-app",
        version: "0.0.28",
        rust_version: "1.80",
        target: "wasm32",
    };
    assert_eq!(v.name, "kasirmu-app");
    assert_eq!(v.version, "0.0.28");
    assert_eq!(v.rust_version, "1.80");
    assert_eq!(v.target, "wasm32");
}

// ── low15: scoped health surface + degraded host probes ─────────────

use crate::testing::TestBridge as Low15TestBridge;

#[tokio::test]
async fn low15_scoped_health_valid_session() {
    let tb = Low15TestBridge::new();
    // Health commands resolve the session but carry no permission gate;
    // a token holding an unrelated permission must still pass.
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    let ctx = tb.ctx();

    assert_eq!(ping_scoped(&ctx, &token).await.unwrap(), "pong");

    let v = version_scoped(
        &ctx,
        &token,
        "kasir.mu",
        "0.0.43",
        "1.85",
        "aarch64-apple-darwin",
    )
    .await
    .unwrap();
    assert_eq!(v.name, "kasir.mu");
    assert_eq!(v.version, "0.0.43");
    assert_eq!(v.rust_version, "1.85");
    assert_eq!(v.target, "aarch64-apple-darwin");

    let device_id = get_device_id_scoped(&ctx, &token).await.unwrap();
    assert!(
        !device_id.trim().is_empty(),
        "device id must never be blank"
    );
    assert_eq!(device_id, get_device_id().await.unwrap());

    let ip = get_local_ip_scoped(&ctx, &token).await.unwrap();
    let parsed: std::net::IpAddr = ip.parse().expect("local ip must parse as an IP address");
    assert!(!parsed.is_unspecified(), "local ip must not be 0.0.0.0/::");
}

#[tokio::test]
async fn low15_scoped_health_rejects_unknown_session() {
    let tb = Low15TestBridge::new();
    let ctx = tb.ctx();
    assert!(matches!(
        ping_scoped(&ctx, "low15-no-such-session").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        version_scoped(&ctx, "low15-no-such-session", "n", "v", "r", "t").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_device_id_scoped(&ctx, "low15-no-such-session").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_local_ip_scoped(&ctx, "low15-no-such-session").await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn low15_host_probes_degrade_to_usable_values() {
    // With no COMPUTERNAME/HOSTNAME exported the documented fallback is
    // "unknown-device"; with one exported it is that name. Either way the
    // terminal-binding id is a non-blank string, never an error.
    let device_id = get_device_id().await.unwrap();
    assert_ne!(device_id.trim(), "");

    // The UDP-connect trick either yields the LAN address or degrades to
    // loopback; both parse, neither is the unspecified address.
    let ip = get_local_ip().await.unwrap();
    let parsed: std::net::IpAddr = ip.parse().expect("local ip must parse");
    assert!(!parsed.is_unspecified());
}

// ── slice 34a: host-probe degradation arms ──────────────────────────

/// Device-id resolution: COMPUTERNAME wins over HOSTNAME, either alone
/// is used verbatim, and neither present degrades to the documented
/// "unknown-device" terminal-binding fallback instead of blank.
#[test]
fn s34a_device_id_precedence_and_unknown_fallback() {
    assert_eq!(
        device_id_from(Some("win-box".into()), Some("unix-box".into())),
        "win-box"
    );
    assert_eq!(device_id_from(None, Some("unix-box".into())), "unix-box");
    assert_eq!(device_id_from(Some("win-box".into()), None), "win-box");
    assert_eq!(device_id_from(None, None), "unknown-device");
}

/// Local-IP resolution: a failed bind and a failed connect (an IPv6
/// socket asked to reach an IPv4 target) both degrade to loopback,
/// while a routable socket answers a parseable, specified address.
#[test]
fn s34a_local_ip_degrades_to_loopback_on_bind_or_connect_failure() {
    let bind_err = Err(std::io::Error::from_raw_os_error(13));
    assert_eq!(local_ip_from(bind_err, "8.8.8.8:80"), "127.0.0.1");

    if let Ok(v6) = std::net::UdpSocket::bind("[::1]:0") {
        assert_eq!(
            local_ip_from(Ok(v6), "8.8.8.8:80"),
            "127.0.0.1",
            "a connect that cannot route must degrade to loopback"
        );
    }

    // Same ephemeral connect-only route probe as production get_local_ip.
    let ip = local_ip_from(std::net::UdpSocket::bind("0.0.0.0:0"), "8.8.8.8:80"); // skipcq: RS-S1006 -- ephemeral connect-only UDP route probe, never receives
    let parsed: std::net::IpAddr = ip.parse().expect("local ip must parse");
    assert!(!parsed.is_unspecified());
}
