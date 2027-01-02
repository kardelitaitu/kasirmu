use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

#[test]
fn get_returns_none_for_missing_key() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    assert!(repo.get("nonexistent").unwrap().is_none());
}

#[test]
fn set_and_get_roundtrip() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    repo.set("theme", "dark").unwrap();
    let val = repo.get("theme").unwrap().unwrap();
    assert_eq!(val, "dark");
}

#[test]
fn set_overwrites_existing() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    repo.set("key", "old").unwrap();
    repo.set("key", "new").unwrap();
    let val = repo.get("key").unwrap().unwrap();
    assert_eq!(val, "new");
}

#[test]
fn set_empty_value() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    repo.set("empty", "").unwrap();
    let val = repo.get("empty").unwrap().unwrap();
    assert_eq!(val, "");
}

#[test]
fn multiple_keys_independent() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    repo.set("k1", "v1").unwrap();
    repo.set("k2", "v2").unwrap();
    assert_eq!(repo.get("k1").unwrap().unwrap(), "v1");
    assert_eq!(repo.get("k2").unwrap().unwrap(), "v2");
}

#[test]
fn set_updates_timestamp() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    repo.set("ts-key", "first").unwrap();
    // Setting the same key again should not error (upsert)
    repo.set("ts-key", "second").unwrap();
    assert_eq!(repo.get("ts-key").unwrap().unwrap(), "second");
}

/// The deny list, walked from the crate that owns it — never retyped here.
fn authoritative_deny_list() -> &'static [&'static str] {
    kasirmu_core::settings::keys::SECRET_KEY_DENY_LIST
}

/// MSL-5 closed for the credential arm: the mirror refuses deny-listed
/// keys on write AND read, asking the authoritative predicate through the
/// existing kasirmu-core dependency (no copied deny list). The remaining
/// hazard is narrower: no permission check, no ingest policy, no delta
/// ledger — see the doc comments on both setters.
#[test]
fn set_refuses_every_deny_listed_credential_key() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let deny_list = authoritative_deny_list();
    assert!(
        !deny_list.is_empty(),
        "premise broken: SECRET_KEY_DENY_LIST is empty, so this case pins nothing"
    );
    for key in deny_list {
        let err = repo
            .set(key, "sk_live_cleartext_value")
            .expect_err("deny-listed credential key must refuse");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected validation refusal for {key}, got {err:?}"
        );
        // Nothing landed: no row, no delta.
        let rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key = ?1",
                rusqlite::params![key],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows, 0, "{key} must not be stored");
    }
    // Near-miss spellings fold onto the deny list and refuse too.
    let first = deny_list[0];
    for variant in [first.to_ascii_uppercase(), format!(" {first} ")] {
        assert!(
            repo.set(&variant, "sk_live_cleartext_value").is_err(),
            "near-miss spelling {variant:?} must refuse"
        );
    }
    // An ordinary key still writes.
    repo.set("store.name", "Toko").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
}

#[test]
fn get_refuses_deny_listed_credential_key_even_if_row_exists() {
    let conn = fresh();
    let key = authoritative_deny_list()[0];
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '')",
        rusqlite::params![key, "sk_live_seeded_elsewhere"],
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    let err = repo
        .get(key)
        .expect_err("secret read-back through the mirror must refuse");
    assert!(
        matches!(err, SettingsError::Validation { field: "key", .. }),
        "expected validation refusal, got {err:?}"
    );
    assert!(
        !format!("{err}").contains("sk_live_seeded_elsewhere"),
        "refusal must never echo the value"
    );
    assert!(
        format!("{err}").contains(key),
        "refusal must name the key it refused (validate_key's contract)"
    );
}

/// The scoped form of a credential name is the same credential:
/// `kasirmu-api` stores per-tenant SMTP secrets as
/// `smtp_config:{tenant}` (`scoped_setting_key`), and the canonical
/// identity predicate is deliberately suffix-blind, so the exact-name
/// refusal above never sees the scoped row. This mirror has zero
/// production callers and already refuses stricter than the funnel
/// where a credential is concerned (the `smtp_config` cleartext
/// exception is not replicated), so it refuses the scoped spelling on
/// both doors too: a scoped credential row seeded by another lane
/// must not read back, and no cleartext credential may land under a
/// scoped name. Ordinary scoped keys stay admitted — the refusal is
/// the credential base, not the colon.
#[test]
fn scoped_credential_names_refuse_on_both_doors() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    for key in authoritative_deny_list() {
        let scoped = format!("{key}:tenant-a");
        let err = repo
            .set(&scoped, "cleartext-scoped-value")
            .expect_err("scoped credential name must refuse on write");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected validation refusal for {scoped}, got {err:?}"
        );
        assert!(
            !format!("{err}").contains("cleartext-scoped-value"),
            "refusal must never echo the value"
        );
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '')",
            rusqlite::params![scoped, "seeded-scoped-value"],
        )
        .unwrap();
        let err = repo
            .get(&scoped)
            .expect_err("scoped credential row must not read back");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected validation refusal for {scoped}, got {err:?}"
        );
        assert!(
            !format!("{err}").contains("seeded-scoped-value"),
            "refusal must never echo the value"
        );
    }
    // A case variant of the base folds onto the deny list too.
    let variant = format!(
        "{}:tenant-a",
        authoritative_deny_list()[0].to_ascii_uppercase()
    );
    assert!(
        repo.set(&variant, "cleartext-scoped-value").is_err(),
        "case-variant scoped credential name must refuse"
    );
    // An ordinary scoped key is not a credential and still round-trips.
    repo.set("store.name:branch-a", "Toko Cabang").unwrap();
    assert_eq!(
        repo.get("store.name:branch-a").unwrap().as_deref(),
        Some("Toko Cabang")
    );
}

// ── AGENTS.md section 3: the write sits inside a transaction ────────────

/// Read a sibling source file out of this module own directory.
fn source(relative: &str) -> String {
    let path = format!("{}/{relative}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {path}: {e}"))
}

/// `set` opens a transaction around its write, and that rule is pinned here.
///
/// A runtime assertion cannot carry this one: a single-statement UPSERT is
/// atomic in autocommit too, so both modes give the caller identical
/// behaviour, and rusqlite's `Connection::is_autocommit` is not reachable
/// from a SQL callback safely — `Context` hands over values, not the
/// connection, and this crate is `#![deny(unsafe_code)]` (lib.rs:43).
///
/// So the pin is the one this repo already uses for a contract whose copy must
/// stay honest (gift_cards_dynamic_where_tests.rs: "a copy is only honest while
/// the original still says the same thing"): grade the source. It fails if the
/// body stops opening the transaction before the statement, or stops
/// committing it afterwards — the two ways this door regresses to
/// SET-WRITE-TX-01 or to a write that is silently rolled back on drop.
#[test]
fn set_writes_inside_a_transaction() {
    let text = source("src/repository.rs");
    let (_, body) = text
        .split_once("pub fn set(")
        .expect("repository.rs still defines set");
    let open = body
        .find("TransactionBehavior::Immediate")
        .expect("set must open an immediate transaction (SET-WRITE-TX-01)");
    let write = body
        .find("INSERT INTO settings")
        .expect("set must still issue its UPSERT");
    let commit = body
        .find("tx.commit()?")
        .expect("set must commit and propagate a commit failure, never swallow it");
    assert!(
        open < write,
        "the transaction must open before the write it wraps"
    );
    assert!(
        write < commit,
        "the write must sit inside the transaction that commits"
    );
}

// ── P3.2/P3.5: the repository is namespace-checked ──────────────────────

/// The wrap must not have widened the module's reach. The repository's own
/// statements pass the ownership check; a statement that reached for another
/// vertical's table through the same handle would be refused before it ran.
#[test]
fn the_repository_is_scoped_to_its_own_namespace() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let conn = fresh();
    let ns = NamespacedStore::new(Store::new(&conn), ModuleId("settings"), Grants::none());

    // Own table: the shape `SettingsRepository` actually issues.
    ns.own()
        .query(
            "SELECT value FROM settings WHERE key = ?1",
            rusqlite::params!["k"],
            |row| row.get::<_, String>(0),
        )
        .expect("settings must be allowed to read its own table");

    // Foreign table through the same handle: refused.
    let err = ns
        .own()
        .query("SELECT id FROM sales", [], |row| row.get::<_, String>(0))
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
        "expected Foreign on sales, got {err:?}"
    );
}

#[test]
fn set_and_get_refuse_empty_or_padded_key() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    // A padded/empty key writes a row no canonical reader reads; the
    // tracked funnel refuses these shapes, so the mirror must too.
    for key in ["", "   ", " store.name", "store.name ", "\tstore.name"] {
        let err = repo
            .set(key, "Toko")
            .expect_err("empty/padded key must refuse on write");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected validation refusal for {key:?}, got {err:?}"
        );
        assert!(
            repo.get(key).is_err(),
            "empty/padded key {key:?} must refuse on read"
        );
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0, "no malformed-key row may land");
    repo.set("store.name", "Toko").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
}

// ── Storage failures must never masquerade as absence or success ───────

/// A missing settings table is a storage failure, not "no such key":
/// `get` must surface the error instead of returning `Ok(None)`, which a
/// caller would read as "setting unset" and silently fall back.
#[test]
fn get_surfaces_storage_failure_instead_of_none() {
    let conn = fresh();
    conn.execute_batch("DROP TABLE settings").unwrap();
    let repo = SettingsRepository::new(&conn);
    let err = repo
        .get("store.name")
        .expect_err("a dropped settings table must not read as an unset key");
    assert!(
        matches!(err, SettingsError::Db(_) | SettingsError::Namespace(_)),
        "expected a storage error, got {err:?}"
    );
}

/// The write face of the same rule: `set` against a missing table must
/// refuse, never report a write that did not land.
#[test]
fn set_surfaces_storage_failure_instead_of_success() {
    let conn = fresh();
    conn.execute_batch("DROP TABLE settings").unwrap();
    let repo = SettingsRepository::new(&conn);
    let err = repo
        .set("store.name", "Toko")
        .expect_err("a dropped settings table must not accept a write");
    assert!(
        matches!(err, SettingsError::Db(_) | SettingsError::Namespace(_)),
        "expected a storage error, got {err:?}"
    );
}

/// A row whose value is not text (a BLOB seeded by another door; NULL is
/// already refused by the schema's NOT NULL constraint) is corrupt data,
/// not an unset key and not an empty string: `get` must surface it.
#[test]
fn get_surfaces_non_text_value_instead_of_none_or_empty() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, x'00ff', '')",
        rusqlite::params!["store.name"],
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    let err = repo
        .get("store.name")
        .expect_err("a non-text stored value must not read as unset or empty");
    assert!(
        matches!(err, SettingsError::Db(_) | SettingsError::Namespace(_)),
        "expected a storage error, got {err:?}"
    );
}

/// A caller already holding a transaction: `set` opens its own, so the
/// nested BEGIN must surface as an error — never a silent write outside
/// either transaction — and the caller's transaction must stay usable.
/// The credential refusal is decided before any BEGIN, so its answer is
/// the same validation refusal whether or not a transaction is open
/// (the tracked funnel pins the same ordering).
#[test]
fn set_inside_caller_transaction_refuses_without_breaking_it() {
    let mut conn = fresh();
    let tx = conn.transaction().unwrap();
    let repo = SettingsRepository::new(&tx);
    let secret = authoritative_deny_list()[0];
    let err = repo
        .set(secret, "sk_live_cleartext_value")
        .expect_err("credential key must refuse inside a caller transaction too");
    assert!(
        matches!(err, SettingsError::Validation { field: "key", .. }),
        "credential refusal must not depend on an open transaction, got {err:?}"
    );
    let err = repo
        .set("store.name", "Toko")
        .expect_err("nested transaction must surface, not silently write");
    assert!(
        matches!(err, SettingsError::Db(_) | SettingsError::Namespace(_)),
        "expected a storage error, got {err:?}"
    );
    drop(repo);
    tx.commit().unwrap();
    let repo = SettingsRepository::new(&conn);
    assert!(
        repo.get("store.name").unwrap().is_none(),
        "the refused nested write must not have landed"
    );
    repo.set("store.name", "Toko").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
}

