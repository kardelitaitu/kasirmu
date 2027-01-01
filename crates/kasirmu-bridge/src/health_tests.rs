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

    // The ping/device/ip scoped twins were retired in gate-debt slice 3
    // (no production caller); the unscoped probes are the live doors.
    let device_id = get_device_id().await.unwrap();
    assert!(
        !device_id.trim().is_empty(),
        "device id must never be blank"
    );

    let ip = get_local_ip().await.unwrap();
    let parsed: std::net::IpAddr = ip.parse().expect("local ip must parse as an IP address");
    assert!(!parsed.is_unspecified(), "local ip must not be 0.0.0.0/::");
}

#[tokio::test]
async fn low15_scoped_health_rejects_unknown_session() {
    let tb = Low15TestBridge::new();
    let ctx = tb.ctx();
    assert!(matches!(
        version_scoped(&ctx, "low15-no-such-session", "n", "v", "r", "t").await,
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

/// A blank, padded or control-carrying hostname is not a device
/// identity: blank/control fall through to the next name (the tablet
/// classifier refuses control outright), padding is paste noise, and
/// two unusable names degrade to the fallback instead of a blank or
/// garbled terminal binding every such machine would share.
#[test]
fn device_id_blank_padded_or_control_hostname_falls_through() {
    assert_eq!(
        device_id_from(Some("   ".into()), Some("unix-box".into())),
        "unix-box"
    );
    assert_eq!(
        device_id_from(Some("  win-box\n".into()), Some("unix-box".into())),
        "win-box"
    );
    assert_eq!(
        device_id_from(Some("win\u{7}box".into()), Some("unix-box".into())),
        "unix-box"
    );
    assert_eq!(
        device_id_from(Some(String::default()), Some("  ".into())),
        "unknown-device"
    );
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

// ── storage health (extracted from the desktop shell) ───────────────

/// The low-space decision is strict: one byte below the 500 MiB
/// threshold is low, exactly at it is not, and the measured fields and
/// threshold pass through unswapped.
#[test]
fn storage_health_low_space_boundary_is_strict() {
    let threshold = platform_instance_guard::LOW_STORAGE_THRESHOLD_BYTES;
    let below = storage_health_from(platform_instance_guard::DiskSpace {
        available_bytes: threshold - 1,
        total_bytes: threshold * 4,
    });
    assert!(below.is_low_space);
    assert_eq!(below.available_bytes, threshold - 1);
    assert_eq!(below.total_bytes, threshold * 4);
    assert_eq!(below.threshold_bytes, threshold);

    let at = storage_health_from(platform_instance_guard::DiskSpace {
        available_bytes: threshold,
        total_bytes: threshold * 4,
    });
    assert!(!at.is_low_space, "exactly at the threshold is not low");

    let above = storage_health_from(platform_instance_guard::DiskSpace {
        available_bytes: threshold + 1,
        total_bytes: threshold * 4,
    });
    assert!(!above.is_low_space);
}

/// The wire shape is camelCase with the threshold the UI renders
/// against, byte-identical to the desktop struct this replaced.
#[test]
fn storage_health_wire_shape_is_camel_case() {
    let result = storage_health_from(platform_instance_guard::DiskSpace {
        available_bytes: 1,
        total_bytes: 2,
    });
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["availableBytes"], 1);
    assert_eq!(json["totalBytes"], 2);
    assert_eq!(json["isLowSpace"], true);
    assert_eq!(
        json["thresholdBytes"],
        platform_instance_guard::LOW_STORAGE_THRESHOLD_BYTES
    );
}

/// A real volume measures successfully; a NUL-carrying path is refused
/// as Internal with the desktop shell's original message, never
/// answered for some other directory.
#[tokio::test]
async fn storage_health_measures_real_volume_and_refuses_nul_path() {
    let measured = get_storage_health(std::path::Path::new(".")).await.unwrap();
    assert!(measured.total_bytes > 0);
    assert_eq!(
        measured.threshold_bytes,
        platform_instance_guard::LOW_STORAGE_THRESHOLD_BYTES
    );
    assert_eq!(
        measured.is_low_space,
        measured.available_bytes < measured.threshold_bytes
    );

    let refused = get_storage_health(std::path::Path::new("bad\0path"))
        .await
        .unwrap_err();
    assert!(
        matches!(&refused, BridgeError::Internal(message) if message.starts_with("failed to query storage space: ")),
        "unexpected refusal: {refused:?}"
    );
}
