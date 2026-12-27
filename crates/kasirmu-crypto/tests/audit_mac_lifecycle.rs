//! Drives the process-global audit-chain MAC and the confidential-write
//! requirement, in a process of their own.
//!
//! Both are set-once process globals (`INSTALL_KEY` /
//! `PREVIOUS_INSTALL_KEY` `OnceLock`s and the
//! `REQUIRE_CONFIDENTIAL_WRITES` latch), so the unit binary — which
//! deliberately never installs a key — cannot exercise the keyed arms of
//! `audit_chain_mac` / `audit_chain_mac_matches` or the refusal arm of
//! `require_confidential_at_rest_writes`. An integration test is a
//! separate process, which makes it the only honest place for the
//! sequence: no key (degraded, never verified) → confidential writes
//! required (legacy derivation refused) → key installed (writes and MACs
//! keyed) → rotation primed (previous key still verifies).

use kasirmu_crypto::{
    CryptoError, audit_chain_mac, audit_chain_mac_matches, audit_chain_mac_with_secret,
    confidential_at_rest_writes_required, decrypt_sync_api_key, encrypt_sync_api_key,
    require_confidential_at_rest_writes, set_install_key, set_previous_install_key,
};

#[test]
fn audit_mac_and_confidential_writes_follow_the_installed_key() {
    let payload = b"42|headhash";
    let current_secret = [0xA1u8; 32];
    let previous_secret = [0xB2u8; 32];

    // 1. No install key: the MAC is absent and nothing verifies — not
    //    even a well-formed MAC computed under some other secret. An
    //    unverifiable MAC must never read as a verified one.
    assert_eq!(audit_chain_mac(payload), None);
    let foreign_mac = audit_chain_mac_with_secret(&current_secret, payload);
    assert!(!audit_chain_mac_matches(payload, &foreign_mac));
    assert!(!audit_chain_mac_matches(payload, ""));
    assert!(!confidential_at_rest_writes_required());

    // 2. Require confidential writes. With neither an install key nor a
    //    master key, sealing must refuse the public legacy derivation
    //    rather than silently downgrade. (Skipped only when the ambient
    //    environment supplies a master key, which legitimately satisfies
    //    the requirement.)
    require_confidential_at_rest_writes();
    assert!(confidential_at_rest_writes_required());
    let ambient_master = ["KASIRMU_MASTER_KEY", "OZ_MASTER_KEY"]
        .iter()
        .any(|name| std::env::var(name).is_ok_and(|v| !v.trim().is_empty()));
    if !ambient_master {
        assert!(matches!(
            encrypt_sync_api_key("must-not-seal-under-legacy"),
            Err(CryptoError::LegacyDerivationRefused)
        ));
    }

    // 3. Install the key: writes seal again, and the audit MAC is the
    //    keyed MAC under exactly this secret.
    assert!(set_install_key(current_secret), "first install must win");
    let sealed = encrypt_sync_api_key("sealed-under-install-key").expect("encrypt after install");
    assert_eq!(
        decrypt_sync_api_key(&sealed).expect("read back"),
        "sealed-under-install-key"
    );
    let mac = audit_chain_mac(payload).expect("keyed MAC after install");
    assert_eq!(mac, foreign_mac);
    assert!(audit_chain_mac_matches(payload, &mac));

    // 4. Tampering never verifies: a moved head, a flipped hex digit, a
    //    truncated MAC, and an extended MAC all refuse.
    assert!(!audit_chain_mac_matches(b"41|headhash", &mac));
    assert!(!audit_chain_mac_matches(b"42|otherhead", &mac));
    let mut flipped = mac.clone();
    flipped.replace_range(0..1, if mac.starts_with('0') { "1" } else { "0" });
    assert!(!audit_chain_mac_matches(payload, &flipped));
    assert!(!audit_chain_mac_matches(payload, &mac[..63]));
    assert!(!audit_chain_mac_matches(payload, &format!("{mac}0")));
    if mac.to_uppercase() != mac {
        assert!(!audit_chain_mac_matches(payload, &mac.to_uppercase()));
    }

    // 5. Rotation: a MAC under the outgoing key verifies only once the
    //    previous key is primed, and priming is first-call-wins.
    let previous_mac = audit_chain_mac_with_secret(&previous_secret, payload);
    assert!(
        !audit_chain_mac_matches(payload, &previous_mac),
        "previous key must not verify before it is primed"
    );
    assert!(
        set_previous_install_key(previous_secret),
        "first priming must win"
    );
    assert!(audit_chain_mac_matches(payload, &previous_mac));
    assert!(
        audit_chain_mac_matches(payload, &mac),
        "current key keeps verifying during rotation"
    );
    assert!(
        !set_previous_install_key([0xC3u8; 32]),
        "a later priming must report that it did not install"
    );
    assert!(audit_chain_mac_matches(payload, &previous_mac));
}
