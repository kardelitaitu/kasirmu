//! Pins for the tablet LAN client's credential handling.
//!
//! The desktop shell treats an undecryptable `lan_server.psk` as a LOUD
//! integrity failure and refuses an external bind
//! (`apps/desktop-tauri/src/setup_lan.rs`, the `decrypt_or_fail_closed` block).
//! The tablet's client is the same credential read through a different module,
//! and it must not answer the same failure with a quieter posture.

use super::*;

#[test]
fn an_unreadable_psk_is_not_an_absent_psk() {
    // FAIL-CLOSED: the setting exists and cannot be decrypted. Reporting this
    // as `Unset` hands `psk: None` to `LanClientConfig`, which the client
    // documents as "connects using cleartext" — a keyed store LAN silently
    // downgraded to an unauthenticated one.
    let classified = classify_stored_psk(Err(platform_core::PlatformError::Internal(
        "lan_server.psk could not be decrypted".to_string(),
    )));
    assert_eq!(classified, StoredPsk::Unreadable);
    // And the client must receive NO key: `None` here is what would make it
    // dial cleartext, which is why the caller refuses the pass outright.
    assert_eq!(
        classify_stored_psk(Err(platform_core::PlatformError::Internal(
            "lan_server.psk could not be decrypted".to_string(),
        )))
        .value(),
        None
    );
}

#[test]
fn a_whitespace_only_psk_counts_as_unset() {
    assert_eq!(
        classify_stored_psk(Ok(Some("   \t ".to_string()))),
        StoredPsk::Unset
    );
    assert_eq!(classify_stored_psk(Ok(None)), StoredPsk::Unset);
    assert_eq!(
        classify_stored_psk(Ok(Some("  ".to_string()))).value(),
        None
    );
}

#[test]
fn a_readable_psk_reaches_the_client_unchanged() {
    // The value is NOT trimmed: a key with significant leading or trailing
    // space is legitimate, and mutating it would silently break the handshake
    // against a server holding the same bytes.
    assert_eq!(
        classify_stored_psk(Ok(Some(" hunter2 ".to_string()))),
        StoredPsk::Value(" hunter2 ".to_string())
    );
    assert_eq!(
        classify_stored_psk(Ok(Some(" hunter2 ".to_string()))).value(),
        Some(" hunter2 ".to_string())
    );
}