/// `set_updates_timestamp` above never reads the column its name claims:
/// mutation (2026-12-29) showed keeping the old `updated_at` on overwrite,
/// or writing an empty one, both survived the whole suite. The stamp is
/// the only freshness signal a reader of this table has, so pin the column
/// itself: a parseable, current RFC 3339 stamp on insert, restamped on
/// overwrite.
#[test]
fn set_stamps_a_current_updated_at_on_insert_and_overwrite() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let stamp = |conn: &Connection| -> String {
        conn.query_row(
            "SELECT updated_at FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    let earliest = chrono::Utc::now().timestamp() - 60;

    repo.set("store.name", "Toko").unwrap();
    let inserted = stamp(&conn);
    let parsed = chrono::DateTime::parse_from_rfc3339(&inserted)
        .unwrap_or_else(|e| panic!("updated_at must be RFC 3339, got {inserted:?}: {e}"));
    assert!(
        parsed.timestamp() >= earliest,
        "insert must stamp the current time, got {inserted}"
    );
    // Mutation (2026-12-30): SecondsFormat::Secs and a non-Z offset
    // both survived the parse-and-current checks above. Canonical
    // writers stamp this column as 24-char millis-Z
    // (strftime('%Y-%m-%dT%H:%M:%fZ')), and stamps are compared as
    // strings: a secs stamp sorts after a millis stamp from the
    // same second ('Z' > '.'), inverting freshness order.
    assert!(
        inserted.len() == 24 && inserted.ends_with('Z') && inserted.as_bytes()[19] == b'.',
        "insert stamp must be canonical millis-Z, got {inserted}"
    );

    conn.execute(
        "UPDATE settings SET updated_at = '2000-01-01T00:00:00.000Z' WHERE key = 'store.name'",
        [],
    )
    .unwrap();
    repo.set("store.name", "Toko Baru").unwrap();
    let restamped = stamp(&conn);
    assert_ne!(
        restamped, "2000-01-01T00:00:00.000Z",
        "overwrite must restamp updated_at, not keep the old stamp"
    );
    let parsed = chrono::DateTime::parse_from_rfc3339(&restamped)
        .unwrap_or_else(|e| panic!("updated_at must be RFC 3339, got {restamped:?}: {e}"));
    assert!(
        parsed.timestamp() >= earliest,
        "overwrite must stamp the current time, got {restamped}"
    );
    assert!(
        restamped.len() == 24 && restamped.ends_with('Z') && restamped.as_bytes()[19] == b'.',
        "overwrite stamp must be canonical millis-Z, got {restamped}"
    );
}

/// Validation is decided before the table is touched (`validate_key`'s own
/// contract), so a refused key answers Validation even when storage is
/// broken — never a Db error that sends an operator hunting storage for
/// what is really a refused credential or malformed key. Mutation
/// (2026-12-29): validating after the query survived every other test.
#[test]
fn get_refusal_precedes_storage_failure() {
    let conn = fresh();
    conn.execute_batch("DROP TABLE settings").unwrap();
    let repo = SettingsRepository::new(&conn);
    for key in [authoritative_deny_list()[0], "", " store.name"] {
        let err = repo
            .get(key)
            .expect_err("refused key must refuse even with broken storage");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected validation refusal for {key:?}, got {err:?}"
        );
    }
}

/// Mutation (2026-12-30): `key LIKE ?1` in `get` survived the whole
/// suite — no test read with a pattern-shaped or case-variant key. A
/// settings key is an exact identity: a wildcard read must not return
/// some other row (potentially one this door refuses by name), and a
/// case variant names a different row, not this one.
#[test]
fn get_matches_the_key_exactly_not_as_a_pattern() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    repo.set("store.name", "Toko").unwrap();
    for key in ["%", "store%", "store_nam_", "STORE.NAME", "Store.Name"] {
        assert_eq!(
            repo.get(key).unwrap(),
            None,
            "get({key:?}) must not match the store.name row"
        );
    }
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
}

/// Mutation (2026-12-30): trimming the stored value, and lower-casing
/// the key on either door, both survived — every fixture value was
/// already trimmed and every fixture key already lower-case. Free-text
/// values are stored verbatim (the funnel's own contract for unknown
/// keys), and keys differing only by case are distinct rows: folding
/// either would silently merge or rewrite configuration.
#[test]
fn set_stores_the_value_verbatim_under_the_exact_key() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    repo.set("Store.Name", "  Toko  ").unwrap();
    repo.set("store.name", "other").unwrap();
    assert_eq!(repo.get("Store.Name").unwrap().as_deref(), Some("  Toko  "));
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("other"));
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 2, "case-variant keys must stay distinct rows");
}

/// The tracked funnel refuses typed garbage and out-of-bounds rows
/// through `Settings::validated_value`: a planted `currency.default`
/// re-denominates the store, a negative `credit.max_limit` reads as no
/// ceiling at checkout, an unknown `tax.rounding_mode` silently falls
/// back at read time, and unbounded keys/values grow the table without
/// limit. This mirror asked none of that, so the same rows landed
/// through this door. It must ask the same question and store the
/// canonicalised value the funnel would store.
#[test]
fn set_asks_the_canonical_typed_and_bounds_gate() {
    use kasirmu_core::settings::keys::{CREDIT_MAX_LIMIT, DEFAULT_CURRENCY, TAX_ROUNDING_MODE};

    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    for (key, value) in [
        (DEFAULT_CURRENCY, "us d"),
        (CREDIT_MAX_LIMIT, "-1"),
        (CREDIT_MAX_LIMIT, "lots"),
        (TAX_ROUNDING_MODE, "HALF_UP"),
        ("store name", "Toko"),
    ] {
        let err = repo
            .set(key, value)
            .expect_err("typed garbage / malformed key must refuse");
        // Mutation (2026-12-30): mapping every gate refusal to field
        // "key" survived — the loop matched any Validation. The gate
        // refuses these on the value, and callers highlight by field,
        // so the propagated field is part of the refusal.
        assert!(
            matches!(err, SettingsError::Validation { field: "value", .. }),
            "expected value-field validation refusal for {key}={value:?}, got {err:?}"
        );
    }
    let long_key = "k".repeat(129);
    assert!(
        repo.set(&long_key, "v").is_err(),
        "over-long key must refuse"
    );
    let oversized = "x".repeat(64 * 1024 + 1);
    assert!(
        repo.set("future.note", &oversized).is_err(),
        "oversized value must refuse"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0, "no refused row may land");

    // Spelling variants the funnel canonicalises land canonicalised,
    // not verbatim and not refused.
    repo.set(DEFAULT_CURRENCY, " idr ").unwrap();
    assert_eq!(repo.get(DEFAULT_CURRENCY).unwrap().as_deref(), Some("IDR"));
    repo.set(CREDIT_MAX_LIMIT, " +007500 ").unwrap();
    assert_eq!(repo.get(CREDIT_MAX_LIMIT).unwrap().as_deref(), Some("7500"));
}

/// Mutation (2026-12-30): embedding `"{}"` instead of the manifest, or
/// building the repository with `Grants::none()`, both survived — the
/// repository only touches its own table, which needs no grant, so no
/// runtime assertion can tell them apart today. The wiring is still the
/// Phase 4 P4.1 contract (the grant set derives from the same manifest
/// the governance checker reads, on both the read handle and the
/// transactional write handle), so grade the source, as
/// `set_writes_inside_a_transaction` does for its contract.
#[test]
fn repository_grants_derive_from_the_embedded_manifest() {
    let text = source("src/repository.rs");
    assert!(
        text.contains("const MANIFEST: &str = include_str!(\"../manifest.json\");"),
        "the embedded manifest must be this module's own manifest.json"
    );
    assert_eq!(
        text.matches("Grants::from_manifest_json(OWNER, MANIFEST)")
            .count(),
        2,
        "both repository handles must derive grants from the manifest"
    );
    // And the manifest being embedded still declares the capabilities
    // the repository exercises, so the derivation is not vacuous.
    let manifest = source("manifest.json");
    for capability in ["\"read:settings\"", "\"write:settings\""] {
        assert!(
            manifest.contains(capability),
            "manifest must declare {capability}"
        );
    }
}

/// Twin parity with the canonical local write (`Settings::set` in
/// platform-core): a local edit stamps itself as the winning origin
/// `(now, trimmed sync_terminal_id)`, so a remote write older than the
/// edit cannot overwrite it on arrival (the ingest WHERE admits any
/// canonical stamp over a NULL origin, and any stamp newer than a stale
/// one). This mirror's UPSERT named neither origin column: an insert
/// landed unstamped (NULL) and an overwrite kept the previous writer's
/// origin, so the new value travelled under the old identity and a
/// stale remote write could still win over it.
#[test]
fn set_stamps_the_canonical_origin_like_the_local_funnel() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let origin = |conn: &Connection, key: &str| -> (Option<String>, Option<String>, String) {
        conn.query_row(
            "SELECT origin_created_at, origin_terminal_id, updated_at \
             FROM settings WHERE key = ?1",
            rusqlite::params![key],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    };

    // Paired terminal, stored padded: the stamp carries the trimmed
    // identity the canonical reader recognises, never the padding.
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '')",
        rusqlite::params!["sync_terminal_id", " term-a "],
    )
    .unwrap();

    // Insert: stamped, not NULL.
    repo.set("store.name", "Toko").unwrap();
    let (created, terminal, updated) = origin(&conn, "store.name");
    assert_eq!(
        created.as_deref(),
        Some(updated.as_str()),
        "insert must stamp origin_created_at with the write instant"
    );
    assert_eq!(
        terminal.as_deref(),
        Some("term-a"),
        "insert must stamp the trimmed sync_terminal_id as origin"
    );

    // Overwrite of a row carrying another writer's old origin: the
    // stamp moves to this write, it does not keep the old identity.
    conn.execute(
        "UPDATE settings SET origin_created_at = '2000-01-01T00:00:00.000Z', \
         origin_terminal_id = 'term-old' WHERE key = 'store.name'",
        [],
    )
    .unwrap();
    repo.set("store.name", "Toko Baru").unwrap();
    let (created, terminal, updated) = origin(&conn, "store.name");
    assert_eq!(
        created.as_deref(),
        Some(updated.as_str()),
        "overwrite must restamp origin_created_at, not keep the old stamp"
    );
    assert_eq!(
        terminal.as_deref(),
        Some("term-a"),
        "overwrite must restamp origin_terminal_id, not keep term-old"
    );

    // Unpaired (whitespace-only identity reads as unpaired): the stamp
    // is the empty terminal id at the write instant — still a stamp a
    // stale remote write must beat, never NULL.
    conn.execute(
        "UPDATE settings SET value = '   ' WHERE key = 'sync_terminal_id'",
        [],
    )
    .unwrap();
    repo.set("store.city", "Kediri").unwrap();
    let (created, terminal, updated) = origin(&conn, "store.city");
    assert_eq!(created.as_deref(), Some(updated.as_str()));
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "unpaired terminal stamps the empty id, not NULL"
    );

    // No identity row at all: same empty-id stamp, never NULL.
    conn.execute("DELETE FROM settings WHERE key = 'sync_terminal_id'", [])
        .unwrap();
    repo.set("store.zip", "64100").unwrap();
    let (created, terminal, updated) = origin(&conn, "store.zip");
    assert_eq!(created.as_deref(), Some(updated.as_str()));
    assert_eq!(terminal.as_deref(), Some(""));
}

