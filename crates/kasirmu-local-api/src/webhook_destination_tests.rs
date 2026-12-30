use super::*;

const OWN: &[u16] = &[3100];

fn ok(raw: &str, class: DestinationClass) -> ValidatedDestination {
    validate_destination_shape(raw, class, OWN)
        .unwrap_or_else(|e| panic!("{raw} ({class:?}) must validate, got {}", e.code()))
}

fn err_code(raw: &str, class: DestinationClass) -> &'static str {
    validate_destination_shape(raw, class, OWN)
        .unwrap_err()
        .code()
}

#[test]
fn destination_class_str_round_trips_and_rejects_unknown() {
    assert_eq!(DestinationClass::PublicHttps.as_str(), "public_https");
    assert_eq!(DestinationClass::Private.as_str(), "private");
    assert_eq!(
        DestinationClass::parse("public_https"),
        Some(DestinationClass::PublicHttps)
    );
    assert_eq!(
        DestinationClass::parse("private"),
        Some(DestinationClass::Private)
    );
    for unknown in ["public", "PUBLIC_HTTPS", " private", "private ", ""] {
        assert_eq!(DestinationClass::parse(unknown), None, "{unknown:?}");
    }
}

#[test]
fn validated_destination_debug_redacts_tokenised_url() {
    let v = ok(
        "https://example.com/hook?token=query-secret",
        DestinationClass::PublicHttps,
    );
    let debug = format!("{v:?}");
    assert!(
        !debug.contains("query-secret"),
        "ValidatedDestination Debug leaked URL query: {debug}"
    );
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(
        debug.contains("example.com"),
        "host stays the log-safe handle: {debug}"
    );
}

#[test]
fn public_https_accepts_public_shapes_and_normalises() {
    let v = ok("https://example.com/hook", DestinationClass::PublicHttps);
    assert_eq!(v.url, "https://example.com/hook");
    assert_eq!(v.host, "example.com");
    assert_eq!(v.port, 443);
    assert_eq!(v.class, DestinationClass::PublicHttps);

    // Query strings are permitted (tokenised receiver paths exist).
    let v = ok(
        "https://EXAMPLE.com:8443/hook?token=abc",
        DestinationClass::PublicHttps,
    );
    assert_eq!(v.url, "https://example.com:8443/hook?token=abc");
    assert_eq!(v.host, "example.com");
    assert_eq!(v.port, 8443);

    // Public literals, v4 and v6; the host carries no brackets.
    assert_eq!(
        ok("https://8.8.8.8/hook", DestinationClass::PublicHttps).host,
        "8.8.8.8"
    );
    let v = ok(
        "https://[2001:4860:4860::8888]/hook",
        DestinationClass::PublicHttps,
    );
    assert_eq!(v.host, "2001:4860:4860::8888");

    // A numeric spelling of a public address is normalised by the URL
    // parser before classification: 134744072 is 8.8.8.8.
    let v = ok("https://134744072/hook", DestinationClass::PublicHttps);
    assert_eq!(v.host, "8.8.8.8");

    // Explicit default port: reported as 443, normalised out of the URL.
    let v = ok(
        "https://example.com:443/hook",
        DestinationClass::PublicHttps,
    );
    assert_eq!(v.port, 443);
    assert_eq!(v.url, "https://example.com/hook");
}

#[test]
fn public_https_refuses_non_public_literals() {
    for raw in [
        "https://10.0.0.1/hook",
        "https://127.0.0.1/hook",
        "https://192.168.1.1/hook",
        "https://[::1]/hook",
        "https://[fd00::1]/hook",
        "https://169.254.169.254/hook",
        "https://100.64.0.1/hook",
        "https://[fe80::1]/hook",
        // Numeric spellings the URL parser normalises to 127.0.0.1.
        "https://2130706433/hook",
        "https://0x7f000001/hook",
        // IPv4-mapped IPv6 is judged as the embedded IPv4.
        "https://[::ffff:127.0.0.1]/hook",
        "https://[::ffff:10.0.0.1]/hook",
    ] {
        assert_eq!(
            err_code(raw, DestinationClass::PublicHttps),
            "address_not_allowed",
            "{raw}"
        );
    }
}

