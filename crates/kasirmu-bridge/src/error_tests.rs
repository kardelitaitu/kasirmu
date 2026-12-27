//! Wire-shape pins for the shared [`super::AppErrorDto`]: every variant's
//! exact JSON, matching each shell's manual `AppError: Serialize` impl.
//! A rename here is a wire break the generated bindings would otherwise
//! silently absorb, so the literals are spelled out in full.

use super::AppErrorDto;

fn json(dto: &AppErrorDto) -> serde_json::Value {
    serde_json::to_value(dto).expect("AppErrorDto serializes")
}

#[test]
fn core_and_hardware_carry_camel_case_sub_kind() {
    assert_eq!(
        json(&AppErrorDto::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            message: "gone".into(),
        }),
        serde_json::json!({"kind": "core", "subKind": "notFound", "message": "gone"})
    );
    assert_eq!(
        json(&AppErrorDto::Hardware {
            sub_kind: kasirmu_hal::HalErrorKind::Timeout,
            message: "slow".into(),
        }),
        serde_json::json!({"kind": "hardware", "subKind": "timeout", "message": "slow"})
    );
}

#[test]
fn message_variants_and_unit_variant() {
    for (dto, kind) in [
        (
            AppErrorDto::Invalid {
                message: "bad".into(),
            },
            "invalid",
        ),
        (
            AppErrorDto::PermissionDenied {
                message: "no".into(),
            },
            "permissionDenied",
        ),
        (
            AppErrorDto::Internal {
                message: "boom".into(),
            },
            "internal",
        ),
    ] {
        assert_eq!(json(&dto)["kind"], kind);
        assert!(json(&dto)["message"].is_string());
    }
    assert_eq!(
        json(&AppErrorDto::InvalidSession),
        serde_json::json!({"kind": "invalidSession"})
    );
}

#[test]
fn shell_only_variants_keep_their_exact_fields() {
    // Desktop-only kind.
    assert_eq!(
        json(&AppErrorDto::TopologyValidation {
            code: "cycle".into(),
            node_id: Some("n1".into()),
            wire_id: None,
            port_id: None,
            message: "loop".into(),
        }),
        serde_json::json!({
            "kind": "topologyValidation", "code": "cycle", "nodeId": "n1",
            "wireId": null, "portId": null, "message": "loop"
        })
    );
    // Tablet-only kind.
    assert_eq!(
        json(&AppErrorDto::InsufficientStorage {
            required_mb: 512,
            available_mb: 128,
        }),
        serde_json::json!({
            "kind": "insufficientStorage", "requiredMb": 512, "availableMb": 128
        })
    );
}

/// The staff policy error mapping is arm-for-arm: the wire variant a
/// refusal reached before the bodies moved to `modules_staff::policy`
/// is the variant it reaches now, including the asymmetry that a core
/// `PermissionDenied` carried in the `Core` arm stays `Core` (only
/// the permission gate promotes a denial).
#[test]
fn staff_policy_error_maps_arm_for_arm() {
    use super::BridgeError;
    use modules_staff::policy::StaffPolicyError;

    assert!(matches!(
        BridgeError::from(StaffPolicyError::PermissionDenied("no".into())),
        BridgeError::PermissionDenied(msg) if msg == "no"
    ));
    assert!(matches!(
        BridgeError::from(StaffPolicyError::Invalid("bad".into())),
        BridgeError::Invalid(msg) if msg == "bad"
    ));
    assert!(matches!(
        BridgeError::from(StaffPolicyError::Core(
            kasirmu_core::CoreError::PermissionDenied("no".into()),
        )),
        BridgeError::Core { sub_kind, message }
            if matches!(sub_kind, kasirmu_core::CoreErrorKind::PermissionDenied)
                && message == "permission denied: no"
    ));
}

#[test]
fn pos_helper_error_maps_arm_for_arm() {
    use super::BridgeError;
    use modules_sales::pos_helpers::PosHelperError;
    // The POS helpers moved to modules-sales; every arm must land on
    // the exact BridgeError variant and message it produced in the
    // bridge, including the typed core discriminator.
    assert!(matches!(
        BridgeError::from(PosHelperError::Invalid("cart not found: x".into())),
        BridgeError::Invalid(msg) if msg == "cart not found: x"
    ));
    assert!(matches!(
        BridgeError::from(PosHelperError::Internal("parse topology runtime plan: e".into())),
        BridgeError::Internal(msg) if msg == "parse topology runtime plan: e"
    ));
    assert!(matches!(
        BridgeError::from(PosHelperError::Core(
            kasirmu_core::CoreError::PermissionDenied("nope".into())
        )),
        BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::PermissionDenied,
            message
        } if message.contains("nope")
    ));
}