/// The canonical local write degrades to the unstamped UPSERT on a
/// pre-origin-stamp table shape (unmigrated fixture databases) instead
/// of failing the write; the mirror must not narrow that door.
#[test]
fn set_degrades_on_a_pre_origin_stamp_table_shape() {
    let conn = fresh();
    conn.execute_batch(
        "ALTER TABLE settings DROP COLUMN origin_created_at; \
         ALTER TABLE settings DROP COLUMN origin_terminal_id;",
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    repo.set("store.name", "Toko").unwrap();
    repo.set("store.name", "Toko Baru").unwrap();
    assert_eq!(
        repo.get("store.name").unwrap().as_deref(),
        Some("Toko Baru")
    );
}

/// Mutation (2026-12-31): trimming the origin terminal id with SQLite's
/// default `TRIM` (spaces only) survived — every padded fixture used
/// spaces. The canonical stamp trims the full ASCII whitespace set
/// (`char(9, 10, 11, 12, 13, 32)`), because a stored identity padded
/// with tabs or newlines still names the same terminal; stamping the
/// padding would mint a pseudo-terminal no reader recognises, and a
/// stale remote write could then win over this edit.
#[test]
fn set_stamps_terminal_id_trimmed_of_ascii_whitespace() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '')",
        rusqlite::params!["sync_terminal_id", "\t\n term-a \r\n"],
    )
    .unwrap();
    repo.set("store.name", "Toko").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some("term-a"),
        "tab/newline padding must not reach the origin stamp"
    );

    // Whitespace-only in the same charset reads as unpaired: empty id.
    conn.execute(
        "UPDATE settings SET value = ?1 WHERE key = 'sync_terminal_id'",
        rusqlite::params!["\t\n\r"],
    )
    .unwrap();
    repo.set("store.city", "Kediri").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.city'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "a control-whitespace-only identity stamps as unpaired"
    );

    // Mutation (2026-12-31): dropping VT/FF (char 11/12) from the
    // TRIM charset survived — the fixtures above pad with tab,
    // newline, carriage return, and space only. Rust's trim (the
    // canonical reader) treats VT/FF as whitespace too, so an
    // identity padded with them still names the same terminal.
    conn.execute(
        "UPDATE settings SET value = ?1 WHERE key = 'sync_terminal_id'",
        rusqlite::params!["\u{b}\u{c}term-a\u{c}\u{b}"],
    )
    .unwrap();
    repo.set("store.region", "Jawa Timur").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.region'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some("term-a"),
        "VT/FF padding must not reach the origin stamp"
    );

    conn.execute(
        "UPDATE settings SET value = ?1 WHERE key = 'sync_terminal_id'",
        rusqlite::params!["\u{b}\u{c}"],
    )
    .unwrap();
    repo.set("store.country", "ID").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.country'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "a VT/FF-only identity stamps as unpaired"
    );
}

/// Mutation (2026-12-31): broadening the degrade arm to any storage
/// error survived — the only failure fixtures were a dropped table
/// (where the fallback fails too) and the pre-stamp shape (where it
/// must succeed). The fallback is for that one shape only: a stamped
/// write refused for any other reason must surface, never silently
/// land unstamped and lose the origin a stale remote write must beat.
#[test]
fn set_degrade_arm_is_only_for_the_pre_stamp_shape() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TRIGGER refuse_stamped BEFORE INSERT ON settings \
         WHEN NEW.origin_created_at IS NOT NULL \
         BEGIN SELECT RAISE(ABORT, 'stamped writes refused'); END;",
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    let err = repo
        .set("store.name", "Toko")
        .expect_err("a non-shape refusal must surface, not degrade");
    assert!(
        matches!(err, SettingsError::Db(_) | SettingsError::Namespace(_)),
        "expected a storage error, got {err:?}"
    );
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0, "the refused write must not land unstamped");

    conn.execute_batch("DROP TRIGGER refuse_stamped").unwrap();
    repo.set("store.name", "Toko").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
}

/// Mutation (2026-12-31): the degrade fallback writing an empty
/// `updated_at` on insert, or keeping the old stamp on overwrite, both
/// survived — the shape test only read the value back. The fallback
/// is still a write door: its stamp is the freshness signal on a
/// pre-stamp database exactly as on a migrated one.
#[test]
fn set_degrade_fallback_stamps_updated_at_on_insert_and_overwrite() {
    let conn = fresh();
    conn.execute_batch(
        "ALTER TABLE settings DROP COLUMN origin_created_at; \
         ALTER TABLE settings DROP COLUMN origin_terminal_id;",
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    let stamp = |conn: &Connection| -> String {
        conn.query_row(
            "SELECT updated_at FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    let earliest = chrono::Utc::now().timestamp() - 60;

    repo.set("store.name", "Toko").unwrap();
    let inserted = stamp(&conn);
    assert!(
        inserted.len() == 24 && inserted.ends_with('Z') && inserted.as_bytes()[19] == b'.',
        "fallback insert must stamp canonical millis-Z, got {inserted:?}"
    );
    let parsed = chrono::DateTime::parse_from_rfc3339(&inserted).unwrap();
    assert!(parsed.timestamp() >= earliest, "stamp must be current");

    conn.execute(
        "UPDATE settings SET updated_at = '2000-01-01T00:00:00.000Z' WHERE key = 'store.name'",
        [],
    )
    .unwrap();
    repo.set("store.name", "Toko Baru").unwrap();
    let restamped = stamp(&conn);
    assert_ne!(
        restamped, "2000-01-01T00:00:00.000Z",
        "fallback overwrite must restamp, not keep the old stamp"
    );
    let parsed = chrono::DateTime::parse_from_rfc3339(&restamped).unwrap();
    assert!(parsed.timestamp() >= earliest, "restamp must be current");
}

/// Mutation (2026-12-31): weakening the `rows == 0` guard survived —
/// it was documented unreachable, so nothing exercised it. It is
/// reachable: a `RAISE(IGNORE)` trigger makes the UPSERT match no
/// row without erroring. The guard is what stops that from reporting
/// a write that never landed; pin the refusal and the empty table.
#[test]
fn set_refuses_when_the_write_matches_no_row() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TRIGGER ignore_writes BEFORE INSERT ON settings \
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    let err = repo
        .set("store.name", "Toko")
        .expect_err("a zero-row write must refuse, not report success");
    assert!(
        matches!(err, SettingsError::Validation { field: "key", .. }),
        "expected the no-row validation refusal, got {err:?}"
    );
    assert!(
        repo.get("store.name").unwrap().is_none(),
        "nothing may land behind the refusal"
    );

    conn.execute_batch("DROP TRIGGER ignore_writes").unwrap();
    repo.set("store.name", "Toko").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
}

/// Mutation (2026-12-31): broadening the degrade match to any message
/// containing "column", and dropping the "no such column" disjunct,
/// both survived — the fixtures only produced the real INSERT-shaped
/// missing-column wording and a refusal naming neither phrase. The
/// two phrases are the contract this door shares with the canonical
/// funnel: a refusal that merely mentions a column must surface
/// (never land unstamped), and the SELECT-shaped missing-column
/// wording degrades like the INSERT-shaped one. A trigger stands in
/// for the storage layer reporting each shape.
#[test]
fn set_degrade_arm_matches_only_the_missing_column_phrases() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    conn.execute_batch(
        "CREATE TRIGGER refuse_stamped BEFORE INSERT ON settings \
         WHEN NEW.origin_created_at IS NOT NULL \
         BEGIN SELECT RAISE(ABORT, 'column policy refusal'); END;",
    )
    .unwrap();
    let err = repo
        .set("store.name", "Toko")
        .expect_err("a refusal merely mentioning a column must surface, not degrade");
    assert!(
        matches!(err, SettingsError::Db(_) | SettingsError::Namespace(_)),
        "expected a storage error, got {err:?}"
    );
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0, "the refused write must not land unstamped");

    conn.execute_batch(
        "DROP TRIGGER refuse_stamped; \
         CREATE TRIGGER refuse_stamped BEFORE INSERT ON settings \
         WHEN NEW.origin_created_at IS NOT NULL \
         BEGIN SELECT RAISE(ABORT, 'no such column: origin_created_at'); END;",
    )
    .unwrap();
    repo.set("store.name", "Toko").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
    let origin: Option<String> = conn
        .query_row(
            "SELECT origin_created_at FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(origin, None, "the degraded write lands unstamped");
}

/// Mutation (2026-12-31): ignoring the degrade fallback's error
/// (`unwrap_or(0)`) survived — every fallback fixture succeeded, and
/// the dropped-table fixture never reaches the fallback. On a
/// pre-stamp shape whose fallback write is itself refused, the
/// storage error must surface as itself, not be reclassified as the
/// zero-row validation refusal, which would send an operator hunting
/// a malformed key for what is a storage failure.
#[test]
fn set_degrade_fallback_surfaces_its_own_storage_failure() {
    let conn = fresh();
    conn.execute_batch(
        "ALTER TABLE settings DROP COLUMN origin_created_at; \
         ALTER TABLE settings DROP COLUMN origin_terminal_id; \
         CREATE TRIGGER refuse_writes BEFORE INSERT ON settings \
         BEGIN SELECT RAISE(ABORT, 'writes refused'); END;",
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    let err = repo
        .set("store.name", "Toko")
        .expect_err("a refused fallback write must surface");
    assert!(
        matches!(err, SettingsError::Db(_) | SettingsError::Namespace(_)),
        "expected a storage error, got {err:?}"
    );
    assert!(
        repo.get("store.name").unwrap().is_none(),
        "nothing may land behind the refusal"
    );

    conn.execute_batch("DROP TRIGGER refuse_writes").unwrap();
    repo.set("store.name", "Toko").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
}

/// The tracked funnel asks the table-capacity question
/// (`Settings::settings_capacity_refusal`) after the typed/bounds gate:
/// a table already holding the per-namespace cap refuses a NEW key in
/// that namespace, while overwriting an existing row still lands
/// (growth-only refusal). This mirror asked only the per-row gate, so
/// it could grow the table past every cap the funnel enforces —
/// 8192 keys, 2048 per namespace, 16 MiB total — one row at a time.
#[test]
fn set_asks_the_table_capacity_gate() {
    let conn = fresh();
    // Seed one namespace exactly at its cap through direct SQL (the
    // rows a flooded table would already hold), bypassing every door.
    conn.execute_batch(
        "WITH RECURSIVE seq(n) AS ( \
             SELECT 0 UNION ALL SELECT n + 1 FROM seq WHERE n < 2047 \
         ) \
         INSERT INTO settings (key, value, updated_at) \
         SELECT 'flood.k' || printf('%04d', n), 'v', '' FROM seq;",
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);

    let err = repo
        .set("flood.new", "v")
        .expect_err("a new key past the namespace cap must refuse");
    assert!(
        matches!(err, SettingsError::Validation { field: "value", .. }),
        "expected value-field capacity refusal, got {err:?}"
    );
    assert!(
        repo.get("flood.new").unwrap().is_none(),
        "the refused row must not land"
    );

    // Growth-only: overwriting a row already in the capped namespace
    // still lands, and a new key in another namespace is unaffected.
    repo.set("flood.k0000", "w").unwrap();
    assert_eq!(repo.get("flood.k0000").unwrap().as_deref(), Some("w"));
    repo.set("other.new", "v").unwrap();
    assert_eq!(repo.get("other.new").unwrap().as_deref(), Some("v"));
}

/// The canonical typed-value gate matches its money/tax keys by exact
/// spelling, and every canonical reader reads the exact spelling too.
/// A case variant (`CREDIT.MAX_LIMIT`) therefore slips past the gate
/// as an unknown free-text key and lands as a distinct row no reader
/// reads: the write reports success, the credit ceiling / default
/// currency / tax rounding it meant to set never moves, and even a
/// garbage value (`-1`, which exact-spelling refuses as no-ceiling)
/// is stored verbatim, ready to activate if any reader ever folds.
/// The mirror refuses the variant spelling on both doors instead;
/// exact typed keys and case variants of ordinary keys are unaffected
/// (the latter stay distinct rows, pinned above).
#[test]
fn typed_key_case_variants_refuse_on_both_doors() {
    use kasirmu_core::settings::keys::{
        CREDIT_MAX_LIMIT, CREDIT_REMINDER_INTERVAL, DEFAULT_CURRENCY, RATE_SYNC_BASE_CURRENCY,
        RECEIPT_MARGIN_BOTTOM, RECEIPT_MARGIN_LEFT, RECEIPT_MARGIN_RIGHT, RECEIPT_MARGIN_TOP,
        TAX_ROUNDING_MODE,
    };

    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    repo.set(CREDIT_MAX_LIMIT, "100").unwrap();

    // A value that is valid under the exact spelling, so only the
    // variant spelling itself can be the reason for refusal.
    // `store.default_currency` is the legacy fallback currency key the
    // gate also types; its constant is crate-private upstream.
    for (key, value) in [
        (DEFAULT_CURRENCY, "IDR"),
        ("store.default_currency", "IDR"),
        (RATE_SYNC_BASE_CURRENCY, "IDR"),
        (CREDIT_MAX_LIMIT, "7500"),
        (CREDIT_REMINDER_INTERVAL, "24"),
        (RECEIPT_MARGIN_TOP, "1"),
        (RECEIPT_MARGIN_BOTTOM, "1"),
        (RECEIPT_MARGIN_LEFT, "1"),
        (RECEIPT_MARGIN_RIGHT, "1"),
        (TAX_ROUNDING_MODE, "half_up"),
    ] {
        let variant = key.to_ascii_uppercase();
        let err = repo
            .set(&variant, value)
            .expect_err("case variant of a typed key must refuse");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {variant}, got {err:?}"
        );
        let err = repo
            .get(&variant)
            .expect_err("case variant of a typed key must refuse on read too");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal reading {variant}, got {err:?}"
        );
    }

    // The garbage the exact spelling refuses must not land under the
    // variant either, and the canonical row is untouched.
    assert!(repo.set("Credit.Max_Limit", "-1").is_err());
    assert_eq!(repo.get(CREDIT_MAX_LIMIT).unwrap().as_deref(), Some("100"));
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "no variant row may land");
}

