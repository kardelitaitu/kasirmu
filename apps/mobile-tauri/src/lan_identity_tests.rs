use super::*;

fn seal(db: &rusqlite::Connection, plaintext: &str) {
    let sealed = kasirmu_core::crypto::encrypt_lan_psk(plaintext).unwrap();
    kasirmu_core::Settings::set(db, NOISE_STATIC_SETTING, &sealed).unwrap();
}

#[test]
fn first_use_generates_seals_and_reloads_the_same_identity() {
    let db = kasirmu_core::migrations::fresh_db();
    let first = load_or_create_noise_static(&db, false)
        .secret
        .expect("identity generated");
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
    assert_eq!(
        load_or_create_noise_static(&db, false).secret.unwrap(),
        first
    );
}

#[test]
fn corrupt_sealed_material_falls_back_to_ephemeral() {
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, NOISE_STATIC_SETTING, "not-a-sealed-blob").unwrap();
    assert!(load_or_create_noise_static(&db, false).secret.is_none());
}

#[test]
fn sealed_blank_secret_falls_back_to_ephemeral() {
    let db = kasirmu_core::migrations::fresh_db();
    seal(&db, "   ");
    assert!(load_or_create_noise_static(&db, false).secret.is_none());
}

#[test]
fn unreadable_settings_table_falls_back_to_ephemeral() {
    let db = kasirmu_core::migrations::fresh_db();
    db.execute_batch("DROP TABLE settings").unwrap();
    assert!(load_or_create_noise_static(&db, false).secret.is_none());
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
    assert!(load_or_create_noise_static(&db, false).secret.is_none());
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
    assert!(load_or_create_noise_static(&db, false).secret.is_none());
}

#[test]
fn sealed_short_hex_secret_falls_back_to_ephemeral() {
    let db = kasirmu_core::migrations::fresh_db();
    seal(&db, &"ab".repeat(16));
    assert!(load_or_create_noise_static(&db, false).secret.is_none());
}

#[test]
fn sealed_padded_secret_is_trimmed_before_use() {
    let db = kasirmu_core::migrations::fresh_db();
    let secret = "cd".repeat(32);
    seal(&db, &format!("  {secret}\n"));
    assert_eq!(
        load_or_create_noise_static(&db, false).secret.unwrap(),
        secret
    );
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
    assert!(load_or_create_noise_static(&db, false).secret.is_none());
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
    let first = load_or_create_noise_static(&db, false)
        .secret
        .expect("identity regenerated");
    assert!(is_static_secret_hex(&first));
    assert_eq!(
        load_or_create_noise_static(&db, false).secret.unwrap(),
        first
    );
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
    assert_eq!(
        load_or_create_noise_static(&db, false).secret.unwrap(),
        secret
    );
}

#[test]
fn concurrent_first_use_mints_one_identity_for_every_caller() {
    // Two first-use callers on separate connections (a second daemon
    // pass, a second process) must not each mint an identity: the
    // loser's secret is overwritten in settings, so it presents a
    // pinnable-looking key this session that silently changes on
    // the next pass -- the exact failure the persist-failure arm
    // refuses. Every caller must return the one persisted identity.
    // Repeated rounds: the race window is the read-to-write gap, so
    // one round can serialise by luck; twenty-five cannot be
    // relied on to.
    let dir = kasirmu_test_support::tempdir_with_prefix("kasirmu_lan_identity_race_");
    let path = dir.path().join("identity.db");
    {
        let mut conn = rusqlite::Connection::open(&path).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    for round in 0..25 {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    let conn = rusqlite::Connection::open(&path).unwrap();
                    // Match production: migrations/state give 5 s.
                    conn.busy_timeout(std::time::Duration::from_secs(5))
                        .unwrap();
                    barrier.wait();
                    load_or_create_noise_static(&conn, false).secret
                })
            })
            .collect();
        let identities: Vec<String> = handles
            .into_iter()
            .map(|h| h.join().unwrap().expect("identity minted or adopted"))
            .collect();
        assert!(
            identities.windows(2).all(|w| w[0] == w[1]),
            "round {round}: concurrent first use minted divergent identities: {identities:?}"
        );
        let conn = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            load_or_create_noise_static(&conn, false).secret.unwrap(),
            identities[0],
            "round {round}: the identity every caller presented must be the persisted one"
        );
        kasirmu_core::Settings::remove(&conn, NOISE_STATIC_SETTING).unwrap();
    }
}

