use super::*;

#[test]
fn core_display() {
    let err = AppError::Core {
        sub_kind: CoreErrorKind::Db,
        message: "connection lost".into(),
    };
    assert_eq!(err.to_string(), "core error: connection lost");
}

#[test]
fn hardware_display() {
    let err = AppError::Hardware {
        sub_kind: HalErrorKind::NotFound,
        message: "printer not found".into(),
    };
    assert_eq!(err.to_string(), "hardware error: printer not found");
}

#[test]
fn invalid_display() {
    let err = AppError::Invalid("missing field 'label'".into());
    assert_eq!(err.to_string(), "invalid request: missing field 'label'");
}

#[test]
fn permission_denied_display() {
    let err = AppError::PermissionDenied("admin required".into());
    assert_eq!(err.to_string(), "permission denied: admin required");
}

#[test]
fn internal_display() {
    let err = AppError::Internal("unexpected panic".into());
    assert_eq!(err.to_string(), "internal error: unexpected panic");
}

#[test]
fn topology_validation_serializes_structured_fields() {
    let err = AppError::TopologyValidation {
        code: "missing-location-input".into(),
        node_id: Some("ws-1".into()),
        wire_id: None,
        port_id: Some("location-in".into()),
        message: "workspace requires Location In".into(),
    };
    let value = serde_json::to_value(err).unwrap();
    assert_eq!(value["kind"], "topologyValidation");
    assert_eq!(value["code"], "missing-location-input");
    assert_eq!(value["nodeId"], "ws-1");
    assert!(value["wireId"].is_null());
    assert_eq!(value["portId"], "location-in");
}

#[test]
fn debug_output() {
    let err = AppError::Invalid("test".into());
    let debug = format!("{err:?}");
    assert!(debug.contains("Invalid"));
}

#[test]
fn serde_json_core_variant() {
    let err = AppError::Core {
        sub_kind: CoreErrorKind::Db,
        message: "test".into(),
    };
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["kind"], "core");
    assert_eq!(json["message"], "test");
}

#[test]
fn serde_json_hardware_variant() {
    let err = AppError::Hardware {
        sub_kind: HalErrorKind::NotFound,
        message: "printer offline".into(),
    };
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["kind"], "hardware");
    assert_eq!(json["message"], "printer offline");
}

#[test]
fn implements_std_error() {
    let err: Box<dyn std::error::Error> = Box::new(AppError::Internal("test".into()));
    let _ = err.to_string();
}

#[test]
fn is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AppError>();
}

#[test]
fn variants_are_distinct() {
    let a = format!(
        "{:?}",
        AppError::Core {
            sub_kind: CoreErrorKind::Db,
            message: "a".into()
        }
    );
    let b = format!(
        "{:?}",
        AppError::Hardware {
            sub_kind: HalErrorKind::NotFound,
            message: "b".into()
        }
    );
    let c = format!("{:?}", AppError::Invalid("c".into()));
    let d = format!("{:?}", AppError::PermissionDenied("d".into()));
    let e = format!("{:?}", AppError::Internal("e".into()));
    assert_ne!(a, b);
    assert_ne!(a, c);
    assert_ne!(a, d);
    assert_ne!(a, e);
    assert_ne!(b, c);
    assert_ne!(b, d);
    assert_ne!(b, e);
    assert_ne!(c, d);
    assert_ne!(c, e);
    assert_ne!(d, e);
}

#[test]
fn from_rusqlite_error() {
    let e: AppError = rusqlite::Error::InvalidParameterName("test".into()).into();
    match e {
        AppError::Core { sub_kind, .. } => {
            assert_eq!(format!("{sub_kind:?}"), "Db");
        }
        _ => panic!("expected Core variant"),
    }
}

// ── InvalidSession variant ────────────────────────────────

#[test]
fn invalid_session_display() {
    let err = AppError::InvalidSession;
    assert_eq!(err.to_string(), "invalid or expired session");
}

#[test]
fn invalid_session_serde() {
    let err = AppError::InvalidSession;
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["kind"], "invalidSession");
}

#[test]
fn invalid_session_debug() {
    let err = AppError::InvalidSession;
    let debug = format!("{err:?}");
    assert!(debug.contains("InvalidSession"));
}

// ── Invalid and PermissionDenied serde ───────────────────

#[test]
fn invalid_serde() {
    let err = AppError::Invalid("bad input".into());
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["kind"], "invalid");
    assert_eq!(json["message"], "bad input");
}