/// Manager-owned keys are refused by every generic settings door on
/// both shells (`manager_owned_key_refusal` in platform-core): writing
/// `local_api.enabled` behind the Local API manager is a fail-open
/// intent, `lan_server.bind` widens a listener with no PSK change,
/// and the audit-sweep marker row is what lets the immutable-audit
/// trigger allow deletes. The mirror asked the credential and
/// typed-value questions but not this one, so all three landed here.
/// Reads stay as the bridge read door has them: a manager-owned
/// non-credential row seeded by its manager still reads back.
#[test]
fn set_refuses_manager_owned_keys_but_get_still_reads_them() {
    use kasirmu_core::settings::keys::{AUDIT_SWEEP_MARKER_KEY, LAN_SERVER_BIND};

    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    // Seeded by the owning manager, not through this door.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, 'false')",
        rusqlite::params!["local_api.enabled"],
    )
    .unwrap();

    for key in [
        "local_api.enabled",
        LAN_SERVER_BIND,
        AUDIT_SWEEP_MARKER_KEY,
        // The shared fold: a case variant names the same manager key
        // to the refusal, even though storage would keep it distinct.
        "Local_API.Enabled",
        "LAN_SERVER.BIND",
        "AUDIT.RETENTION_SWEEP_ACTIVE",
    ] {
        let err = repo
            .set(key, "true")
            .expect_err("manager-owned key must refuse on the mirror write door");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {key}, got {err:?}"
        );
    }

    // Nothing landed and the manager-seeded row is untouched.
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "no manager-owned row may land through the mirror");
    assert_eq!(
        repo.get("local_api.enabled").unwrap().as_deref(),
        Some("false"),
        "manager-owned non-credential rows still read back, as on the bridge door"
    );

    // The prefix boundary is exact: a merely similar ordinary key is
    // not manager-owned and still writes.
    repo.set("local_api_x.enabled", "true").unwrap();
    assert_eq!(
        repo.get("local_api_x.enabled").unwrap().as_deref(),
        Some("true")
    );
}

/// Device-bound identity keys (`NON_EXPORTABLE_DEVICE_KEYS` in
/// platform-core) name this install: `sync_terminal_id` is the
/// cleartext half of the client-credentials pair, `machine_id` is a
/// KDF factor, and `hardware_fingerprint` binds the trial/licence
/// identity. The CLI settings door refuses them as never writable;
/// this mirror has no permission check at all, so admitting them
/// lets any future caller re-identity the install (duplicate
/// terminal registration, changed KDF factor) through a generic
/// key-value write. Reads stay allowed, as on the canonical
/// `get_setting` surface: identifiers are not credentials.
#[test]
fn set_refuses_device_identity_keys_but_get_still_reads_them() {
    use kasirmu_core::settings::keys::NON_EXPORTABLE_DEVICE_KEYS;

    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    // Seeded by the owning machinery, not through this door.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('sync_terminal_id', 'term-a')",
        [],
    )
    .unwrap();

    for key in NON_EXPORTABLE_DEVICE_KEYS {
        let err = repo
            .set(key, "planted-identity")
            .expect_err("device identity key must refuse on the mirror write door");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {key}, got {err:?}"
        );
        // The shared fold: a case variant names the same identity
        // key to the refusal, even though storage keeps it distinct.
        let variant = key.to_ascii_uppercase();
        let err = repo
            .set(&variant, "planted-identity")
            .expect_err("case variant of a device identity key must refuse");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {variant}, got {err:?}"
        );
    }

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        rows, 1,
        "no device identity row may land through the mirror"
    );
    assert_eq!(
        repo.get("sync_terminal_id").unwrap().as_deref(),
        Some("term-a"),
        "device identity rows still read back, as on the canonical surface"
    );
}

/// The scoped spelling of a device-identity name is the same
/// identity under a tenant suffix, exactly as with credentials
/// above: `device_base` is deliberately suffix-blind, so the
/// exact-name refusal never sees `machine_id:tenant-a`. Admitted,
/// the row also escapes the portable-package exclusion, which asks
/// the same suffix-blind predicate (`load_exportable`): a caller
/// that reads this install's `machine_id` (identifiers stay
/// readable) could plant it under a scoped name and ship the KDF
/// factor / terminal identity to another install in a package the
/// exact name can never enter. The mirror refuses the scoped
/// spelling on write, asking `device_base` about the base before
/// the first colon rather than restating the list. Reads stay
/// allowed, matching the exact-name door: identifiers are not
/// credentials. Ordinary scoped keys stay admitted.
#[test]
fn set_refuses_scoped_device_identity_names_but_get_still_reads() {
    use kasirmu_core::settings::keys::NON_EXPORTABLE_DEVICE_KEYS;

    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    for key in NON_EXPORTABLE_DEVICE_KEYS {
        let scoped = format!("{key}:tenant-a");
        let err = repo
            .set(&scoped, "planted-identity")
            .expect_err("scoped device identity name must refuse on write");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {scoped}, got {err:?}"
        );
        assert!(
            !format!("{err}").contains("planted-identity"),
            "refusal must never echo the value"
        );
        // A case variant of the base folds onto the list too.
        let variant = format!("{}:tenant-a", key.to_ascii_uppercase());
        assert!(
            repo.set(&variant, "planted-identity").is_err(),
            "case-variant scoped device identity name must refuse: {variant}"
        );
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        rows, 0,
        "no scoped identity row may land through the mirror"
    );

    // A scoped identity row seeded by the owning machinery still
    // reads back, as the exact name does.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('machine_id:tenant-a', 'm-1')",
        [],
    )
    .unwrap();
    assert_eq!(
        repo.get("machine_id:tenant-a").unwrap().as_deref(),
        Some("m-1"),
        "scoped identity rows still read back, as on the canonical surface"
    );
    // An ordinary scoped key is not an identity and still round-trips.
    repo.set("store.name:branch-a", "Toko Cabang").unwrap();
}

/// Peer-named hazard keys (`is_peer_named_hazard_key` in
/// platform-core) are the names no untrusted lane may plant:
/// `sync_server_url` is where the sync bearer credential is sent,
/// `pg_sync.*` repoints the transport, `report_schedule` /
/// `cloud_export_config` redirect report email and cloud export,
/// and the `device.` / `crl.` / `machine.` / `hardware.` families
/// carry revocation and attestation state. This mirror has no
/// permission check and no ingest policy, so its caller is
/// untrusted-equivalent: admitting these names is the same
/// plant-a-destination hole the RemoteSync arm refuses. The typed
/// credit keys stay writable — the canonical typed-value gate
/// governs them, and the `credit.` hazard prefix exists for the
/// peer lane, not to disable the local ceiling door.
#[test]
fn set_refuses_peer_named_hazard_keys_but_typed_credit_still_writes() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);

    for key in [
        "sync_server_url",
        "sync_enabled",
        "pg_sync.host",
        "pg_sync.enabled",
        "report_schedule",
        "cloud_export_config",
        "report_delivery:weekly",
        "device.revoked",
        "crl.version",
        "machine.attestation",
        "hardware.fingerprint",
        "media.destination",
        "printer.destination",
        "credit.untyped_knob",
        // The shared fold: a case variant names the same hazard.
        "Sync_Server_URL",
        "PG_SYNC.HOST",
    ] {
        let err = repo
            .set(key, "https://planted.example")
            .expect_err("peer-named hazard key must refuse on the mirror write door");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {key}, got {err:?}"
        );
    }

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0, "no hazard row may land through the mirror");

    // The typed credit door this mirror explicitly supports is
    // not collateral damage of the `credit.` hazard prefix.
    repo.set("credit.max_limit", "7500").unwrap();
    assert_eq!(
        repo.get("credit.max_limit").unwrap().as_deref(),
        Some("7500")
    );
    repo.set("credit.reminder_interval", "24").unwrap();
}

/// The scoped spelling of a peer-named hazard singleton is the same
/// destination under a tenant suffix: `sync_server_url:{tenant}` is
/// where a tenant-scoped reader would send the sync bearer,
/// `report_schedule:{tenant}` / `cloud_export_config:{tenant}` are
/// the scoped report/cloud destinations, and the destination-bearing
/// export predicate matches exact names only, so an admitted scoped
/// row would also leave in a portable package the exact name cannot
/// enter. `is_peer_named_hazard_key` is deliberately suffix-blind
/// (whole-key membership plus prefixes), so the exact-name singletons
/// slipped past it in scoped form while the prefix families
/// (`pg_sync.*` and friends) already refused -- the same scoped-form
/// twin the credential and device-identity arms closed. Ask the same
/// predicate about the base before the first colon; reads stay
/// unaffected, matching the exact hazard names.
#[test]
fn set_refuses_scoped_peer_named_hazard_names_but_get_still_reads() {
    use kasirmu_core::settings::keys::PEER_NAMED_HAZARD_KEYS;

    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    for key in PEER_NAMED_HAZARD_KEYS {
        let scoped = format!("{key}:tenant-a");
        let err = repo
            .set(&scoped, "https://planted.example")
            .expect_err("scoped peer-named hazard name must refuse on write");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {scoped}, got {err:?}"
        );
        assert!(
            !format!("{err}").contains("planted.example"),
            "refusal must never echo the value"
        );
        // A case variant of the base folds onto the list too.
        let variant = format!("{}:tenant-a", key.to_ascii_uppercase());
        assert!(
            repo.set(&variant, "https://planted.example").is_err(),
            "case-variant scoped hazard name must refuse: {variant}"
        );
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0, "no scoped hazard row may land through the mirror");

    // The typed-credit exemption is the exact spelling only: a scoped
    // credit ceiling is not the typed door and stays refused.
    assert!(
        repo.set("credit.max_limit:tenant-a", "7500").is_err(),
        "scoped typed-credit name must not inherit the exact exemption"
    );

    // A scoped hazard row seeded by the owning machinery still reads
    // back, as the exact name does, and a refused overwrite leaves it
    // whole.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('sync_server_url:tenant-a', 'https://seeded.example')",
        [],
    )
    .unwrap();
    assert_eq!(
        repo.get("sync_server_url:tenant-a").unwrap().as_deref(),
        Some("https://seeded.example"),
        "scoped hazard rows still read back, as on the canonical surface"
    );
    assert!(
        repo.set("sync_server_url:tenant-a", "https://planted.example")
            .is_err()
    );
    assert_eq!(
        repo.get("sync_server_url:tenant-a").unwrap().as_deref(),
        Some("https://seeded.example"),
        "refused scoped overwrite must preserve the prior row"
    );

    // An ordinary scoped key is not a hazard and still round-trips.
    repo.set("store.name:branch-a", "Toko Cabang").unwrap();
    assert_eq!(
        repo.get("store.name:branch-a").unwrap().as_deref(),
        Some("Toko Cabang")
    );
}