#[test]
fn first_use_refuses_when_the_connection_already_holds_a_transaction() {
    let db = kasirmu_core::migrations::fresh_db();
    db.execute_batch("BEGIN").unwrap();

    let loaded = load_or_create_noise_static(&db, false);
    assert!(loaded.secret.is_none());
    assert!(loaded.log_unavailable);
    assert!(
        loaded
            .unavailable_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("could not lock LAN noise static secret"))
    );

    db.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn create_adopts_a_winner_sealed_after_the_first_read() {
    // The losing caller re-reads under the write lock and must
    // present the winner's identity, not mint over it.
    let db = kasirmu_core::migrations::fresh_db();
    let winner = "ef".repeat(32);
    seal(&db, &winner);
    let stored_before = kasirmu_core::Settings::get(&db, NOISE_STATIC_SETTING)
        .unwrap()
        .unwrap();
    assert_eq!(create_noise_static(&db).unwrap(), winner);
    assert_eq!(
        kasirmu_core::Settings::get(&db, NOISE_STATIC_SETTING)
            .unwrap()
            .unwrap(),
        stored_before,
        "adopting the winner must not rewrite the sealed row"
    );
}

#[test]
fn create_refuses_to_overwrite_a_corrupt_winner() {
    // A non-blank row that appeared after the first read may be
    // recoverable material: ephemeral fallback, never overwrite.
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, NOISE_STATIC_SETTING, "not-a-sealed-blob").unwrap();
    assert!(create_noise_static(&db).is_err());
    assert_eq!(
        kasirmu_core::Settings::get(&db, NOISE_STATIC_SETTING)
            .unwrap()
            .unwrap(),
        "not-a-sealed-blob"
    );
}

#[test]
fn corrupt_identity_logs_once_per_unavailable_streak() {
    // The daemon re-reads the LAN config every 15 s in-session (and on
    // every reconnect pass), invoking this loader each time. A corrupt
    // sealed row error-logged on every one of those passes for the
    // life of the process -- the alert-muting spam the PSK and
    // server_addr log-once flags in `lan_dial` exist to prevent, on
    // the one remaining loader that had no such discipline. The
    // fallback itself is unchanged (ephemeral, never overwrite); only
    // the error line is once per unavailable streak, and a successful
    // load re-arms it so a later corruption is loud again.
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, NOISE_STATIC_SETTING, "not-a-sealed-blob").unwrap();
    let first = load_or_create_noise_static(&db, false);
    assert!(first.secret.is_none(), "corrupt row still falls back");
    assert!(first.log_unavailable, "first corrupt pass is loud");
    assert!(first.unavailable_logged);
    assert!(first.unavailable_reason.is_some());
    let second = load_or_create_noise_static(&db, first.unavailable_logged);
    assert!(second.secret.is_none());
    assert!(
        !second.log_unavailable,
        "the 15 s recheck must not re-log the same corrupt row"
    );
    assert!(second.unavailable_logged);
    // Repaired row: a successful load ends the streak.
    seal(&db, &"ab".repeat(32));
    let repaired = load_or_create_noise_static(&db, second.unavailable_logged);
    assert!(repaired.secret.is_some());
    assert!(!repaired.log_unavailable);
    assert!(!repaired.unavailable_logged, "success re-arms the log");
    // Corrupt again after repair: loud again, not muted for life.
    kasirmu_core::Settings::set(&db, NOISE_STATIC_SETTING, "corrupt-again").unwrap();
    let again = load_or_create_noise_static(&db, repaired.unavailable_logged);
    assert!(again.secret.is_none());
    assert!(again.log_unavailable);
}
