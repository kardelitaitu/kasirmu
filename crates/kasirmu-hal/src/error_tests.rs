use super::*;

#[test]
fn not_found_displays_id() {
    let e = HalError::NotFound("scanner-01".into());
    assert_eq!(e.to_string(), "device not found: scanner-01");
}

#[test]
fn timeout_displays_ms() {
    let e = HalError::Timeout(250);
    assert_eq!(e.to_string(), "operation timed out after 250 ms");
}

#[test]
fn io_conversion_via_from() {
    let io = std::io::Error::new(std::io::ErrorKind::NotFound, "no such file");
    let e: HalError = io.into();
    assert!(matches!(e, HalError::Io(_)));
}

#[test]
fn disconnected_display() {
    let e = HalError::Disconnected;
    assert_eq!(e.to_string(), "device disconnected");
}

#[test]
fn usb_display() {
    let e = HalError::Usb("permission denied".into());
    assert_eq!(e.to_string(), "usb error: permission denied");
}

#[test]
fn bluetooth_display() {
    let e = HalError::Bluetooth("adapter not found".into());
    assert_eq!(e.to_string(), "bluetooth error: adapter not found");
}

#[test]
fn protocol_display() {
    let e = HalError::Protocol("unexpected NAK".into());
    assert_eq!(e.to_string(), "protocol error: unexpected NAK");
}

#[test]
fn busy_display() {
    let e = HalError::Busy;
    assert_eq!(e.to_string(), "device busy");
}

#[test]
fn permission_denied_display() {
    let e = HalError::PermissionDenied("BLUETOOTH_CONNECT".into());
    assert_eq!(e.to_string(), "permission denied: BLUETOOTH_CONNECT");
    assert_eq!(e.kind(), HalErrorKind::PermissionDenied);
}

// ── kind() / Clone table: every variant ───────────────────────────

#[test]
fn every_variant_maps_to_its_own_kind_and_clones_faithfully() {
    // HalErrorKind is the machine-readable field the UI branches on;
    // a variant mapped to a neighbour's kind misroutes error handling
    // silently. Clone must preserve both kind and rendered payload —
    // errors are cloned into registries and mock one-shot slots.
    let cases: Vec<(HalError, HalErrorKind, &str)> = vec![
        (
            HalError::NotFound("dev-1".into()),
            HalErrorKind::NotFound,
            "device not found: dev-1",
        ),
        (
            HalError::Disconnected,
            HalErrorKind::Disconnected,
            "device disconnected",
        ),
        (
            HalError::Io(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "pipe closed",
            )),
            HalErrorKind::Io,
            "i/o error: pipe closed",
        ),
        (
            HalError::Usb("endpoint stalled".into()),
            HalErrorKind::Usb,
            "usb error: endpoint stalled",
        ),
        (
            HalError::Bluetooth("adapter off".into()),
            HalErrorKind::Bluetooth,
            "bluetooth error: adapter off",
        ),
        (
            HalError::Timeout(0),
            HalErrorKind::Timeout,
            "operation timed out after 0 ms",
        ),
        (
            HalError::Protocol("bad nak".into()),
            HalErrorKind::Protocol,
            "protocol error: bad nak",
        ),
        (HalError::Busy, HalErrorKind::Busy, "device busy"),
        (
            HalError::Unsupported("brightness".into()),
            HalErrorKind::Unsupported,
            "operation not supported: brightness",
        ),
        (
            HalError::PermissionDenied("BLUETOOTH_CONNECT".into()),
            HalErrorKind::PermissionDenied,
            "permission denied: BLUETOOTH_CONNECT",
        ),
    ];

    for (err, kind, display) in cases {
        assert_eq!(err.kind(), kind, "{display}");
        assert_eq!(err.to_string(), display);
        let cloned = err.clone();
        assert_eq!(cloned.kind(), kind, "clone of {display}");
        assert_eq!(cloned.to_string(), display, "clone of {display}");
    }
}

#[test]
fn cloned_io_error_preserves_the_io_error_kind() {
    // Clone rebuilds the io::Error from kind + message; losing the
    // kind would turn a BrokenPipe into an undifferentiated failure
    // for anything matching on it downstream.
    let err = HalError::Io(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "pipe closed",
    ));
    match err.clone() {
        HalError::Io(inner) => {
            assert_eq!(inner.kind(), std::io::ErrorKind::BrokenPipe);
        }
        other => panic!("clone changed variant: {other:?}"),
    }
}

#[test]
fn cloned_timeout_preserves_the_millisecond_value() {
    match HalError::Timeout(45_000).clone() {
        HalError::Timeout(ms) => assert_eq!(ms, 45_000),
        other => panic!("clone changed variant: {other:?}"),
    }
    assert_eq!(
        HalError::Timeout(u32::MAX).to_string(),
        format!("operation timed out after {} ms", u32::MAX)
    );
}

#[test]
fn hal_error_kind_serializes_as_camel_case_wire_names() {
    // Mirrored on the front-end as AppError.subKind: these strings are
    // a wire contract, not an implementation detail.
    let cases = [
        (HalErrorKind::NotFound, "\"notFound\""),
        (HalErrorKind::Disconnected, "\"disconnected\""),
        (HalErrorKind::Io, "\"io\""),
        (HalErrorKind::Usb, "\"usb\""),
        (HalErrorKind::Bluetooth, "\"bluetooth\""),
        (HalErrorKind::Timeout, "\"timeout\""),
        (HalErrorKind::Protocol, "\"protocol\""),
        (HalErrorKind::Busy, "\"busy\""),
        (HalErrorKind::Unsupported, "\"unsupported\""),
        (HalErrorKind::PermissionDenied, "\"permissionDenied\""),
    ];
    for (kind, wire) in cases {
        assert_eq!(serde_json::to_string(&kind).unwrap(), wire, "{kind:?}");
    }
}