#[test]
fn lan_client_pairing_keys_refuse_on_the_mirror() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);

    // The tablet LAN pairing family is owned by the pairing controls,
    // exactly as `lan_server.*` is manager-owned on the desktop:
    // `server_addr` is where the tablet dials and presents its Noise
    // identity, and `noise_static` is the sealed static secret itself.
    // Upstream now names both halves (the credential deny list holds
    // the identity slot; the manager-owned rule holds the family), so
    // this mirror carries no arm of its own — this pin guards the twin:
    // the mirror (no permission check) must keep asking those
    // predicates and refuse here, not just on the generic doors.
    for key in [
        "lan_client.server_addr",
        "lan_client.noise_static",
        "lan_client.future_pairing_knob",
        // The shared fold: a case variant names the same family.
        "LAN_Client.Server_Addr",
        "Lan_Client.Noise_Static",
    ] {
        let err = repo
            .set(key, "planted.example:9999")
            .expect_err("lan_client pairing key must refuse on the mirror write door");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {key}, got {err:?}"
        );
    }

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0, "no lan_client row may land through the mirror");

    // The sealed identity must not read back through this door either,
    // even when another door seeded the row.
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
        rusqlite::params!["lan_client.noise_static", "sealed-blob", "2027-01-01"],
    )
    .unwrap();
    let err = repo
        .get("lan_client.noise_static")
        .expect_err("sealed LAN identity must not read back through the mirror");
    assert!(
        matches!(err, SettingsError::Validation { field: "key", .. }),
        "expected key-field validation refusal, got {err:?}"
    );

    // The destination itself stays readable, matching the other
    // hazard families, and a merely similar prefix is not collateral.
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
        rusqlite::params!["lan_client.server_addr", "192.0.2.1:7777", "2027-01-01"],
    )
    .unwrap();
    assert_eq!(
        repo.get("lan_client.server_addr").unwrap().as_deref(),
        Some("192.0.2.1:7777")
    );
    repo.set("lan_clientx.note", "ordinary").unwrap();
    assert_eq!(
        repo.get("lan_clientx.note").unwrap().as_deref(),
        Some("ordinary")
    );
}

/// The canonical tracked funnel opens `BEGIN IMMEDIATE` because its
/// capacity scan reads before the write: under a deferred transaction
/// a concurrent writer can take the reserved lock during that scan,
/// and the mirror's read-to-write upgrade then fails with
/// SQLITE_BUSY_SNAPSHOT (which no busy timeout retries) instead of
/// serialising — two writers that both passed the capacity scan also
/// race the caps the scan just checked. The mirror asks the same
/// capacity question inside its transaction, so it must hold the
/// write lock before the scan starts, exactly as `set_tracked` does.
///
/// Deterministic probe, no threads or sleeps: a progress handler on
/// the mirror connection fires during the capacity scan (seeded long
/// enough to trip it many times) and a rival connection tries
/// `BEGIN IMMEDIATE` at each firing. The rival can only take the
/// reserved lock while the mirror holds merely a shared read lock —
/// i.e. while its transaction is still deferred.
#[test]
fn set_holds_the_write_lock_before_its_capacity_scan() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let dir = std::env::temp_dir().join(format!(
        "kasirmu-settings-mirror-lock-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.sqlite");
    let _ = std::fs::remove_file(&path);

    let mut conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            origin_created_at TEXT,
            origin_terminal_id TEXT
        )",
    )
    .unwrap();
    {
        let tx = conn.unchecked_transaction().unwrap();
        let mut stmt = tx
            .prepare("INSERT INTO settings (key, value, updated_at) VALUES (?1, 'v', '2027-01-01')")
            .unwrap();
        for i in 0..1500 {
            stmt.execute([format!("probe.{i}")]).unwrap();
        }
        drop(stmt);
        tx.commit().unwrap();
    }

    let rival = Connection::open(&path).unwrap();
    rival.busy_timeout(std::time::Duration::ZERO).unwrap();
    let rival_took_write_lock = Arc::new(AtomicBool::new(false));
    let probes = Arc::new(AtomicUsize::new(0));
    let flag = Arc::clone(&rival_took_write_lock);
    let counter = Arc::clone(&probes);
    conn.progress_handler(
        100,
        Some(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            if rival.execute_batch("BEGIN IMMEDIATE").is_ok() {
                flag.store(true, Ordering::Relaxed);
                let _ = rival.execute_batch("ROLLBACK");
            }
            false
        }),
    )
    .unwrap();

    let repo = SettingsRepository::new(&conn);
    repo.set("probe.new", "v").unwrap();
    drop(repo);
    conn.progress_handler::<fn() -> bool>(0, None).unwrap();

    assert!(
        probes.load(Ordering::Relaxed) > 0,
        "the probe must actually fire during the write, or this pin is vacuous"
    );
    assert!(
        !rival_took_write_lock.load(Ordering::Relaxed),
        "a rival writer took the reserved lock during the mirror write: \
         the transaction is deferred while its capacity scan reads, so the \
         read-to-write upgrade can fail busy-snapshot instead of serialising \
         like the canonical tracked funnel"
    );
    let repo = SettingsRepository::new(&conn);
    assert_eq!(repo.get("probe.new").unwrap().as_deref(), Some("v"));
    drop(repo);
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Failure injection (2027-01-01): a storage failure DURING an
/// overwrite must preserve the prior row whole — value, `updated_at`,
/// and the origin stamp that decides last-writer-wins against remote
/// writes — and surface as a storage error, never as success or as a
/// validation refusal. The insert-side aborts are pinned above
/// (degrade-arm phrases, fallback failure); the overwrite side is the
/// atomicity invariant a future split of the UPSERT into
/// delete-then-insert (or any multi-statement autocommit form) would
/// break by losing the old row before the failure. A trigger stands
/// in for the storage layer refusing the update mid-write.
#[test]
fn set_overwrite_storage_failure_preserves_the_prior_row() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('sync_terminal_id', 'term-a')",
        [],
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    repo.set("store.name", "Toko").unwrap();
    let prior: (String, String, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT value, updated_at, origin_created_at, origin_terminal_id \
             FROM settings WHERE key = 'store.name'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(prior.0, "Toko");
    assert_eq!(prior.3.as_deref(), Some("term-a"));

    conn.execute_batch(
        "CREATE TRIGGER refuse_overwrite BEFORE UPDATE ON settings \
         WHEN OLD.key = 'store.name' \
         BEGIN SELECT RAISE(ABORT, 'overwrite refused'); END;",
    )
    .unwrap();
    let err = repo
        .set("store.name", "Toko Baru")
        .expect_err("a refused overwrite must surface, not report success");
    assert!(
        matches!(err, SettingsError::Db(_) | SettingsError::Namespace(_)),
        "expected a storage error, got {err:?}"
    );
    let after: (String, String, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT value, updated_at, origin_created_at, origin_terminal_id \
             FROM settings WHERE key = 'store.name'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        after, prior,
        "the prior row must survive a failed overwrite whole"
    );
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));

    // The failed write must not poison the connection or leave a
    // transaction open: once storage accepts writes again, the same
    // overwrite lands.
    conn.execute_batch("DROP TRIGGER refuse_overwrite").unwrap();
    repo.set("store.name", "Toko Baru").unwrap();
    assert_eq!(
        repo.get("store.name").unwrap().as_deref(),
        Some("Toko Baru")
    );
}

/// Failure injection (2027-01-01): a commit that cannot land must
/// surface as a storage error, never as a successful write. The
/// source pin above (`set_writes_inside_a_transaction`) only proves
/// the text `tx.commit()?` is present; nothing exercised a commit
/// actually failing, so swallowing its error (`let _ = tx.commit()`)
/// would report `Ok` for a write the rollback then discards — a
/// silently lost settings edit the caller believes landed. A rival
/// reader holding a SHARED lock in rollback-journal mode lets the
/// mirror take RESERVED, scan, and UPSERT, but blocks the EXCLUSIVE
/// lock COMMIT needs: with a zero busy timeout the commit fails
/// deterministically, no threads or sleeps. The prior row must
/// survive whole, and the same write must land once the reader
/// releases.
#[test]
fn set_commit_failure_surfaces_and_preserves_the_prior_row() {
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-settings-mirror-commit-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.sqlite");
    let _ = std::fs::remove_file(&path);

    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode = DELETE; \
         CREATE TABLE settings ( \
            key TEXT PRIMARY KEY, \
            value TEXT NOT NULL, \
            updated_at TEXT NOT NULL, \
            origin_created_at TEXT, \
            origin_terminal_id TEXT \
         ); \
         INSERT INTO settings (key, value, updated_at) \
         VALUES ('store.name', 'Toko', '2027-01-01T00:00:00.000Z');",
    )
    .unwrap();
    conn.busy_timeout(std::time::Duration::ZERO).unwrap();

    // Rival reader: an open read transaction holds SHARED until it
    // ends, which is exactly what COMMIT's EXCLUSIVE upgrade cannot
    // pass.
    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let seen: String = reader
        .query_row(
            "SELECT value FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(seen, "Toko", "reader premise: prior row is readable");

    let repo = SettingsRepository::new(&conn);
    let err = repo
        .set("store.name", "Toko Baru")
        .expect_err("a commit blocked by a reader must surface, not report success");
    assert!(
        matches!(err, SettingsError::Db(_)),
        "expected a storage error from the failed commit, got {err:?}"
    );
    drop(repo); // skipcq: RS-E1011 -- not a Copy type; early drop ends the borrow before the reader rolls back

    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader); // skipcq: RS-E1011 -- rusqlite Connection is not Copy; early drop releases the SHARED lock

    let repo = SettingsRepository::new(&conn);
    assert_eq!(
        repo.get("store.name").unwrap().as_deref(),
        Some("Toko"),
        "the uncommitted overwrite must not land behind the refusal"
    );

    // The failed commit must not poison the connection: once the
    // reader is gone, the same write lands.
    repo.set("store.name", "Toko Baru").unwrap();
    assert_eq!(
        repo.get("store.name").unwrap().as_deref(),
        Some("Toko Baru")
    );
    drop(repo); // skipcq: RS-E1011 -- not a Copy type; early drop ends the borrow before conn closes
    drop(conn); // skipcq: RS-E1011 -- rusqlite Connection is not Copy; early drop closes it before removing the dir
    let _ = std::fs::remove_dir_all(&dir);
}

