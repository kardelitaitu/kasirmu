//! Tests for the topology error mapping arms.

use super::*;

#[test]
fn envelope_error_maps_arm_for_arm() {
    use foundation::topology_envelope::TopologyEnvelopeError as E;
    assert!(matches!(
        TopologyError::from(E::Invalid("no".into())),
        TopologyError::Invalid(m) if m == "no"
    ));
    assert!(matches!(
        TopologyError::from(E::Internal("bad".into())),
        TopologyError::Internal(m) if m == "bad"
    ));
    let v = foundation::topology::TopologyValidationError {
        code: "c".into(),
        node_id: Some("n".into()),
        wire_id: None,
        port_id: Some("p".into()),
        message: "m".into(),
    };
    assert!(matches!(
        TopologyError::from(E::Validation(v)),
        TopologyError::TopologyValidation { code, node_id, wire_id, port_id, message }
            if code == "c" && node_id.as_deref() == Some("n") && wire_id.is_none()
                && port_id.as_deref() == Some("p") && message == "m"
    ));
}

#[test]
fn validation_and_db_arms_keep_their_shapes() {
    let e = TopologyError::from(foundation::ValidationError {
        field: "name",
        message: "refused".into(),
    });
    assert!(matches!(e, TopologyError::Invalid(m) if m == "refused"));
    assert_eq!(
        TopologyError::PermissionDenied("quota".into()).to_string(),
        "permission denied: quota"
    );
    assert_eq!(
        TopologyError::Internal("boom".into()).to_string(),
        "internal error: boom"
    );
}