#[test]
fn permission_denied_serde() {
    let err = AppError::PermissionDenied("no access".into());
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["kind"], "permissionDenied");
    assert_eq!(json["message"], "no access");
}

#[test]
fn internal_serde() {
    let err = AppError::Internal("boom".into());
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["kind"], "internal");
    assert_eq!(json["message"], "boom");
}

// ── Serde: sub_kind field on Core / Hardware ─────────────

#[test]
fn serde_core_includes_sub_kind() {
    let err = AppError::Core {
        sub_kind: CoreErrorKind::Validation,
        message: "name required".into(),
    };
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["subKind"], "validation");
}

#[test]
fn serde_hardware_includes_sub_kind() {
    let err = AppError::Hardware {
        sub_kind: HalErrorKind::Timeout,
        message: "device not responding".into(),
    };
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["subKind"], "timeout");
}

// ── From conversions ─────────────────────────────────────

#[test]
fn from_tauri_error() {
    // Tauri errors have complex construction; test via a string conversion
    let e: AppError = tauri::Error::AssetNotFound("test.txt".into()).into();
    match e {
        AppError::Internal(msg) => {
            assert!(msg.contains("test.txt"));
        }
        _ => panic!("expected Internal variant"),
    }
}

// ── From<modules_currency::CurrencyError> (R2 Phase 1) ──────

#[test]
fn from_currency_error_to_app_error() {
    let currency_err =
        modules_currency::CurrencyError::validation("rate_millionths", "rate must be positive");
    let app_err: AppError = currency_err.into();
    match app_err {
        AppError::Core { sub_kind, message } => {
            assert_eq!(format!("{sub_kind:?}"), "Validation");
            assert!(message.contains("rate_millionths"));
            assert!(message.contains("rate must be positive"));
        }
        other => panic!("expected Core variant, got {other:?}"),
    }
}

#[test]
fn from_currency_error_not_found_to_app_error() {
    let currency_err = modules_currency::CurrencyError::NotFound {
        entity: "exchange_rate",
        id: "missing-id".into(),
    };
    let app_err: AppError = currency_err.into();
    match app_err {
        AppError::Core { sub_kind, message } => {
            assert_eq!(format!("{sub_kind:?}"), "NotFound");
            assert!(message.contains("missing-id"));
        }
        other => panic!("expected Core variant, got {other:?}"),
    }
}

// ── Multiple rusqlite error types ─────────────────────────

#[test]
fn from_rusqlite_error_message_includes_sqlite_prefix() {
    let e: AppError = rusqlite::Error::QueryReturnedNoRows.into();
    match e {
        AppError::Core { sub_kind, message } => {
            assert_eq!(format!("{sub_kind:?}"), "Db");
            assert!(message.starts_with("sqlite:"));
        }
        _ => panic!("expected Core variant"),
    }
}

#[test]
fn from_rusqlite_to_string() {
    let e: AppError = rusqlite::Error::InvalidQuery.into();
    let display = e.to_string();
    assert!(display.starts_with("core error:"));
    assert!(display.contains("sqlite:"));
}

// ── PermissionDenied / Internal Debug ──────────────────────

#[test]
fn permission_denied_debug() {
    let err = AppError::PermissionDenied("owner only".into());
    let debug = format!("{err:?}");
    assert!(debug.contains("PermissionDenied"));
    assert!(debug.contains("owner only"));
}

// ── Internal Debug ────────────────────────────────────────

#[test]
fn internal_debug() {
    let err = AppError::Internal("catastrophic failure".into());
    let debug = format!("{err:?}");
    assert!(debug.contains("Internal"));
    assert!(debug.contains("catastrophic failure"));
}

// ── From conversions: kind preservation ───────────────────

#[test]
fn from_platform_validation_preserves_validation_kind() {
    // platform-core documents Validation as the caller's invalid input,
    // not a platform fault, and kasirmu-core routes it to its Validation
    // kind. The desktop door must not relabel it "internal": the UI
    // branches on subKind to show a field error vs a crash message.
    let e: AppError = platform_core::error::PlatformError::Validation {
        field: "lan.psk",
        message: "passphrase too short".into(),
    }
    .into();
    let json = serde_json::to_value(&e).unwrap();
    assert_eq!(json["kind"], "core");
    assert_eq!(json["subKind"], "validation");
    assert!(json["message"].as_str().unwrap().contains("lan.psk"));
    assert!(
        json["message"]
            .as_str()
            .unwrap()
            .contains("passphrase too short")
    );
}