#[test]
fn private_https_accepts_private_public_and_local_names() {
    for raw in [
        "https://192.168.1.50:9000/hook",
        "https://10.0.0.5/hook",
        "https://[fd00::1]/hook",
        "https://example.com/hook",
        "https://printer.local/hook",
        "https://8.8.8.8/hook",
    ] {
        ok(raw, DestinationClass::Private);
    }
}

#[test]
fn private_http_only_for_private_loopback_and_local_names() {
    for raw in [
        "http://192.168.1.50/hook",
        "http://10.0.0.5:9000/hook",
        "http://127.0.0.1:9000/hook",
        "http://[::1]:9000/hook",
        "http://[fd00::1]/hook",
        "http://localhost:9000/hook",
        "http://app.localhost:9000/hook",
        "http://printer.local/hook",
        // Case-insensitive, trailing dot handled.
        "http://PRINTER.LOCAL./hook",
        "http://LocalHost.:9000/hook",
        // Numeric and mapped spellings of loopback, normalised first.
        "http://2130706433:9000/hook",
        "http://[::ffff:127.0.0.1]:9000/hook",
    ] {
        ok(raw, DestinationClass::Private);
    }
    assert_eq!(
        ok("http://192.168.1.50/hook", DestinationClass::Private).port,
        80
    );

    // A public hostname over http is refused even if it currently
    // resolves privately: resolution is not trusted to stay private.
    for raw in [
        "http://example.com/hook",
        "http://8.8.8.8/hook",
        "http://notlocalhost/hook",
        "http://localhost.evil.com/hook",
        "http://foo.localhost.evil.com/hook",
        "http://printer.local.evil.com/hook",
        "http://evil-local/hook",
    ] {
        assert_eq!(
            err_code(raw, DestinationClass::Private),
            "http_host_not_allowed",
            "{raw}"
        );
    }
}

#[test]
fn always_blocked_literals_are_refused_in_both_classes() {
    for raw in [
        "https://169.254.169.254/hook",
        "https://[fe80::1]/hook",
        "https://100.64.0.1/hook",
        "https://224.0.0.1/hook",
        "https://192.0.2.1/hook",
        "https://198.18.0.1/hook",
        "https://[2001:db8::1]/hook",
        "https://0.0.0.0/hook",
        "https://[::]/hook",
        "https://[64:ff9b:1::808:808]/hook",
        "https://[2001::7f00:1]/hook",
        "https://[::ffff:169.254.169.254]/hook",
    ] {
        for class in [DestinationClass::PublicHttps, DestinationClass::Private] {
            assert_eq!(
                err_code(raw, class),
                "address_not_allowed",
                "{raw} {class:?}"
            );
        }
    }
    assert_eq!(
        err_code("http://169.254.169.254/hook", DestinationClass::Private),
        "address_not_allowed"
    );
}

#[test]
fn scheme_rules_per_class() {
    assert_eq!(
        err_code("http://example.com/hook", DestinationClass::PublicHttps),
        "scheme_not_allowed"
    );
    assert_eq!(
        err_code("http://192.168.1.1/hook", DestinationClass::PublicHttps),
        "scheme_not_allowed"
    );
    for raw in [
        "ftp://192.168.1.1/hook",
        "ws://example.com/hook",
        "file:///etc/passwd",
        "javascript:alert(1)",
    ] {
        for class in [DestinationClass::PublicHttps, DestinationClass::Private] {
            assert_eq!(
                err_code(raw, class),
                "scheme_not_allowed",
                "{raw} {class:?}"
            );
        }
    }
}

