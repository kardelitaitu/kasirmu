use super::*;

fn seal(db: &rusqlite::Connection, plaintext: &str) {
    let sealed = kasirmu_core::crypto::encrypt_lan_psk(plaintext).unwrap();
    kasirmu_core::Settings::set(db, NOISE_STATIC_SETTING, &sealed).unwrap();
}

#[test]
fn first_use_generates_seals_and_reloads_the_same_identity() {
    let db = kasirmu_core::migrations::fresh_db();
    let first = load_or_create_noise_static(&db).expect("identity generated");
    assert_eq!(first.len(), 64, "32-byte secret as hex");
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
    // Persisted sealed, never plaintext.
    let stored = kasirmu_core::Settings::get(&db, NOISE_STATIC_SETTING)
        .unwrap()
        .expect("sealed row persisted");
    assert_ne!(stored, first);
    assert_eq!(
        kasirmu_core::crypto::decrypt_lan_psk(&stored).unwrap(),
        first
    );
    assert_eq!(load_or_create_noise_static(&db).unwrap(), first);
}

#[test]
fn corrupt_sealed_material_falls_back_to_ephemeral() {
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, NOISE_STATIC_SETTING, "not-a-sealed-blob").unwrap();
    assert!(load_or_create_noise_static(&db).is_none());
}

#[test]
fn sealed_blank_secret_falls_back_to_ephemeral() {
    let db = kasirmu_core::migrations::fresh_db();
    seal(&db, "   ");
    assert!(load_or_create_noise_static(&db).is_none());
}

#[test]
fn unreadable_settings_table_falls_back_to_ephemeral() {
    let db = kasirmu_core::migrations::fresh_db();
    db.execute_batch("DROP TABLE settings").unwrap();
    assert!(load_or_create_noise_static(&db).is_none());
}

#[test]
fn persist_failure_refuses_the_unpersisted_identity() {
    // An identity that cannot be persisted must not be presented: it
    // would look pinnable this session and change on the next pass.
    let db = kasirmu_core::migrations::fresh_db();
    db.execute_batch(
        "CREATE TRIGGER refuse_noise_static BEFORE INSERT ON settings \
         WHEN NEW.key = 'lan_client.noise_static' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END",
    )
    .unwrap();
    assert!(load_or_create_noise_static(&db).is_none());
    assert!(
        kasirmu_core::Settings::get(&db, NOISE_STATIC_SETTING)
            .unwrap()
            .is_none()
    );
}

#[test]
fn sealed_non_hex_secret_falls_back_to_ephemeral() {
    // A sealed value that opens but is not a 32-byte hex secret (wrong
    // material sealed into the slot) must not be presented: the client
    // would fail every handshake with StaticKeyLength and never fall
    // back, bricking LAN sync instead of using an ephemeral identity.
    let db = kasirmu_core::migrations::fresh_db();
    seal(&db, "operator-passphrase-not-a-key");
    assert!(load_or_create_noise_static(&db).is_none());
}

#[test]
fn sealed_short_hex_secret_falls_back_to_ephemeral() {
    let db = kasirmu_core::migrations::fresh_db();
    seal(&db, &"ab".repeat(16));
    assert!(load_or_create_noise_static(&db).is_none());
}

#[test]
fn sealed_padded_secret_is_trimmed_before_use() {
    let db = kasirmu_core::migrations::fresh_db();
    let secret = "cd".repeat(32);
    seal(&db, &format!("  {secret}\n"));
    assert_eq!(load_or_create_noise_static(&db).unwrap(), secret);
}

#[test]
fn sealed_all_zero_secret_falls_back_to_ephemeral() {
    // 64 hex zeros pass a length/hex check but are not an identity:
    // the LAN crate refuses the all-zero static key (StaticKeyZero,
    // the shape a corrupt or failed write produces), so presenting
    // it fails every handshake and the reconnect loop retries the
    // same bricked identity forever instead of falling back to the
    // ephemeral identity. It is also a known, shared secret: every
    // tablet that sealed it would present the same pinnable key.
    let db = kasirmu_core::migrations::fresh_db();
    seal(&db, &"0".repeat(64));
    assert!(load_or_create_noise_static(&db).is_none());
}

#[test]
fn blank_sealed_row_is_unset_and_regenerates_a_stable_identity() {
    // A blank stored value is "unset" everywhere else in the LAN
    // identity stack (LAN-PSK-BLANK-01: lan_psk_state classifies a
    // blank row as Unset, trimmed_identity reads blank as absent).
    // Here it fell into the corrupt-material arm: decrypt fails, so
    // the tablet presented a fresh ephemeral identity on every
    // restart forever -- never pinnable, enrolment churn -- with no
    // operator remedy, since no UI exposes this setting. A blank row
    // carries no identity to protect or recover (unlike corrupt
    // non-blank material), so it must take the first-use path.
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, NOISE_STATIC_SETTING, "  \n").unwrap();
    let first = load_or_create_noise_static(&db).expect("identity regenerated");
    assert!(is_static_secret_hex(&first));
    assert_eq!(load_or_create_noise_static(&db).unwrap(), first);
}

#[test]
fn padded_sealed_row_loads_the_same_identity() {
    // The plaintext is already trimmed before use; a sealed row with
    // surrounding whitespace (legacy provisioning/restore padding)
    // must not read as corrupt and demote a pinnable tablet to an
    // ephemeral identity.
    let db = kasirmu_core::migrations::fresh_db();
    let secret = "ab".repeat(32);
    let sealed = kasirmu_core::crypto::encrypt_lan_psk(&secret).unwrap();
    kasirmu_core::Settings::set(&db, NOISE_STATIC_SETTING, &format!("  {sealed}\n")).unwrap();
    assert_eq!(load_or_create_noise_static(&db).unwrap(), secret);
}