/// Corrupt-row read refusal (2027-01-01): the write door asks the
/// canonical typed-value gate, but the read door presented whatever
/// another door, a peer, or a legacy build seeded — a negative
/// `credit.max_limit` (reads as no ceiling at checkout), a garbage
/// `currency.default` (re-denominates the store), an unknown
/// `tax.rounding_mode` (silently falls back at tax time) all came
/// back `Ok`. The mirror already refuses seeded credential rows and
/// non-text values on read; typed money/tax rows get the same
/// fail-closed answer, asking the same gate the write door asks.
/// A valid but non-canonical seeded spelling reads canonicalised,
/// exactly as the write door would have stored it; ordinary keys
/// stay verbatim and an absent typed key stays `None`.
#[test]
fn get_refuses_corrupt_typed_rows_seeded_by_another_door() {
    use kasirmu_core::settings::keys::{
        CREDIT_MAX_LIMIT, CREDIT_REMINDER_INTERVAL, DEFAULT_CURRENCY, RATE_SYNC_BASE_CURRENCY,
        RECEIPT_MARGIN_BOTTOM, RECEIPT_MARGIN_LEFT, RECEIPT_MARGIN_RIGHT, RECEIPT_MARGIN_TOP,
        TAX_ROUNDING_MODE,
    };

    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    assert_eq!(
        repo.get(CREDIT_MAX_LIMIT).unwrap(),
        None,
        "absent typed key stays unset, not a refusal"
    );

    // Every typed key, not a sample: mutation (2027-01-01) narrowing
    // the read door canonicalisation to credit/currency/tax alone
    // survived the whole suite, so a corrupt legacy-currency,
    // rate-sync-base, reminder-interval, or receipt-margin row read
    // back verbatim -- values the write door refuses and the typed
    // readers fold or mis-denominate silently.
    for (key, value) in [
        (CREDIT_MAX_LIMIT, "-1"),
        (CREDIT_MAX_LIMIT, "lots"),
        (CREDIT_MAX_LIMIT, ""),
        (DEFAULT_CURRENCY, "us d"),
        ("store.default_currency", "us d"),
        (RATE_SYNC_BASE_CURRENCY, "us d"),
        (CREDIT_REMINDER_INTERVAL, "-1"),
        (CREDIT_REMINDER_INTERVAL, "lots"),
        (RECEIPT_MARGIN_TOP, "-1"),
        (RECEIPT_MARGIN_BOTTOM, "-1"),
        (RECEIPT_MARGIN_LEFT, "-1"),
        (RECEIPT_MARGIN_RIGHT, "-1"),
        (TAX_ROUNDING_MODE, "HALF_UP"),
    ] {
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '') \
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            rusqlite::params![key, value],
        )
        .unwrap();
        let err = repo
            .get(key)
            .expect_err("corrupt typed row must not read back as a value");
        assert!(
            matches!(err, SettingsError::Validation { field: "value", .. }),
            "expected value-field validation refusal for {key}={value:?}, got {err:?}"
        );
    }

    // Valid spellings another door stored non-canonically read as the
    // canonical value the write door would have stored.
    for (key, seeded, canonical) in [
        (CREDIT_MAX_LIMIT, " +007500 ", "7500"),
        (DEFAULT_CURRENCY, " idr ", "IDR"),
        ("store.default_currency", " idr ", "IDR"),
        (RATE_SYNC_BASE_CURRENCY, " idr ", "IDR"),
        (CREDIT_REMINDER_INTERVAL, " +024 ", "24"),
        (RECEIPT_MARGIN_TOP, " +007 ", "7"),
        (RECEIPT_MARGIN_BOTTOM, " +008 ", "8"),
        (RECEIPT_MARGIN_LEFT, " +009 ", "9"),
        (RECEIPT_MARGIN_RIGHT, " +010 ", "10"),
        (TAX_ROUNDING_MODE, "truncate", "truncate"),
    ] {
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '') \
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            rusqlite::params![key, seeded],
        )
        .unwrap();
        assert_eq!(
            repo.get(key).unwrap().as_deref(),
            Some(canonical),
            "seeded {key}={seeded:?} must read canonicalised"
        );
    }

    // Ordinary keys are not typed: verbatim read is unchanged.
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES ('store.name', '  Toko  ', '')",
        [],
    )
    .unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("  Toko  "));
}

/// Every pure write refusal is decided before `set` opens its
/// `BEGIN IMMEDIATE`, not just the credential arm pinned above: the
/// manager-owned, device-identity, and peer-named hazard questions
/// are pure functions of the key, and the canonical typed/bounds
/// gate is a pure function of key and value, so a caller already
/// holding a transaction must get the same Validation refusal it
/// would get outside one — never the nested-BEGIN storage error,
/// which would send the caller hunting a transaction bug for what
/// is really a refused key or value (the tracked funnel pins the
/// same ordering for its credential and typed arms). Capacity is
/// deliberately not in this list: it reads the table, so it stays
/// inside the transaction. Mutation target: moving the BEGIN above
/// any of these checks turns that arm's answer into a Db error
/// inside a caller transaction while every outside-transaction test
/// stays green.
#[test]
fn set_write_refusals_precede_begin_inside_caller_transaction() {
    let mut conn = fresh();
    let tx = conn.transaction().unwrap();
    let repo = SettingsRepository::new(&tx);

    for (key, value, field) in [
        // Manager-owned: fail-open intent behind its manager.
        ("local_api.enabled", "true", "key"),
        // Device identity: re-identifies the install.
        ("sync_terminal_id", "planted-identity", "key"),
        // Peer-named hazard: where the sync bearer is sent.
        ("sync_server_url", "https://planted.example", "key"),
        // Typed gate: a negative ceiling reads as no ceiling.
        ("credit.max_limit", "-1", "value"),
        // Typed gate: an unknown rounding mode falls back silently.
        ("tax.rounding_mode", "HALF_UP", "value"),
        // Bounds gate: out-of-charset key shape.
        ("store name!", "Toko", "value"),
    ] {
        let err = repo
            .set(key, value)
            .expect_err("refused write must refuse inside a caller transaction too");
        assert!(
            matches!(err, SettingsError::Validation { field: f, .. } if f == field),
            "expected {field}-field validation refusal for {key} inside a caller \
             transaction, got {err:?}"
        );
    }

    // The caller's transaction is untouched by the refusals: its own
    // write still lands and commits.
    tx.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES ('caller.note', 'kept', '')",
        [],
    )
    .unwrap();
    drop(repo);
    tx.commit().unwrap();

    let repo = SettingsRepository::new(&conn);
    assert_eq!(
        repo.get("caller.note").unwrap().as_deref(),
        Some("kept"),
        "the caller's own transaction must survive the refusals"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "no refused write may land");
    // And the ordinary door still works once no transaction is open.
    repo.set("store.name", "Toko").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));
}

/// Refused-overwrite preservation (2027-01-02): every refusal class
/// on the mirror write door must leave a pre-existing row WHOLE --
/// value, `updated_at`, and both origin-stamp columns byte-identical,
/// and no sibling row added. The per-class tests above pin that each
/// class refuses; most do not seed a prior row under the refused key,
/// so a regression that touched the row before refusing (a
/// stamp-on-attempt update, an UPSERT moved above a check) would
/// report the same refusal while silently rewriting the stored
/// value or its LWW origin -- for `credit.max_limit` that is the
/// ceiling itself, for `sync_server_url` the destination the sync
/// bearer token is sent to. Capacity is the one class decided inside
/// the write transaction, so its leg also pins that the refusal
/// rolls the transaction back rather than committing a partial
/// overwrite. Mutation target: any write to the row before the
/// refusal is decided.
#[test]
fn refused_overwrite_preserves_prior_row_whole_across_refusal_classes() {
    type Row = (String, String, Option<String>, Option<String>);
    fn snapshot(conn: &Connection, key: &str) -> Row {
        conn.query_row(
            "SELECT value, updated_at, origin_created_at, origin_terminal_id \
             FROM settings WHERE key = ?1",
            rusqlite::params![key],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap()
    }
    fn seed(conn: &Connection, key: &str, value: &str) {
        conn.execute(
            "INSERT INTO settings \
             (key, value, updated_at, origin_created_at, origin_terminal_id) \
             VALUES (?1, ?2, '2027-01-01T00:00:00.000Z', \
                     '2027-01-01T00:00:00.000Z', 'term-prior')",
            rusqlite::params![key, value],
        )
        .unwrap();
    }

    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    // (key, prior value, refused overwrite, expected error field)
    let oversized = "x".repeat(64 * 1024 + 1);
    let cases: [(&str, &str, &str, &str); 7] = [
        // Credential: cleartext secret must not be replaced either.
        ("stripe.api_key", "prior-secret", "planted-secret", "key"),
        // Manager-owned: fail-open intent behind its manager.
        ("local_api.enabled", "false", "true", "key"),
        // Device identity: re-identifies the install.
        ("sync_terminal_id", "term-prior", "planted-identity", "key"),
        // Peer-named hazard: where the sync bearer token is sent.
        (
            "sync_server_url",
            "https://prior.example",
            "https://planted.example",
            "key",
        ),
        // Typed gate: a negative ceiling reads as no ceiling.
        ("credit.max_limit", "100", "-1", "value"),
        // Typed gate: an unknown rounding mode falls back silently.
        ("tax.rounding_mode", "half_up", "HALF_UP", "value"),
        // Bounds gate: value over the per-value byte cap.
        ("store.name", "Toko", oversized.as_str(), "value"),
    ];
    for (key, prior, refused, field) in cases {
        seed(&conn, key, prior);
        let before = snapshot(&conn, key);
        let err = repo
            .set(key, refused)
            .expect_err("refused overwrite must refuse");
        assert!(
            matches!(err, SettingsError::Validation { field: f, .. } if f == field),
            "expected {field}-field validation refusal for {key}, got {err:?}"
        );
        assert_eq!(
            snapshot(&conn, key),
            before,
            "refused overwrite of {key} must preserve the prior row whole"
        );
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 7, "no refused overwrite may add a row");

    // Capacity: growth past the total-bytes cap refuses inside the
    // write transaction; the prior row survives the rollback whole.
    // Seeded blobs sit exactly at the 16 MiB cap in aggregate, so a
    // 60 KiB overwrite of a 4-byte value projects past it while
    // staying under the per-value bounds cap.
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO settings \
         (key, value, updated_at, origin_created_at, origin_terminal_id) \
         VALUES ('store.name', 'Toko', '2027-01-01T00:00:00.000Z', \
                 '2027-01-01T00:00:00.000Z', 'term-prior'); \
         WITH RECURSIVE seq(n) AS ( \
             SELECT 0 UNION ALL SELECT n + 1 FROM seq WHERE n < 7 \
         ) \
         INSERT INTO settings (key, value, updated_at) \
         SELECT 'flood.big' || n, zeroblob(2 * 1024 * 1024), '' FROM seq;",
    )
    .unwrap();
    let repo = SettingsRepository::new(&conn);
    let before = snapshot(&conn, "store.name");
    let err = repo
        .set("store.name", &"x".repeat(60_000))
        .expect_err("growth past the total-bytes cap must refuse");
    assert!(
        matches!(err, SettingsError::Validation { field: "value", .. }),
        "expected value-field capacity refusal, got {err:?}"
    );
    assert_eq!(
        snapshot(&conn, "store.name"),
        before,
        "capacity-refused overwrite must preserve the prior row whole"
    );
    // A shrinking overwrite still lands on the over-cap table: the
    // refusal above was the growth, not a poisoned connection.
    repo.set("store.name", "To").unwrap();
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("To"));
}