#[test]
fn shape_refusals_are_typed() {
    for class in [DestinationClass::PublicHttps, DestinationClass::Private] {
        assert_eq!(
            err_code("https://user:pw@example.com/hook", class),
            "userinfo_present"
        );
        assert_eq!(
            err_code("https://user@example.com/hook", class),
            "userinfo_present"
        );
        assert_eq!(
            err_code("https://@example.com/hook", class),
            "userinfo_present"
        );
        assert_eq!(
            err_code("https://example.com/hook#frag", class),
            "fragment_present"
        );
        assert_eq!(
            err_code("https://example.com/hook#", class),
            "fragment_present"
        );
        // No trimming and no smuggled separators: whitespace, control
        // characters and backslashes are refused anywhere in the input,
        // because the WHATWG parser would otherwise strip or reinterpret
        // them into a different destination than the operator typed.
        for raw in [
            " https://example.com/hook",
            "https://example.com/hook ",
            "https://exa\tmple.com/hook",
            "https://example.com/hook\n",
            "https:\\\\example.com/hook",
            "https://example.com\\@evil.com/hook",
            "https://example.com/\u{7f}",
            "not a url",
        ] {
            assert_eq!(err_code(raw, class), "invalid_characters", "{raw:?}");
        }
        for raw in ["", "example.com/hook", "https://", "https:///"] {
            assert!(
                validate_destination_shape(raw, class, OWN).is_err(),
                "{raw:?} must be refused"
            );
        }
    }
}

#[test]
fn url_length_is_capped_at_2048() {
    let base = "https://example.com/";
    let at_cap = format!("{base}{}", "a".repeat(2048 - base.len()));
    assert_eq!(at_cap.len(), 2048);
    ok(&at_cap, DestinationClass::PublicHttps);
    let over_cap = format!("{at_cap}a");
    assert_eq!(
        err_code(&over_cap, DestinationClass::PublicHttps),
        "url_too_long"
    );
}

#[test]
fn loopback_on_own_listener_ports_is_refused_in_both_classes() {
    for (raw, class) in [
        ("http://127.0.0.1:3100/hook", DestinationClass::Private),
        ("http://localhost:3100/hook", DestinationClass::Private),
        ("http://app.localhost:3100/hook", DestinationClass::Private),
        ("https://[::1]:3100/hook", DestinationClass::Private),
        ("http://2130706433:3100/hook", DestinationClass::Private),
        (
            "http://[::ffff:127.0.0.1]:3100/hook",
            DestinationClass::Private,
        ),
        ("https://127.0.0.1:3100/hook", DestinationClass::PublicHttps),
        ("https://localhost:3100/hook", DestinationClass::PublicHttps),
    ] {
        assert_eq!(err_code(raw, class), "own_listener_port", "{raw}");
    }

    // The default port counts when it is one of the desktop's own.
    assert_eq!(
        validate_destination_shape("https://localhost/hook", DestinationClass::Private, &[443])
            .unwrap_err()
            .code(),
        "own_listener_port"
    );

    // Neighbours stay reachable: another loopback port, a LAN address on
    // the own port, a public name on the own port, and no own ports.
    ok("http://127.0.0.1:3101/hook", DestinationClass::Private);
    ok("http://192.168.1.1:3100/hook", DestinationClass::Private);
    ok(
        "https://example.com:3100/hook",
        DestinationClass::PublicHttps,
    );
    assert!(
        validate_destination_shape("http://localhost:3100/hook", DestinationClass::Private, &[])
            .is_ok()
    );
}

#[test]
fn error_codes_are_stable_and_echo_nothing() {
    let cases = [
        (DestinationError::TooLong, "url_too_long"),
        (DestinationError::InvalidCharacters, "invalid_characters"),
        (DestinationError::Unparseable, "unparseable_url"),
        (DestinationError::SchemeNotAllowed, "scheme_not_allowed"),
        (DestinationError::UserInfoPresent, "userinfo_present"),
        (DestinationError::FragmentPresent, "fragment_present"),
        (DestinationError::MissingHost, "missing_host"),
        (DestinationError::AddressNotAllowed, "address_not_allowed"),
        (
            DestinationError::HttpHostNotAllowed,
            "http_host_not_allowed",
        ),
        (DestinationError::OwnListenerPort, "own_listener_port"),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code);
        assert_eq!(
            error.to_string(),
            format!("webhook destination refused: {code}")
        );
    }

    // A refusal never echoes the URL, its host or a tokenised query.
    let err = validate_destination_shape(
        "https://example.com/hook?token=SECRET-TOKEN#frag",
        DestinationClass::PublicHttps,
        OWN,
    )
    .unwrap_err();
    let printed = format!("{err} {err:?}");
    assert!(!printed.contains("SECRET-TOKEN"), "{printed}");
    assert!(!printed.contains("example.com"), "{printed}");
}
