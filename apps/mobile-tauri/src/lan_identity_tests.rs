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
fn padded_server_address_is_trimmed_before_dialling() {
    // setup_lan filtered blank addresses but passed the stored value to
    // TcpStream::connect verbatim, so an address pasted with surrounding
    // whitespace failed every dial and LAN sync stayed dead.
    assert_eq!(
        trimmed_lan_value(Some("  192.168.1.20:9180\n".to_string())),
        Some("192.168.1.20:9180".to_string())
    );
}

#[test]
fn blank_lan_values_read_as_absent() {
    assert_eq!(trimmed_lan_value(None), None);
    assert_eq!(trimmed_lan_value(Some(String::new())), None);
    assert_eq!(trimmed_lan_value(Some("   ".to_string())), None);
}

#[test]
fn padded_tenant_ids_match_after_trimming() {
    // The CRDT tenant gate compares exactly; a padded stored
    // license.tenant_id (or padded wire tenant) mismatched the same
    // tenant unpadded and every replicated delta was skipped. A
    // whitespace-only tenant is unstamped, not a tenant named spaces.
    let store = trimmed_lan_value(Some(" tenant-a ".to_string()));
    let batch = trimmed_lan_value(Some("tenant-a".to_string()));
    assert!(kasirmu_lan::crdt_sync::delta_belongs_to_store(
        store.as_deref(),
        batch.as_deref()
    ));
    assert_eq!(trimmed_lan_value(Some("  ".to_string())), None);
    // Interior whitespace is part of the value, not paste noise.
    assert_eq!(
        trimmed_lan_value(Some(" tenant a ".to_string())),
        Some("tenant a".to_string())
    );
}

#[test]
fn crdt_batch_mixed_with_another_tenants_item_is_refused() {
    // The gate judged only the first item, then the whole batch was
    // inserted into this store's outbox: a batch led by this store's
    // own item smuggled another tenant's mutations in behind it.
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["tenant-a", "tenant-b"]
    ));
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["tenant-a", "tenant-a", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_blank_first_item_does_not_smuggle_another_tenant() {
    // Blank is unstamped and applies on its own, so a blank first item
    // waved the rest of the batch through unjudged.
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["", "tenant-b"]
    ));
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["  ", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_mixing_two_tenants_is_refused_for_unstamped_store() {
    // An unstamped store keeps the legacy apply for a single tenant's
    // batch, but a batch naming two tenants cannot belong to one store.
    assert!(!crdt_batch_belongs_to_store(None, ["tenant-a", "tenant-b"]));
    assert!(!crdt_batch_belongs_to_store(
        Some("  "),
        ["tenant-a", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_padded_same_tenant_applies() {
    assert!(crdt_batch_belongs_to_store(
        Some(" tenant-a "),
        [" tenant-a", "tenant-a ", ""]
    ));
}

#[test]
fn crdt_batch_single_other_tenant_item_is_refused() {
    assert!(!crdt_batch_belongs_to_store(Some("tenant-a"), ["tenant-b"]));
}

#[test]
fn crdt_batch_unstamped_or_empty_keeps_legacy_apply() {
    assert!(crdt_batch_belongs_to_store(Some("tenant-a"), ["", "  "]));
    assert!(crdt_batch_belongs_to_store(None, ["tenant-a"]));
    assert!(crdt_batch_belongs_to_store(
        Some("tenant-a"),
        std::iter::empty()
    ));
    assert!(crdt_batch_belongs_to_store(None, std::iter::empty()));
}