/// Drift guard for the mirror's hand-carried `TYPED_KEYS` list
/// (2027-01-02): the read door only canonicalises keys that list
/// names, and `validate_key` only refuses case variants of keys it
/// names, so a typed arm added to the canonical gate without the
/// mirror list gaining the key would silently reopen both holes for
/// that key -- a corrupt seeded row (the next money/tax setting)
/// reading back verbatim, and its case variant landing as an inert
/// row. Nothing at runtime can enumerate the gate's arms, so the
/// pin grades the three source lists that must agree: the canonical
/// gate's own `TYPED_SETTING_KEYS`, the `match key` arms of
/// `validated_value` itself (a typed arm added to the match alone
/// drifts from both lists), and this mirror's `TYPED_KEYS`. The
/// legacy currency key is the one spelling the mirror carries as a
/// literal because its constant is crate-private upstream; it is
/// normalised to that constant's name here. Mutation target:
/// dropping (or duplicating) any entry in the mirror list, which
/// every behavioural test above survives for the keys it does not
/// enumerate.
#[test]
fn typed_keys_mirror_the_canonical_gate_without_drift() {
    use std::collections::BTreeSet;

    /// Constant names named after a `::` in `block`, in order.
    fn qualified_consts(block: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut rest = block;
        while let Some(at) = rest.find("::") {
            rest = &rest[at + 2..];
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
                .collect();
            if name.len() > 2 {
                names.push(name);
            }
        }
        names
    }

    fn as_set(names: &[String], what: &str) -> BTreeSet<String> {
        let set: BTreeSet<String> = names.iter().cloned().collect();
        assert_eq!(
            set.len(),
            names.len(),
            "{what} names a typed key twice: {names:?}"
        );
        assert!(
            set.contains("CREDIT_MAX_LIMIT"),
            "premise broken: {what} extraction found no credit ceiling, \
             so this guard pins nothing: {names:?}"
        );
        set
    }

    let canonical = source("../../platform/core/src/settings/raw.rs");
    let (_, after_list) = canonical
        .split_once("const TYPED_SETTING_KEYS")
        .expect("canonical gate still declares TYPED_SETTING_KEYS");
    let (list_block, _) = after_list
        .split_once("];")
        .expect("TYPED_SETTING_KEYS list still closes");
    let canonical_list = as_set(
        &qualified_consts(list_block),
        "canonical TYPED_SETTING_KEYS",
    );

    let (_, after_gate) = canonical
        .split_once("pub fn validated_value(")
        .expect("canonical gate still defines validated_value");
    let (_, after_match) = after_gate
        .split_once("match key {")
        .expect("validated_value still matches on the key");
    let (match_block, _) = after_match
        .split_once("_ => Ok(value.to_string())")
        .expect("validated_value still passes ordinary keys through verbatim");
    let gate_arms = as_set(&qualified_consts(match_block), "validated_value match arms");

    let mirror = source("src/repository.rs");
    let (_, after_mirror) = mirror
        .split_once("const TYPED_KEYS")
        .expect("mirror still declares TYPED_KEYS");
    let (mirror_block, _) = after_mirror
        .split_once("];")
        .expect("mirror TYPED_KEYS list still closes");
    let mut mirror_names: Vec<String> = mirror_block
        .split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
        .filter(|word| word.len() > 2)
        .map(str::to_string)
        .collect();
    if mirror_block.contains("\"store.default_currency\"") {
        mirror_names.push("OLD_DEFAULT_CURRENCY".to_string());
    }
    let mirror_list = as_set(&mirror_names, "mirror TYPED_KEYS");

    assert_eq!(
        gate_arms, canonical_list,
        "validated_value types a key its own TYPED_SETTING_KEYS does not name \
         (or the reverse): its case-variant refusal would miss that key"
    );
    assert_eq!(
        mirror_list, canonical_list,
        "mirror TYPED_KEYS drifted from the canonical typed gate: a key the \
         gate types but the mirror does not name reads back corrupt-verbatim \
         through get and admits case variants; add it to TYPED_KEYS in the \
         same change that adds the typed arm"
    );
    // The runtime list and the graded source list are the same list:
    // every name above resolves to a row the read door canonicalises.
    assert_eq!(
        TYPED_KEYS.len(),
        mirror_list.len(),
        "runtime TYPED_KEYS and its source census disagree"
    );
}

/// Failure injection (2027-01-02): the stored terminal identity is a
/// BLOB seeded by another door — corrupt data the read door already
/// surfaces (`get` refuses the non-text row) and the canonical
/// identity reader cannot read. The write door nevertheless fed the
/// raw bytes through SQLite `TRIM`, which retypes them as TEXT
/// without making them UTF-8, and stamped that pseudo-terminal into
/// every row it wrote: `origin_stamp` readers then fail decoding
/// the stamp, and the equal-instant LWW tie-break compares garbage
/// bytes against real terminal ids. A non-text identity names no
/// terminal, exactly like a whitespace-only one: the stamp is the
/// empty unpaired id at the write instant, never the corrupt bytes.
#[test]
fn set_stamps_unpaired_when_stored_terminal_identity_is_not_text() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) \
         VALUES ('sync_terminal_id', x'00ff', '')",
        [],
    )
    .unwrap();
    // Premise: the identity row is corrupt, not a readable terminal.
    assert!(
        repo.get("sync_terminal_id").is_err(),
        "premise broken: a BLOB identity must not read as a terminal id"
    );

    // Insert arm.
    repo.set("store.name", "Toko").unwrap();
    let (terminal, terminal_type, created, updated): (
        Option<String>,
        String,
        Option<String>,
        String,
    ) = conn
        .query_row(
            "SELECT origin_terminal_id, typeof(origin_terminal_id), \
                    origin_created_at, updated_at \
             FROM settings WHERE key = 'store.name'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "a non-text identity stamps as unpaired, not as corrupt bytes"
    );
    assert_eq!(terminal_type, "text");
    assert_eq!(
        created.as_deref(),
        Some(updated.as_str()),
        "the write instant still stamps; only the identity is unpaired"
    );
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));

    // Overwrite arm: restamping must not re-plant the corrupt bytes
    // over a row that carried a real writer's origin.
    conn.execute(
        "UPDATE settings SET origin_terminal_id = 'term-old' \
         WHERE key = 'store.name'",
        [],
    )
    .unwrap();
    repo.set("store.name", "Toko Baru").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "overwrite restamps unpaired, never the corrupt identity bytes"
    );
}

/// Twin of the non-text identity fix (2027-01-02): the stamp trim
/// runs in SQL over an ASCII charset, but the canonical identity
/// reader (`get_sync_terminal_id`) trims with Rust's Unicode
/// whitespace. A stored identity padded with em spaces — plantable
/// verbatim through the canonical setter, which does not trim on
/// write — reads as `term-a` yet stamped the padded pseudo-terminal
/// no reader recognises, so the equal-instant LWW tie-break compared
/// a different identity than the one this install mints credentials
/// with. A TEXT-typed row carrying invalid UTF-8 bytes (seeded via
/// `CAST(x'00ff' AS TEXT)`) slipped the `typeof` guard the same way
/// and stamped corrupt bytes. The stamp must be the identity the
/// reader reads, or unpaired when no reader can read one.
#[test]
fn set_stamps_the_identity_the_canonical_reader_reads() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '')",
        rusqlite::params!["sync_terminal_id", "\u{2003}term-a\u{2003}"],
    )
    .unwrap();
    // Premise: the canonical reader trims Unicode whitespace.
    assert_eq!(
        kasirmu_core::settings::Settings::get_sync_terminal_id(&conn)
            .unwrap()
            .as_deref(),
        Some("term-a"),
        "premise broken: the identity reader must read term-a"
    );
    repo.set("store.name", "Toko").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some("term-a"),
        "Unicode-whitespace padding must not reach the origin stamp"
    );

    // Unicode-whitespace-only reads as unpaired: empty id.
    conn.execute(
        "UPDATE settings SET value = ?1 WHERE key = 'sync_terminal_id'",
        rusqlite::params!["\u{2003}\u{00a0}"],
    )
    .unwrap();
    repo.set("store.city", "Kediri").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.city'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "a Unicode-whitespace-only identity stamps as unpaired"
    );

    // TEXT-typed invalid UTF-8 names no terminal either.
    conn.execute(
        "UPDATE settings SET value = CAST(x'00ff' AS TEXT) \
         WHERE key = 'sync_terminal_id'",
        [],
    )
    .unwrap();
    repo.set("store.region", "Jawa Timur").unwrap();
    let (terminal, terminal_type): (Option<String>, String) = conn
        .query_row(
            "SELECT origin_terminal_id, typeof(origin_terminal_id) \
             FROM settings WHERE key = 'store.region'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "invalid-UTF-8 identity bytes must not reach the origin stamp"
    );
    assert_eq!(terminal_type, "text");
}

/// Failure injection (2027-01-02): the stored terminal identity is
/// longer than any value the canonical typed/bounds gate admits
/// (64 KiB for an ordinary key), so no canonical write door could
/// have stored it -- it is corrupt seeded data, like the non-text
/// and invalid-UTF-8 identities above. The write door nevertheless
/// copied it verbatim into the origin stamp of every row it wrote:
/// the capacity question counts key and value only, so each mirror
/// write amplified the table by the identity's size while the
/// total-bytes cap approved the write, and the LWW tie-break
/// compared a pseudo-terminal no credential was ever minted for.
/// An identity the canonical gate refuses names no terminal for
/// stamping: the stamp is the empty unpaired id, never the
/// oversized bytes. An identity exactly at the gate's cap still
/// stamps, so the bound is the gate's, not a second invented one.
#[test]
fn set_stamps_unpaired_when_stored_terminal_identity_is_oversized() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let oversized = "t".repeat(64 * 1024 + 1);
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '')",
        rusqlite::params!["sync_terminal_id", oversized],
    )
    .unwrap();
    // Premise: the canonical gate refuses this identity as a value.
    assert!(
        kasirmu_core::settings::Settings::validated_value(
            "sync_terminal_id",
            &oversized,
            "settings-mirror",
        )
        .is_err(),
        "premise broken: the gate must refuse an over-cap identity value"
    );

    repo.set("store.name", "Toko").unwrap();
    let (terminal, created, updated): (Option<String>, Option<String>, String) = conn
        .query_row(
            "SELECT origin_terminal_id, origin_created_at, updated_at \
             FROM settings WHERE key = 'store.name'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "an oversized identity stamps as unpaired, not as copied bytes"
    );
    assert_eq!(
        created.as_deref(),
        Some(updated.as_str()),
        "the write instant still stamps; only the identity is unpaired"
    );
    assert_eq!(repo.get("store.name").unwrap().as_deref(), Some("Toko"));

    // Overwrite arm: restamping must not plant the oversized bytes
    // over a row that carried a real writer's origin.
    conn.execute(
        "UPDATE settings SET origin_terminal_id = 'term-old' \
         WHERE key = 'store.name'",
        [],
    )
    .unwrap();
    repo.set("store.name", "Toko Baru").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(""),
        "overwrite restamps unpaired, never the oversized identity"
    );

    // Counter-pin: an identity exactly at the gate's value cap is a
    // value a canonical door admits, and it still stamps verbatim.
    let at_cap = "t".repeat(64 * 1024);
    conn.execute(
        "UPDATE settings SET value = ?1 WHERE key = 'sync_terminal_id'",
        rusqlite::params![at_cap],
    )
    .unwrap();
    repo.set("store.city", "Kediri").unwrap();
    let terminal: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM settings WHERE key = 'store.city'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        terminal.as_deref(),
        Some(at_cap.as_str()),
        "an at-cap identity still stamps; the bound is the gate's own"
    );
}

/// The origin stamp is the last-writer-wins clock for this row: a
/// remote write stamped older than the local edit must not overwrite
/// it on arrival. The canonical funnel stamps with SQL
/// `strftime(..., 'now')` inside its write transaction, so its stamp
/// is the instant the write lands. This mirror computed `now` in Rust
/// BEFORE `BEGIN IMMEDIATE`: on a connection carrying the production
/// 5 s busy_timeout, a rival writer holding the reserved lock makes
/// the mirror wait inside BEGIN while its stamp ages, so the row
/// lands with a stamp from before the wait — and a remote edit made
/// during the wait (stamped after the mirror's stale stamp, committed
/// before the mirror's write) wins LWW over the later local edit,
/// silently discarding it. The stamp must be taken once the write
/// lock is held, never before the wait for it.
#[test]
fn set_stamps_after_the_write_lock_wait_not_before_it() {
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-settings-mirror-stamp-wait-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.sqlite");
    let _ = std::fs::remove_file(&path);

    let setup = Connection::open(&path).unwrap();
    setup
        .execute_batch(
            "CREATE TABLE settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                origin_created_at TEXT,
                origin_terminal_id TEXT
            )",
        )
        .unwrap();
    drop(setup); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The rival holds the reserved lock; the mirror writer must wait
    // for it inside BEGIN IMMEDIATE (busy_timeout), exactly as a
    // production connection waits behind a concurrent writer.
    let rival = Connection::open(&path).unwrap();
    rival.execute_batch("BEGIN IMMEDIATE").unwrap();

    let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
    let writer_path = path.clone();
    let writer = std::thread::spawn(move || {
        let conn = Connection::open(&writer_path).unwrap();
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let repo = SettingsRepository::new(&conn);
        started_tx.send(()).unwrap();
        repo.set("store.name", "Toko").map_err(|e| e.to_string())
    });
    started_rx.recv().unwrap();
    // Hold the lock long enough that a stamp taken before the wait
    // is unambiguously older than the release instant.
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let released_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    rival.execute_batch("COMMIT").unwrap();
    writer
        .join()
        .unwrap()
        .expect("the waiting write lands once the lock frees");

    let conn = Connection::open(&path).unwrap();
    let (updated_at, origin_created_at): (String, String) = conn
        .query_row(
            "SELECT updated_at, origin_created_at FROM settings WHERE key = 'store.name'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(
        origin_created_at >= released_at,
        "origin stamp {origin_created_at} predates the lock release \
         {released_at}: it was taken before the write-lock wait, so a \
         remote edit stamped during the wait would win LWW over this \
         later local edit"
    );
    assert!(
        updated_at >= released_at,
        "updated_at {updated_at} predates the lock release {released_at}"
    );
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(rival); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let _ = std::fs::remove_dir_all(&dir);
}

