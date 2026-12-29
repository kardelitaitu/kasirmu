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
fn insufficient_storage_display() {
    let err = AppError::InsufficientStorage {
        required_mb: 350,
        available_mb: 40,
    };
    assert_eq!(
        err.to_string(),
        "insufficient storage: 40 MB available, 350 MB required"
    );
}

#[test]
fn serde_json_insufficient_storage_variant() {
    let err = AppError::InsufficientStorage {
        required_mb: 350,
        available_mb: 40,
    };
    let json = serde_json::to_value(&err).unwrap();
    assert_eq!(json["kind"], "insufficientStorage");
    assert_eq!(json["requiredMb"], 350);
    assert_eq!(json["availableMb"], 40);
}

#[test]
fn internal_display() {
    let err = AppError::Internal("unexpected panic".into());
    assert_eq!(err.to_string(), "internal error: unexpected panic");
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
    let f = format!(
        "{:?}",
        AppError::InsufficientStorage {
            required_mb: 1,
            available_mb: 0
        }
    );
    assert_ne!(a, f);
    assert_ne!(
        e,
        format!(
            "{:?}",
            AppError::InsufficientStorage {
                required_mb: 1,
                available_mb: 0
            }
        )
    );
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

// ── From conversions: kind preservation (desktop parity) ──

#[test]
fn from_platform_validation_preserves_validation_kind() {
    // platform-core documents Validation as the caller's invalid input,
    // not a platform fault, and kasirmu-core routes it to its Validation
    // kind. The tablet door must not relabel it "internal": the UI
    // branches on subKind to show a field error vs a crash message.
    // (Desktop fixed this in 04a66b63d; the tablet had no conversion
    // at all, so a platform refusal could only cross via ad-hoc maps.)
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
fn from_security_permission_denied_currently_collapses_to_internal() {
    // Pin of current disposition, mirroring the desktop door: a security
    // PermissionDenied loses its permission class and crosses as Internal.
    // Whether it should instead cross as AppError::PermissionDenied (or
    // Core/permissionDenied) is an open ruling for both shells — this pin
    // makes any change to that disposition deliberate, not accidental.
    let e: AppError =
        kasirmu_security::SecurityError::PermissionDenied("keyring locked".into()).into();
    let json = serde_json::to_value(&e).unwrap();
    assert_eq!(json["kind"], "internal");
    assert!(
        json["message"]
            .as_str()
            .unwrap()
            .contains("permission denied: keyring locked")
    );
}

// ── Wire shapes the renderer branches on ──────────────────

#[test]
fn invalid_session_wire_shape_carries_no_message() {
    // The session door must not leak *why* a token was refused (unknown
    // vs expired vs revoked) — the wire object is the discriminator only.
    let json = serde_json::to_value(AppError::InvalidSession).unwrap();
    assert_eq!(json, serde_json::json!({ "kind": "invalidSession" }));
    assert_eq!(
        AppError::InvalidSession.to_string(),
        "invalid or expired session"
    );
}

#[test]
fn invalid_and_permission_denied_wire_shapes() {
    let invalid = serde_json::to_value(AppError::Invalid("bad input".into())).unwrap();
    assert_eq!(invalid["kind"], "invalid");
    assert_eq!(invalid["message"], "bad input");
    let denied = serde_json::to_value(AppError::PermissionDenied("no access".into())).unwrap();
    assert_eq!(denied["kind"], "permissionDenied");
    assert_eq!(denied["message"], "no access");
    let internal = serde_json::to_value(AppError::Internal("boom".into())).unwrap();
    assert_eq!(internal["kind"], "internal");
    assert_eq!(internal["message"], "boom");
}

#[test]
fn serde_core_and_hardware_include_sub_kind() {
    let core = serde_json::to_value(AppError::Core {
        sub_kind: CoreErrorKind::Validation,
        message: "name required".into(),
    })
    .unwrap();
    assert_eq!(core["subKind"], "validation");
    let hardware = serde_json::to_value(AppError::Hardware {
        sub_kind: HalErrorKind::Timeout,
        message: "device not responding".into(),
    })
    .unwrap();
    assert_eq!(hardware["subKind"], "timeout");
}