#[test]
fn from_platform_not_found_keeps_platform_kind() {
    let e: AppError =
        platform_core::error::PlatformError::NotFound("terminal_profile:abc".into()).into();
    match e {
        AppError::Core { sub_kind, message } => {
            assert_eq!(format!("{sub_kind:?}"), "Platform");
            assert!(message.contains("terminal_profile:abc"));
        }
        other => panic!("expected Core/Platform, got {other:?}"),
    }
}

#[test]
fn from_core_permission_denied_preserves_sub_kind() {
    let e: AppError = kasirmu_core::CoreError::PermissionDenied("sales.refund".into()).into();
    let json = serde_json::to_value(&e).unwrap();
    assert_eq!(json["kind"], "core");
    assert_eq!(json["subKind"], "permissionDenied");
    assert!(json["message"].as_str().unwrap().contains("sales.refund"));
}

#[test]
fn from_hal_timeout_preserves_sub_kind_and_budget() {
    let e: AppError = kasirmu_hal::HalError::Timeout(250).into();
    let json = serde_json::to_value(&e).unwrap();
    assert_eq!(json["kind"], "hardware");
    assert_eq!(json["subKind"], "timeout");
    assert!(json["message"].as_str().unwrap().contains("250"));
}

#[test]
fn from_anyhow_preserves_whole_context_chain() {
    // `{e:#}` (alternate) keeps every context layer; plain Display would
    // drop the root cause the operator needs in the internal message.
    let err = anyhow::anyhow!("disk full").context("saving receipt");
    let e: AppError = err.into();
    match e {
        AppError::Internal(message) => {
            assert_eq!(message, "saving receipt: disk full");
        }
        other => panic!("expected Internal, got {other:?}"),
    }
}

#[test]
fn from_security_decryption_failed_is_internal_with_fixed_wording() {
    let e: AppError = kasirmu_security::SecurityError::DecryptionFailed.into();
    match e {
        AppError::Internal(message) => {
            assert_eq!(
                message,
                "decryption failed: ciphertext is corrupt or has been tampered with"
            );
        }
        other => panic!("expected Internal, got {other:?}"),
    }
}

#[test]
fn topology_validation_display_is_message_only() {
    let err = AppError::TopologyValidation {
        code: "missing-location-input".into(),
        node_id: Some("ws-1".into()),
        wire_id: Some("wire-9".into()),
        port_id: None,
        message: "workspace requires Location In".into(),
    };
    assert_eq!(
        err.to_string(),
        "topology validation error: workspace requires Location In"
    );
    // Structured ids travel in the serde shape, not the display string.
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["wireId"], "wire-9");
    assert!(json["portId"].is_null());
}

#[test]
fn invalid_session_wire_shape_carries_no_message() {
    // The session door must not leak *why* a token was refused (unknown
    // vs expired vs revoked) — the wire object is the discriminator only.
    let json = serde_json::to_value(AppError::InvalidSession).unwrap();
    assert_eq!(json, serde_json::json!({ "kind": "invalidSession" }));
}

/// Door errors keep their class across the IPC boundary: a caller
/// refusal stays `Invalid`, a backend failure stays `Internal` —
/// neither door may leak an internal fault as a user-facing
/// validation error, nor bury a refusal as an internal one.
#[test]
fn key_door_errors_keep_their_class() {
    use kasirmu_local_api::api_key_doors::KeyDoorError;
    assert!(matches!(
        AppError::from(KeyDoorError::Invalid("bad preset".into())),
        AppError::Invalid(ref m) if m == "bad preset"
    ));
    assert!(matches!(
        AppError::from(KeyDoorError::Internal("db gone".into())),
        AppError::Internal(ref m) if m == "db gone"
    ));
}

#[test]
fn webhook_door_errors_keep_their_class() {
    use kasirmu_local_api::webhook_doors::WebhookDoorError;
    assert!(matches!(
        AppError::from(WebhookDoorError::Invalid("bad url".into())),
        AppError::Invalid(ref m) if m == "bad url"
    ));
    assert!(matches!(
        AppError::from(WebhookDoorError::Internal("engine unavailable".into())),
        AppError::Internal(ref m) if m == "engine unavailable"
    ));
}