/// The API token-revocation record (`auth.token_revocations`,
/// kasirmu-api's `revocation::SETTINGS_KEY`) is application-owned
/// security state in the settings table: a global cutoff, per-terminal
/// cutoffs, and a jti denylist, consulted on every authenticated
/// request. No canonical predicate the mirror asks names it — it is
/// not a credential, not manager-owned, not device identity, not a
/// peer hazard — so the unpermissioned mirror admitted overwriting
/// it, and an empty value parses as an empty record on the reader:
/// one write un-revokes every token, including a revoke-all issued
/// for a compromised signing secret. The exact name (folded, like
/// the audit-sweep marker) must refuse on write; the seeded record
/// must survive byte-for-byte, reads stay open (jtis and terminal
/// ids are not credentials), and merely similar ordinary keys write.
#[test]
fn set_refuses_token_revocation_record_but_get_still_reads_it() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let record = "{\"global_cutoff\":1700000000,\"terminals\":{},\"denied\":{}}";
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)",
        rusqlite::params!["auth.token_revocations", record],
    )
    .unwrap();

    for key in ["auth.token_revocations", "AUTH.TOKEN_REVOCATIONS"] {
        for value in ["", "{\"global_cutoff\":0,\"terminals\":{},\"denied\":{}}"] {
            let err = repo
                .set(key, value)
                .expect_err("revocation record must refuse on the mirror write door");
            assert!(
                matches!(err, SettingsError::Validation { field: "key", .. }),
                "expected key-field validation refusal for {key}, got {err:?}"
            );
            assert!(
                !format!("{err}").contains("1700000000"),
                "refusal must not echo the stored record: {err}"
            );
        }
    }

    assert_eq!(
        repo.get("auth.token_revocations").unwrap().as_deref(),
        Some(record),
        "the seeded revocation record survives every refused overwrite"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "no variant row may land through the mirror");

    repo.set("auth.token_revocations_note", "ordinary").unwrap();
    assert_eq!(
        repo.get("auth.token_revocations_note").unwrap().as_deref(),
        Some("ordinary")
    );
}

/// Audit-owned security state in the settings table must refuse on
/// the mirror write door, like the token-revocation record above:
/// `audit.chain.anchor` is the hash-chain re-anchor point chain
/// verification starts from, `audit.chain.head.v1` is the keyed head
/// checkpoint, and `audit.rate_limit.*` holds the limiter window,
/// count, dropped total, and gap marker. No canonical predicate the
/// mirror asks names them (not credentials, not manager-owned apart
/// from the sweep marker, not device identity, not peer hazards),
/// so one unpermissioned write could re-anchor or decapitate chain
/// verification, saturate the limiter to drop non-security audit
/// writes, or falsify the dropped/gap accounting. Exact names
/// folded, seeded rows survive, reads stay open (hashes and counters
/// are not credentials), and merely similar ordinary keys write.
#[test]
fn set_refuses_audit_owned_security_state_but_get_still_reads_it() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let seeded = [
        ("audit.chain.anchor", "anchor-hash"),
        ("audit.chain.head.v1", "head-checkpoint"),
        ("audit.rate_limit.count", "7"),
        ("audit.rate_limit.window_start", "1700000000"),
        ("audit.rate_limit.dropped_total", "3"),
        ("audit.rate_limit.gap_window", "1700000000"),
    ];
    for (key, value) in seeded {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params![key, value],
        )
        .unwrap();
    }

    for (key, _) in seeded {
        for spelling in [key.to_owned(), key.to_ascii_uppercase()] {
            let err = repo
                .set(&spelling, "999999")
                .expect_err("audit-owned security state must refuse on the mirror write door");
            assert!(
                matches!(err, SettingsError::Validation { field: "key", .. }),
                "expected key-field validation refusal for {spelling}, got {err:?}"
            );
        }
    }

    for (key, value) in seeded {
        assert_eq!(
            repo.get(key).unwrap().as_deref(),
            Some(value),
            "the seeded {key} row survives every refused overwrite"
        );
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 6, "no variant row may land through the mirror");

    repo.set("audit.chain.anchor_note", "ordinary").unwrap();
    assert_eq!(
        repo.get("audit.chain.anchor_note").unwrap().as_deref(),
        Some("ordinary")
    );
}

/// Feature-flag rows (`feature.<kebab-name>` = "1") must refuse on
/// the mirror write door: the dedicated feature doors gate toggles
/// behind `settings:edit`, run disable safety guards (orphaned KDS
/// tickets, unreconciled shifts), cascade dependencies on enable,
/// and drive kernel module lifecycle — none of which this
/// unpermissioned mirror does. No canonical predicate the mirror
/// asks names the family (not credentials, not manager-owned, not
/// device identity, not peer hazards), so one write here could
/// disable tax-engine/card-payment/inventory mid-shift or enable
/// a feature without its dependencies, and the stored registry is
/// loaded verbatim at startup with no dependency validation.
/// Folded prefix, seeded rows survive, reads stay open (flags are
/// not credentials), and merely similar ordinary keys write.
#[test]
fn set_refuses_feature_flag_rows_but_get_still_reads_them() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let seeded = [
        ("feature.tax-engine", "1"),
        ("feature.card-payment", "1"),
        ("feature.table-management", "1"),
    ];
    for (key, value) in seeded {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params![key, value],
        )
        .unwrap();
    }

    for (key, _) in seeded {
        for spelling in [key.to_owned(), key.to_ascii_uppercase()] {
            for value in ["0", "1"] {
                let err = repo
                    .set(&spelling, value)
                    .expect_err("feature-flag rows must refuse on the mirror write door");
                assert!(
                    matches!(err, SettingsError::Validation { field: "key", .. }),
                    "expected key-field validation refusal for {spelling}, got {err:?}"
                );
            }
        }
    }

    for (key, value) in seeded {
        assert_eq!(
            repo.get(key).unwrap().as_deref(),
            Some(value),
            "the seeded {key} row survives every refused overwrite"
        );
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 3, "no variant row may land through the mirror");

    repo.set("features.tax-engine", "ordinary").unwrap();
    assert_eq!(
        repo.get("features.tax-engine").unwrap().as_deref(),
        Some("ordinary")
    );
}

/// The persisted sync vector clock (`sync.clock.counter`, platform-sync's
/// `CLOCK_KEY`) is application-owned machinery state: the daemon seeds its
/// push stamping from it, and a rewound counter makes the server classify
/// every push as stale while a garbage value degrades the terminal to
/// unstamped pushes. No canonical predicate the mirror asks names it, so
/// the unpermissioned write door must refuse it like the revocation and
/// audit-owned rows; reads stay open, a counter is not a credential.
#[test]
fn set_refuses_sync_clock_counter_but_get_still_reads_it() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)",
        rusqlite::params!["sync.clock.counter", "41"],
    )
    .unwrap();

    for spelling in ["sync.clock.counter", "SYNC.CLOCK.COUNTER"] {
        for value in ["0", "garbage", "18446744073709551615"] {
            let err = repo
                .set(spelling, value)
                .expect_err("the sync clock counter must refuse on the mirror write door");
            assert!(
                matches!(err, SettingsError::Validation { field: "key", .. }),
                "expected key-field validation refusal for {spelling}={value}, got {err:?}"
            );
        }
    }

    assert_eq!(
        repo.get("sync.clock.counter").unwrap().as_deref(),
        Some("41"),
        "the seeded counter survives every refused overwrite"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "no variant row may land through the mirror");

    repo.set("sync.clock.counter_note", "ordinary").unwrap();
    assert_eq!(
        repo.get("sync.clock.counter_note").unwrap().as_deref(),
        Some("ordinary")
    );
}

/// Updater-owned rows (`updater.*`) must refuse on the mirror write
/// door: `updater.verified_apk` is the digest vouch the tablet
/// updater re-checks before handing an APK to the installer
/// (`require_verified_apk` trusts the recorded name+sha256 pair as
/// the download that verified), and `updater.previous_version` /
/// `updater.last_backup_path` are the rollback-marker pair naming
/// the recovery point. No canonical predicate the mirror asks names
/// the family (not credentials, not manager-owned, not device
/// identity, not peer hazards), so one write through this
/// unpermissioned door could vouch for an APK that never verified
/// against a manifest, or falsify the recovery point. Folded
/// prefix, seeded rows survive, reads stay open (paths and digests
/// are not credentials), and merely similar ordinary keys write.
#[test]
fn set_refuses_updater_owned_rows_but_get_still_reads_them() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let seeded = [
        (
            "updater.verified_apk",
            "kasirmu-0.0.44-arm64.apk\naaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ),
        ("updater.previous_version", "0.0.43"),
        (
            "updater.last_backup_path",
            "/data/cache/backups/pre_update_0.0.43_20270102_120000.db",
        ),
    ];
    for (key, value) in seeded {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params![key, value],
        )
        .unwrap();
    }

    for (key, _) in seeded {
        for spelling in [key.to_owned(), key.to_ascii_uppercase()] {
            for value in [
                "kasirmu-9.9.9-arm64.apk\nbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "",
            ] {
                let err = repo
                    .set(&spelling, value)
                    .expect_err("updater-owned rows must refuse on the mirror write door");
                assert!(
                    matches!(err, SettingsError::Validation { field: "key", .. }),
                    "expected key-field validation refusal for {spelling}, got {err:?}"
                );
            }
        }
    }

    for (key, value) in seeded {
        assert_eq!(
            repo.get(key).unwrap().as_deref(),
            Some(value),
            "the seeded {key} row survives every refused overwrite"
        );
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 3, "no variant row may land through the mirror");

    repo.set("updaters.verified_apk", "ordinary").unwrap();
    assert_eq!(
        repo.get("updaters.verified_apk").unwrap().as_deref(),
        Some("ordinary")
    );
}

/// The rotated hardware attestation token (`hardware.token`,
/// platform-core `keys::HARDWARE_TOKEN`) is a credential in
/// everything but list membership: the licence server mints it, the
/// bridge presents it back on every status check, and it is stored
/// in cleartext — yet it sits on neither the secret deny list nor
/// the non-exportable device list, so the mirror's read door handed
/// it verbatim to an unpermissioned caller (the write door already
/// refused it only incidentally, via the `hardware.` peer-hazard
/// prefix). Both doors refuse it now, folded and scoped spellings
/// included, the refusal never echoes the value, the seeded row
/// survives untouched, and a merely similar ordinary key still
/// round-trips.
#[test]
fn hardware_token_refuses_on_both_mirror_doors() {
    let conn = fresh();
    let repo = SettingsRepository::new(&conn);
    let sentinel = "hw-token-sentinel-7f3a";
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)",
        rusqlite::params!["hardware.token", sentinel],
    )
    .unwrap();

    for spelling in [
        "hardware.token",
        "HARDWARE.TOKEN",
        "hardware.token:tenant-a",
    ] {
        let err = repo
            .get(spelling)
            .expect_err("the hardware token must not read back through the mirror");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {spelling}, got {err:?}"
        );
        assert!(
            !format!("{err:?}").contains(sentinel),
            "the refusal must never echo the token value"
        );
        let err = repo
            .set(spelling, "planted")
            .expect_err("the hardware token must not write through the mirror");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected key-field validation refusal for {spelling}, got {err:?}"
        );
    }

    let stored: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'hardware.token'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, sentinel, "the seeded token survives every refusal");
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "no variant row may land through the mirror");

    repo.set("hardware_token_note", "ordinary").unwrap();
    assert_eq!(
        repo.get("hardware_token_note").unwrap().as_deref(),
        Some("ordinary")
    );
}
