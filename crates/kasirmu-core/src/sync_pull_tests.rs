//! `sync_pull` tests — the E1 sync-wire contract (D64 binding condition (a):
//! a hub-authored rounding mode must reach branches, and a pre-E1 payload
//! must land exactly as it did before).

use super::*;

#[test]
fn snapshot_tax_rate_rounding_mode_defaults_to_the_empty_sentinel() {
    // A payload written before 20260929 carries no rounding_mode key; absence
    // IS the '' sentinel — every pre-E1 row.
    // The minimal payload carries the REQUIRED fields explicitly; only
    // `rounding_mode` is omitted, which is this test's subject.
    let legacy: SnapshotTaxRate = serde_json::from_str(
        r#"{"id":"t1","name":"VAT","rate_bps":1000,"is_default":false,"is_inclusive":false}"#,
    )
    .unwrap();
    assert_eq!(legacy.rounding_mode, "");

    let stamped: SnapshotTaxRate = serde_json::from_str(
        r#"{"id":"t2","name":"VAT","rate_bps":1000,"is_default":false,"is_inclusive":false,"rounding_mode":"half_up"}"#,
    )
    .unwrap();
    assert_eq!(stamped.rounding_mode, "half_up");
}

/// A tax-rate payload missing `is_inclusive`/`is_default` must be REJECTED.
///
/// Both fields were `bool` with `#[serde(default)]`, so a payload omitting them
/// deserialized to `false` — and `false` is not an absence here, it is a VALUE:
/// `is_inclusive = false` means "tax added on top", so a rate arriving without
/// the key would price every line differently, and the upsert overwrites the
/// stored value with it. A money bug, silently accepted.
///
/// The fields are REQUIRED now, and that cannot refuse a legitimate payload:
/// both columns exist in the BASELINE schema (`20260813_init.sql:885,888`), so no
/// server version could omit them. That distinguishes them from the four
/// scope/window fields, whose defaults ARE the documented back-compat ruling for
/// pre-20260921 payloads and are deliberately left in place.
///
/// This change made three existing fixtures fail, which is evidence rather than
/// noise: they under-specified their payloads because the defaults let them. Each
/// was updated to carry the two flags EXPLICITLY, so the field they actually test
/// (`rounding_mode`, or the upsert's overwrite behaviour) stays the subject. Every
/// real producer already emits both — `sync_store/pg.rs:385`, `sync_store/sqlite.rs:347`
/// — so no fixture was modelling a shape the wire can produce.
#[test]
fn a_tax_rate_payload_without_is_inclusive_is_rejected_not_defaulted_to_false() {
    let missing: Result<SnapshotTaxRate, _> =
        serde_json::from_str(r#"{"id":"t1","name":"VAT","rate_bps":1000}"#);
    assert!(
        missing.is_err(),
        "omitting is_inclusive must fail, not silently mean 'tax added on top'"
    );

    // A complete payload still parses, so the field is required, not impossible.
    let complete: SnapshotTaxRate = serde_json::from_str(
        r#"{"id":"t2","name":"VAT","rate_bps":1000,"is_default":false,"is_inclusive":true}"#,
    )
    .expect("a payload carrying both flags must still parse");
    assert!(complete.is_inclusive, "true must round-trip as true");
}

/// Baseline boolean flags on product/user rows must be REQUIRED, like the
/// tax flags above and like the twin structs in
/// `platform_sync::transport` (which already refuse absence). All three
/// columns exist in the baseline schema (`20260813_init.sql:450,457,978`)
/// and both snapshot producers always emit them
/// (`sync_store/sqlite.rs:385-390,493`, `sync_store/pg.rs:465-470,585`), so
/// absence is a drifted payload, not a legacy shape. The defaults were
/// plausible values the upserts overwrite stored state with:
/// `track_serial = false` silently drops serial tracking,
/// product `is_active = true` resurrects a retired product as sellable,
/// and user `is_active = true` re-enables a disabled operator.
#[test]
fn snapshot_product_and_user_baseline_flags_are_required_not_defaulted() {
    let missing_track_serial: Result<SnapshotProduct, _> = serde_json::from_str(
        r#"{"sku":"S1","name":"X","price_minor":100,"currency":"USD","is_active":true}"#,
    );
    assert!(
        missing_track_serial.is_err(),
        "omitting track_serial must fail, not silently drop serial tracking"
    );

    let missing_product_active: Result<SnapshotProduct, _> = serde_json::from_str(
        r#"{"sku":"S1","name":"X","price_minor":100,"currency":"USD","track_serial":false}"#,
    );
    assert!(
        missing_product_active.is_err(),
        "omitting product is_active must fail, not resurrect a retired product"
    );

    let missing_user_active: Result<SnapshotUser, _> =
        serde_json::from_str(r#"{"username":"alice","display_name":"Alice","role_id":"cashier"}"#);
    assert!(
        missing_user_active.is_err(),
        "omitting user is_active must fail, not re-enable a disabled operator"
    );

    // Explicit values still parse and round-trip, including the
    // retired/disabled states the defaults used to overwrite.
    let retired: SnapshotProduct = serde_json::from_str(
        r#"{"sku":"S1","name":"X","price_minor":100,"currency":"USD","track_serial":true,"is_active":false}"#,
    )
    .expect("a product carrying both flags must still parse");
    assert!(retired.track_serial, "true must round-trip as true");
    assert!(!retired.is_active, "retired must round-trip as retired");

    let disabled: SnapshotUser = serde_json::from_str(
        r#"{"username":"alice","display_name":"Alice","role_id":"cashier","is_active":false}"#,
    )
    .expect("a user carrying is_active must still parse");
    assert!(!disabled.is_active, "disabled must round-trip as disabled");
}

/// The three envelope sections must be REQUIRED, like the baseline
/// flags above and like the twin `platform_sync::transport::
/// SyncSnapshotResponse` (whose Vec fields carry no serde default).
/// The only producer always emits all three keys, empty arrays
/// included (`apps/cloud-server/src/sync_api.rs` snapshot handler
/// builds `{"products": .., "tax_rates": .., "users": ..}` from
/// `snapshot_all`, and the OpenAPI schema lists all three as
/// required), so there is no partial-envelope shape on the wire:
/// absence is a drifted/truncated payload, not "not carried".
/// Defaulting an absent section to an empty Vec made such a payload
/// apply the remaining sections and report success with 0 pulled
/// for the missing one -- indistinguishable from a genuinely empty
/// tenant section, so e.g. a dropped `users` array would silently
/// skip operator (de)activations while the pull claimed success.
/// An explicitly empty array stays legitimate: that is how an
/// empty tenant section actually arrives.
#[test]
fn snapshot_envelope_sections_are_required_not_defaulted_to_empty() {
    for (missing, json) in [
        ("products", r#"{"tax_rates":[],"users":[]}"#),
        ("tax_rates", r#"{"products":[],"users":[]}"#),
        ("users", r#"{"products":[],"tax_rates":[]}"#),
        ("all three", r"{}"),
    ] {
        let parsed: Result<Snapshot, _> = serde_json::from_str(json);
        assert!(
            parsed.is_err(),
            "omitting {missing} must fail, not silently mean an empty section"
        );
    }

    // Explicit empty sections still parse: an empty tenant is a
    // real snapshot, and `version` absence stays the legacy shape.
    let empty: Snapshot = serde_json::from_str(r#"{"products":[],"tax_rates":[],"users":[]}"#)
        .expect("explicit empty sections must still parse");
    assert!(empty.products.is_empty());
    assert!(empty.tax_rates.is_empty());
    assert!(empty.users.is_empty());
}

#[test]
fn upsert_tax_rates_lands_the_directive_and_overwrites_unconditionally() {
    let mut conn = crate::migrations::fresh_db();

    let rows: Vec<SnapshotTaxRate> = serde_json::from_str(
        r#"[
            {"id":"t1","name":"VAT","rate_bps":1000,"is_default":false,"is_inclusive":false,"rounding_mode":"truncate"},
            {"id":"t2","name":"Old","rate_bps":500,"is_default":false,"is_inclusive":false}
        ]"#,
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    upsert_tax_rates(&tx, &rows).unwrap();
    tx.commit().unwrap();

    let t1: String = conn
        .query_row(
            "SELECT rounding_mode FROM tax_rates WHERE id = 't1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(t1, "truncate", "a stamped row lands its directive");
    let t2: String = conn
        .query_row(
            "SELECT rounding_mode FROM tax_rates WHERE id = 't2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(t2, "", "an unstamped (pre-E1) row lands the '' sentinel");

    // Server-authoritative on conflict — the scope columns' deliberate
    // non-COALESCE applies here too: a directive REMOVED at the hub clears
    // at the branch instead of keeping a stale mode alive.
    let updated: Vec<SnapshotTaxRate> =
        serde_json::from_str(
            r#"[{"id":"t1","name":"VAT","rate_bps":1000,"is_default":false,"is_inclusive":false,"rounding_mode":""}]"#,
        )
        .unwrap();
    let tx = conn.transaction().unwrap();
    upsert_tax_rates(&tx, &updated).unwrap();
    tx.commit().unwrap();
    let t1: String = conn
        .query_row(
            "SELECT rounding_mode FROM tax_rates WHERE id = 't1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        t1, "",
        "the conflict arm assigns rounding_mode unconditionally"
    );
}

#[test]
fn upsert_tax_rates_refuses_a_directive_outside_the_statutory_alphabet() {
    let mut conn = crate::migrations::fresh_db();

    let rows: Vec<SnapshotTaxRate> = serde_json::from_str(
        r#"[{"id":"t1","name":"VAT","rate_bps":1000,"is_default":false,"is_inclusive":false,"rounding_mode":"bankers"}]"#,
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    let landed = upsert_tax_rates(&tx, &rows).unwrap();
    tx.commit().unwrap();

    assert_eq!(
        landed, 0,
        "a foreign-alphabet row is skipped, not flattened to ''"
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM tax_rates WHERE id = 't1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 0, "the refused row must not have been inserted");
}

/// TAX-CEIL-01 follow-up: the APPLY path re-validates the authoring ceiling.
/// A snapshot rate above `MAX_TAX_RATE_BPS` is refused (skipped) rather than
/// written, and the existing local row keeps its value.
#[test]
fn upsert_tax_rates_refuses_a_rate_above_the_authoring_ceiling() {
    let mut conn = crate::migrations::fresh_db();
    let ceiling = crate::db::tax::MAX_TAX_RATE_BPS;
    let rows: Vec<SnapshotTaxRate> = serde_json::from_str(&format!(
        r#"[{{"id":"t-over","name":"Too High","rate_bps":{},"is_default":false,"is_inclusive":false,"rounding_mode":""}},
            {{"id":"t-ok","name":"VAT","rate_bps":1100,"is_default":false,"is_inclusive":false,"rounding_mode":""}}]"#,
        ceiling + 1
    ))
    .unwrap();
    let tx = conn.transaction().unwrap();
    let landed = upsert_tax_rates(&tx, &rows).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        landed, 1,
        "the over-ceiling row is skipped, the valid one lands"
    );
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE id = 't-over'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "the over-ceiling rate must not be inserted");
    let ok: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE id = 't-ok'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ok, 1);
}

/// SYNC-PULL-PRICE-UNVALIDATED-01: "Pull from server" is user-facing
/// (`crates/kasirmu-bridge/src/sync.rs:905` applies the snapshot;
/// `apps/mobile-tauri/src/commands/sync.rs:180` is the tablet shim)
/// and this applier wrote `price_minor` and `currency` straight from the payload. The
/// sibling applier refuses a negative price (`platform/sync/src/lib.rs:654-660`) and so
/// do both local product doors (`products_crud.rs:409-414`); this one did not, so a
/// negative price from the server landed in the local catalog and only failed later, at
/// the till, as a refused sale line.
#[test]
fn upsert_products_skips_a_negative_price_and_keeps_the_local_copy() {
    let mut conn = crate::migrations::fresh_db();

    // A healthy local copy first, then a snapshot that would poison it.
    let good: Vec<SnapshotProduct> = serde_json::from_str(
        r#"[{"sku":"PRICE-1","name":"Coffee","price_minor":5000,"currency":"USD","track_serial":false,"is_active":true}]"#,
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    assert_eq!(upsert_products(&tx, &good).unwrap(), 1);
    tx.commit().unwrap();

    let poisoned: Vec<SnapshotProduct> = serde_json::from_str(
        r#"[{"sku":"PRICE-1","name":"Coffee","price_minor":-100,"currency":"USD","track_serial":false,"is_active":true},
            {"sku":"PRICE-2","name":"Tea","price_minor":2500,"currency":"USD","track_serial":false,"is_active":true}]"#,
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    assert_eq!(
        upsert_products(&tx, &poisoned).unwrap(),
        1,
        "only the healthy row is applied"
    );
    tx.commit().unwrap();

    let kept: i64 = conn
        .query_row(
            "SELECT price_minor FROM products WHERE sku = 'PRICE-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        kept, 5000,
        "the negative snapshot price did not overwrite 5000"
    );
    let landed: i64 = conn
        .query_row(
            "SELECT price_minor FROM products WHERE sku = 'PRICE-2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(landed, 2500, "the rest of the snapshot still imports");
}

/// SYNC-PULL-SCHEMA-VERSION-01: the envelope has carried a `version` since
/// RUST-04, and the sibling snapshot applier refuses a snapshot built by a
/// newer server (`platform/sync/src/lib.rs:539-543`). This applier deserialized
/// the envelope WITHOUT the field, so a newer server's snapshot applied row by
/// row into a schema that does not know their columns. An absent field stays
/// valid: legacy servers omit it and are treated as v1.
#[test]
fn apply_snapshot_refuses_a_snapshot_from_a_newer_schema() {
    let conn = crate::migrations::fresh_db();
    let store = Store::new(&conn);

    let newer: Snapshot =
        serde_json::from_str(r#"{"version":2,"products":[],"tax_rates":[],"users":[]}"#).unwrap();
    let err = apply_snapshot(&store, &newer).unwrap_err();
    assert!(
        err.to_string().contains("newer than this build supports"),
        "a v2 snapshot must be refused, got: {err}"
    );

    // A legacy envelope (no version field) is v1 and still applies.
    let legacy: Snapshot =
        serde_json::from_str(r#"{"products":[],"tax_rates":[],"users":[]}"#).unwrap();
    assert_eq!(legacy.version, 0, "an absent version reads as the oldest");
    apply_snapshot(&store, &legacy).unwrap();
}

// ── Snapshot import guards mirrored from platform-sync (b79b347e4) ──
//
// `platform/sync/src/lib.rs::import_snapshot` refuses garbage and
// duplicate rows before its transaction opens; this applier applied
// the same wire rows with none of those guards, so which door a
// snapshot arrived through decided whether a corrupt payload landed.
// These tests pin the same policy here. Two deliberate divergences
// from the twin, both pre-existing core contracts: product/user `id`
// is optional on this wire shape (absent generates a UUID, present
// but blank refuses), and a negative price skips its row (pinned
// above) instead of refusing the snapshot.

fn snapshot_from_json(json: &str) -> Snapshot {
    serde_json::from_str(json).expect("snapshot payload must deserialize")
}

fn count_rows(conn: &rusqlite::Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn seed_snapshot_role(conn: &rusqlite::Connection, role: &str) {
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES (?1, ?1, '[]')",
        rusqlite::params![role],
    )
    .unwrap();
}

#[test]
fn apply_snapshot_rejects_invalid_currency_and_applies_nothing() {
    let conn = crate::migrations::fresh_db();
    seed_snapshot_role(&conn, "cashier");
    let store = Store::new(&conn);
    let snapshot = snapshot_from_json(
        r#"{"version":1,
            "products":[
                {"id":"p-good","sku":"GOOD-1","name":"Good","price_minor":100,"currency":"USD","track_serial":false,"is_active":true},
                {"id":"p-bad","sku":"BAD-CUR","name":"Bad Currency","price_minor":100,"currency":"RP","track_serial":false,"is_active":true}],
            "tax_rates":[],
            "users":[{"id":"u1","username":"alice","display_name":"Alice","role_id":"cashier","is_active":true}]}"#,
    );
    let result = apply_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "a non-ISO-4217 currency must refuse the snapshot, got {result:?}"
    );
    assert_eq!(
        count_rows(&conn, "products"),
        0,
        "one bad row mid-snapshot: all-or-nothing, never silently partial"
    );
    assert_eq!(count_rows(&conn, "users"), 0);
}

#[test]
fn apply_snapshot_canonicalizes_currency_spelling() {
    // The queue arms store the PARSED code (trim + uppercase), so a
    // spelling variant must land canonical here too — exact-match SQL
    // reads would otherwise miss the row's own currency.
    let conn = crate::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = snapshot_from_json(
        r#"{"version":1,"products":[
            {"id":"p1","sku":"IDR-1","name":"Rupiah Item","price_minor":15000,"currency":" idr ","track_serial":false,"is_active":true}],
            "tax_rates":[],"users":[]}"#,
    );
    apply_snapshot(&store, &snapshot).unwrap();
    let stored: String = conn
        .query_row(
            "SELECT currency FROM products WHERE sku = 'IDR-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, "IDR");
}

#[test]
fn apply_snapshot_rejects_blank_product_and_user_ids() {
    let conn = crate::migrations::fresh_db();
    let store = Store::new(&conn);
    let blank_product = snapshot_from_json(
        r#"{"version":1,"products":[
            {"id":"  ","sku":"NO-ID","name":"No Id","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}],
            "tax_rates":[],"users":[]}"#,
    );
    assert!(
        apply_snapshot(&store, &blank_product).is_err(),
        "a present-but-blank product id must refuse"
    );
    assert_eq!(count_rows(&conn, "products"), 0);

    // Absent id is this wire shape's documented contract (a fresh
    // UUID is generated) and must keep working.
    let absent_id = snapshot_from_json(
        r#"{"version":1,"products":[
            {"sku":"GEN-ID","name":"Generated","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}],
            "tax_rates":[],"users":[]}"#,
    );
    apply_snapshot(&store, &absent_id).unwrap();
    assert_eq!(count_rows(&conn, "products"), 1);

    let conn = crate::migrations::fresh_db();
    seed_snapshot_role(&conn, "cashier");
    let store = Store::new(&conn);
    let blank_user = snapshot_from_json(
        r#"{"version":1,"products":[],"tax_rates":[],
            "users":[{"id":"","username":"bob","display_name":"Bob","role_id":"cashier","is_active":true}]}"#,
    );
    assert!(
        apply_snapshot(&store, &blank_user).is_err(),
        "a present-but-blank user id must refuse"
    );
    assert_eq!(count_rows(&conn, "users"), 0);
}

#[test]
fn apply_snapshot_rejects_blank_required_fields() {
    // The twin refuses blank sku/name/currency, tax id/name, and
    // username/display_name/role_id before its transaction; a blank
    // identity or label is corruption, not a row to land.
    let cases = [
        r#"{"version":1,"products":[{"id":"p1","sku":" ","name":"X","price_minor":1,"currency":"USD","track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#,
        r#"{"version":1,"products":[{"id":"p1","sku":"S1","name":"","price_minor":1,"currency":"USD","track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#,
        r#"{"version":1,"products":[],"tax_rates":[{"id":" ","name":"VAT","rate_bps":1100,"is_default":false,"is_inclusive":false}],"users":[]}"#,
        r#"{"version":1,"products":[],"tax_rates":[{"id":"t1","name":" ","rate_bps":1100,"is_default":false,"is_inclusive":false}],"users":[]}"#,
        r#"{"version":1,"products":[],"tax_rates":[],"users":[{"id":"u1","username":" ","display_name":"Bob","role_id":"cashier","is_active":true}]}"#,
        r#"{"version":1,"products":[],"tax_rates":[],"users":[{"id":"u1","username":"bob","display_name":"","role_id":"cashier","is_active":true}]}"#,
        r#"{"version":1,"products":[],"tax_rates":[],"users":[{"id":"u1","username":"bob","display_name":"Bob","role_id":" ","is_active":true}]}"#,
    ];
    for json in cases {
        let conn = crate::migrations::fresh_db();
        seed_snapshot_role(&conn, "cashier");
        let store = Store::new(&conn);
        assert!(
            apply_snapshot(&store, &snapshot_from_json(json)).is_err(),
            "blank required field must refuse: {json}"
        );
        assert_eq!(count_rows(&conn, "products"), 0);
        assert_eq!(count_rows(&conn, "tax_rates"), 0);
        assert_eq!(count_rows(&conn, "users"), 0);
    }
}

#[test]
fn apply_snapshot_rejects_padded_identities() {
    // Twin parity with platform-sync `import_snapshot_rejects_padded_identities`:
    // a whitespace-padded identity names no stored row. The upsert lands it
    // verbatim as a distinct product/user/rate no exact-match reader finds —
    // for a product that means purchase-order creation (which validates the
    // trimmed SKU) and receiving (`product_id_by_sku`, exact) can never
    // resolve it, so stock for that item can never land, while the import
    // counts the phantom row as written. Refuse before the transaction
    // opens, whole snapshot, like the blank/duplicate guards above.
    let cases = [
        // Padded product SKU.
        r#"{"version":1,"products":[{"id":"p1","sku":" TEA ","name":"Tea","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#,
        // Padded product id.
        r#"{"version":1,"products":[{"id":" p1 ","sku":"TEA","name":"Tea","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#,
        // Padded tax-rate id.
        r#"{"version":1,"products":[],"tax_rates":[{"id":" t-1 ","name":"VAT","rate_bps":1100,"is_default":false,"is_inclusive":false}],"users":[]}"#,
        // Padded username.
        r#"{"version":1,"products":[],"tax_rates":[],"users":[{"id":"u1","username":" bob ","display_name":"Bob","role_id":"cashier","is_active":true}]}"#,
        // Padded user id.
        r#"{"version":1,"products":[],"tax_rates":[],"users":[{"id":" u1 ","username":"bob","display_name":"Bob","role_id":"cashier","is_active":true}]}"#,
    ];
    for json in cases {
        let conn = crate::migrations::fresh_db();
        seed_snapshot_role(&conn, "cashier");
        let store = Store::new(&conn);
        assert!(
            apply_snapshot(&store, &snapshot_from_json(json)).is_err(),
            "padded identity must refuse: {json}"
        );
        assert_eq!(count_rows(&conn, "products"), 0, "{json}");
        assert_eq!(count_rows(&conn, "tax_rates"), 0, "{json}");
        assert_eq!(count_rows(&conn, "users"), 0, "{json}");
    }
}

#[test]
fn apply_snapshot_rejects_noncanonical_reference_identities() {
    // Twin parity with platform-sync
    // `import_snapshot_rejects_noncanonical_reference_identities`, and
    // with the queue arms' `optional_payload_str`: a present-but-blank,
    // padded, or control-bearing reference identity names no stored
    // row. The tax-scope pair is the silent one — the scope-applicability
    // probe exact-matches, so a padded `legal_entity_id`/`location_id`
    // reads as "scope not synced yet" and the rate is SKIPPED while the
    // import reports success, leaving the tenant-global rate to price
    // that location's sales. The product/user references are FK columns:
    // with `foreign_keys` ON they fail the whole transaction as an
    // opaque DB error, and on a connection where the pragma is off
    // (it is per-connection) they land verbatim — a padded `store_id`
    // is neither NULL-global nor the store it almost names, so the
    // product is invisible to every store-scoped reader while counted
    // as imported. Refuse in validation, before the transaction, like
    // the padded primary identities above; FK is turned OFF here to
    // prove the guard does not depend on the pragma.
    let product = |extra: &str| {
        format!(
            r#"{{"version":1,"products":[{{"id":"p1","sku":"TEA","name":"Tea","price_minor":100,"currency":"USD","track_serial":false,"is_active":true{extra}}}]"#
        ) + r#","tax_rates":[],"users":[]}"#
    };
    let tax = |extra: &str| {
        format!(
            r#"{{"version":1,"products":[],"tax_rates":[{{"id":"t-1","name":"VAT","rate_bps":1100,"is_default":false,"is_inclusive":false{extra}}}]"#
        ) + r#","users":[]}"#
    };
    let cases = [
        // Control-bearing primary identity (merged identity check).
        r#"{"version":1,"products":[{"id":"p1","sku":"TE\u0007A","name":"Tea","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}],"tax_rates":[],"users":[]}"#
            .to_string(),
        product(r#","category_id":" cat-1 ""#),
        product(r#","category_id":"""#),
        product(r#","store_id":" store-1 ""#),
        product(r#","store_id":"store\u0007-1""#),
        tax(r#","legal_entity_id":" ent-1 ""#),
        tax(r#","location_id":" loc-1 ""#),
        tax(r#","legal_entity_id":"""#),
        r#"{"version":1,"products":[],"tax_rates":[],"users":[{"id":"u1","username":"bob","display_name":"Bob","role_id":" cashier ","is_active":true}]}"#
            .to_string(),
    ];
    for json in &cases {
        let conn = crate::migrations::fresh_db();
        conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
        seed_snapshot_role(&conn, "cashier");
        let store = Store::new(&conn);
        assert!(
            apply_snapshot(&store, &snapshot_from_json(json)).is_err(),
            "noncanonical reference identity must refuse: {json}"
        );
        assert_eq!(count_rows(&conn, "products"), 0, "{json}");
        assert_eq!(count_rows(&conn, "tax_rates"), 0, "{json}");
        assert_eq!(count_rows(&conn, "users"), 0, "{json}");
    }
}

#[test]
fn apply_snapshot_rejects_oversize_sku_and_name() {
    // The local door refuses sku > 50 chars and name > 255 chars; the
    // bulk path must not smuggle in rows no other door would accept.
    let conn = crate::migrations::fresh_db();
    let store = Store::new(&conn);
    let long_sku = "S".repeat(51);
    let snapshot = snapshot_from_json(&format!(
        r#"{{"version":1,"products":[{{"id":"p1","sku":"{long_sku}","name":"Ok","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}}],"tax_rates":[],"users":[]}}"#
    ));
    assert!(
        apply_snapshot(&store, &snapshot).is_err(),
        "51-char sku must refuse"
    );
    let long_name = "N".repeat(256);
    let snapshot = snapshot_from_json(&format!(
        r#"{{"version":1,"products":[{{"id":"p1","sku":"OK-SKU","name":"{long_name}","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}}],"tax_rates":[],"users":[]}}"#
    ));
    assert!(
        apply_snapshot(&store, &snapshot).is_err(),
        "256-char name must refuse"
    );
    assert_eq!(count_rows(&conn, "products"), 0);
}

#[test]
fn apply_snapshot_rejects_duplicate_rows_within_snapshot() {
    // A duplicate identity inside one snapshot cannot come from an
    // honest single-tenant producer (UNIQUE(tenant_id, sku) /
    // UNIQUE(tenant_id, username) / PK(id) server-side) — it is
    // tenant mixing or corruption, and upsert last-wins would
    // silently pick one row's price/role/rate.
    let cases = [
        // Duplicate sku, different prices.
        r#"{"version":1,"products":[
            {"id":"p1","sku":"DUP","name":"First","price_minor":100,"currency":"USD","track_serial":false,"is_active":true},
            {"id":"p2","sku":"DUP","name":"Second","price_minor":200,"currency":"USD","track_serial":false,"is_active":true}],
            "tax_rates":[],"users":[]}"#,
        // Duplicate product id under different SKUs.
        r#"{"version":1,"products":[
            {"id":"p1","sku":"SKU-1","name":"One","price_minor":100,"currency":"USD","track_serial":false,"is_active":true},
            {"id":"p1","sku":"SKU-2","name":"Two","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}],
            "tax_rates":[],"users":[]}"#,
        // Duplicate non-blank barcode under different SKUs.
        r#"{"version":1,"products":[
            {"id":"p1","sku":"BC-1","name":"One","price_minor":100,"currency":"USD","track_serial":false,"is_active":true,"barcode":"8990001"},
            {"id":"p2","sku":"BC-2","name":"Two","price_minor":100,"currency":"USD","track_serial":false,"is_active":true,"barcode":" 8990001 "}],
            "tax_rates":[],"users":[]}"#,
        // Duplicate tax-rate id, different rates.
        r#"{"version":1,"products":[],"tax_rates":[
            {"id":"t-dup","name":"VAT","rate_bps":1100,"is_default":false,"is_inclusive":false},
            {"id":"t-dup","name":"VAT","rate_bps":500,"is_default":false,"is_inclusive":false}],
            "users":[]}"#,
        // Duplicate username, different roles.
        r#"{"version":1,"products":[],"tax_rates":[],"users":[
            {"id":"u1","username":"carol","display_name":"Carol","role_id":"cashier","is_active":true},
            {"id":"u2","username":"carol","display_name":"Carol","role_id":"admin","is_active":true}]}"#,
        // Duplicate user id under different usernames.
        r#"{"version":1,"products":[],"tax_rates":[],"users":[
            {"id":"u1","username":"carol","display_name":"Carol","role_id":"cashier","is_active":true},
            {"id":"u1","username":"dave","display_name":"Dave","role_id":"cashier","is_active":true}]}"#,
    ];
    for json in cases {
        let conn = crate::migrations::fresh_db();
        seed_snapshot_role(&conn, "cashier");
        seed_snapshot_role(&conn, "admin");
        let store = Store::new(&conn);
        assert!(
            apply_snapshot(&store, &snapshot_from_json(json)).is_err(),
            "duplicate row within one snapshot must refuse: {json}"
        );
        assert_eq!(count_rows(&conn, "products"), 0, "{json}");
        assert_eq!(count_rows(&conn, "tax_rates"), 0, "{json}");
        assert_eq!(count_rows(&conn, "users"), 0, "{json}");
    }
}

#[test]
fn apply_snapshot_blank_barcodes_do_not_occupy_the_unique_slot() {
    // The local door normalises a blank barcode to NULL (MSL-45) so
    // it cannot occupy the UNIQUE barcode slot while reading back
    // absent; two blank-barcode rows must both land.
    let conn = crate::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = snapshot_from_json(
        r#"{"version":1,"products":[
            {"id":"p1","sku":"NB-1","name":"One","price_minor":100,"currency":"USD","track_serial":false,"is_active":true,"barcode":""},
            {"id":"p2","sku":"NB-2","name":"Two","price_minor":100,"currency":"USD","track_serial":false,"is_active":true,"barcode":"   "},
            {"id":"p3","sku":"NB-3","name":"Three","price_minor":100,"currency":"USD","track_serial":false,"is_active":true,"barcode":" 8990002 "}],
            "tax_rates":[],"users":[]}"#,
    );
    let result = apply_snapshot(&store, &snapshot).unwrap();
    assert_eq!(result.products_pulled, 3);
    let blanks: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM products WHERE barcode IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        blanks, 2,
        "blank barcodes land as NULL, like the local door"
    );
    let padded: String = conn
        .query_row("SELECT barcode FROM products WHERE sku = 'NB-3'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(padded, "8990002", "barcode is stored trimmed");
}

#[test]
fn apply_snapshot_skips_a_tax_rate_with_a_malformed_or_inverted_window() {
    // Authoring refuses a malformed date and an empty period
    // (TaxRateWindow::validate); the resolver treats an unparseable
    // window as "does not cover". Importing one over a good local
    // row would silently disable that rate, so the row is skipped —
    // this arm's existing convention (scope, ceiling, rounding) —
    // while the rest of the snapshot lands.
    let conn = crate::migrations::fresh_db();
    let store = Store::new(&conn);
    let good = snapshot_from_json(
        r#"{"version":1,"products":[],"tax_rates":[
            {"id":"t-vat","name":"VAT","rate_bps":1100,"is_default":false,"is_inclusive":false,"effective_from":"2026-01-01"}],
            "users":[]}"#,
    );
    apply_snapshot(&store, &good).unwrap();

    let snapshot = snapshot_from_json(
        r#"{"version":1,
            "products":[{"id":"p1","sku":"WIN-1","name":"Window Item","price_minor":100,"currency":"USD","track_serial":false,"is_active":true}],
            "tax_rates":[
                {"id":"t-vat","name":"VAT","rate_bps":1100,"is_default":false,"is_inclusive":false,"effective_from":"2026-13-01"},
                {"id":"t-inv","name":"Inverted","rate_bps":500,"is_default":false,"is_inclusive":false,"effective_from":"2027-01-01","effective_to":"2026-01-01"},
                {"id":"t-eq","name":"Empty","rate_bps":500,"is_default":false,"is_inclusive":false,"effective_from":"2026-06-01","effective_to":"2026-06-01"},
                {"id":"t-ok","name":"OK","rate_bps":500,"is_default":false,"is_inclusive":false,"effective_from":"2026-01-01","effective_to":"2027-01-01"}],
            "users":[]}"#,
    );
    let result = apply_snapshot(&store, &snapshot)
        .expect("one bad window must not poison the whole snapshot");
    assert_eq!(result.products_pulled, 1);
    assert_eq!(
        result.tax_rates_pulled, 1,
        "only the usable rate lands; bad windows skip"
    );
    let kept: Option<String> = conn
        .query_row(
            "SELECT effective_from FROM tax_rates WHERE id = 't-vat'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        kept.as_deref(),
        Some("2026-01-01"),
        "the local copy keeps its window"
    );
    assert_eq!(
        count_rows(&conn, "tax_rates"),
        2,
        "t-vat (kept) + t-ok; inverted/empty rows never land"
    );
}

#[test]
fn money_ceiling_upsert_products_skips_over_ceiling_price_and_keeps_local_copy() {
    let mut conn = crate::migrations::fresh_db();
    let good: Vec<SnapshotProduct> = serde_json::from_str(
        r#"[{"sku":"PRICE-MAX","name":"Coffee","price_minor":5000,"currency":"USD","track_serial":false,"is_active":true}]"#,
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    assert_eq!(upsert_products(&tx, &good).unwrap(), 1);
    tx.commit().unwrap();

    let poisoned: Vec<SnapshotProduct> = serde_json::from_str(
        r#"[{"sku":"PRICE-MAX","name":"Coffee","price_minor":1000000000001,"currency":"USD","track_serial":false,"is_active":true},
            {"sku":"PRICE-MAXOK","name":"Tea","price_minor":1000000000000,"currency":"USD","track_serial":false,"is_active":true}]"#,
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    assert_eq!(
        upsert_products(&tx, &poisoned).unwrap(),
        1,
        "only the at-ceiling row is applied"
    );
    tx.commit().unwrap();

    let kept: i64 = conn
        .query_row(
            "SELECT price_minor FROM products WHERE sku = 'PRICE-MAX'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 5000, "over-ceiling snapshot price must not overwrite");
    let landed: i64 = conn
        .query_row(
            "SELECT price_minor FROM products WHERE sku = 'PRICE-MAXOK'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(landed, 1_000_000_000_000, "boundary price lands");
}

/// A locally trashed user must stay inactive when a snapshot pull
/// carries the same username as active: the snapshot has no
/// `deleted_at`, so the conflict arm used to set `is_active = 1`
/// while leaving the tombstone in place, manufacturing the
/// trashed-but-active shape every holder gate then has to refuse.
/// The pull is not a restore door (that would also resurrect the
/// preserved local PIN), so the tombstone wins on the active flag
/// while profile fields still sync.
#[test]
fn upsert_users_never_reactivates_a_trashed_local_user() {
    let mut conn = crate::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO roles (id, name, permissions) VALUES ('r-staff', 'Staff', '[]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, deleted_at)
         VALUES ('u-trashed', 'alice', 'REAL-LOCAL-HASH', 'Alice', 'r-staff', 0,
                 '2026-12-29T00:00:00.000Z');",
    )
    .unwrap();

    let rows: Vec<SnapshotUser> = serde_json::from_str(
        r#"[{"id":"u-remote","username":"alice","display_name":"Alice Synced","role_id":"r-staff","is_active":true},
            {"id":"u-live","username":"bob","display_name":"Bob","role_id":"r-staff","is_active":true}]"#,
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    assert_eq!(upsert_users(&tx, &rows).unwrap(), 2);
    tx.commit().unwrap();

    let (active, deleted_at, display, hash): (i64, Option<String>, String, String) = conn
        .query_row(
            "SELECT is_active, deleted_at, display_name, pin_hash FROM users WHERE username = 'alice'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        active, 0,
        "a trashed user must not be reactivated by a pull"
    );
    assert_eq!(
        deleted_at.as_deref(),
        Some("2026-12-29T00:00:00.000Z"),
        "the tombstone itself is untouched"
    );
    assert_eq!(display, "Alice Synced", "profile fields still sync");
    assert_eq!(hash, "REAL-LOCAL-HASH", "the local credential is preserved");

    let bob_active: i64 = conn
        .query_row(
            "SELECT is_active FROM users WHERE username = 'bob'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bob_active, 1, "a live snapshot user still lands active");
}

#[test]
fn snapshot_boolean_number_refuses_by_field_name() {
    // Boolean B twin of the platform-sync transport proof: a peer
    // sending 2/-1 for a boolean column refuses naming the field,
    // never reaching the schema CHECK as an unnamed constraint error.
    for (label, json, field) in [
        (
            "product is_active 2",
            r#"{"sku":"SKU-1","name":"Widget","price_minor":100,
                "currency":"IDR","track_serial":true,"is_active":2}"#,
            "is_active",
        ),
        (
            "product track_serial -1",
            r#"{"sku":"SKU-1","name":"Widget","price_minor":100,
                "currency":"IDR","track_serial":-1,"is_active":true}"#,
            "track_serial",
        ),
        (
            "tax is_default 2",
            r#"{"id":"t-1","name":"VAT","rate_bps":1100,
                "is_default":2,"is_inclusive":false}"#,
            "is_default",
        ),
        (
            "tax is_inclusive -1",
            r#"{"id":"t-1","name":"VAT","rate_bps":1100,
                "is_default":true,"is_inclusive":-1}"#,
            "is_inclusive",
        ),
        (
            "user is_active -1",
            r#"{"username":"alice","display_name":"Alice",
                "role_id":"role-staff","is_active":-1}"#,
            "is_active",
        ),
    ] {
        let err = match label {
            l if l.starts_with("product") => {
                serde_json::from_str::<SnapshotProduct>(json).unwrap_err()
            }
            l if l.starts_with("tax") => serde_json::from_str::<SnapshotTaxRate>(json).unwrap_err(),
            _ => serde_json::from_str::<SnapshotUser>(json).unwrap_err(),
        }
        .to_string();
        assert!(
            err.contains(&format!("{field}: expected boolean")),
            "{label} must refuse naming {field}, got: {err}"
        );
    }
}

#[test]
fn apply_snapshot_refuses_out_of_bounds_stamps_and_normalizes_offsets() {
    let conn = crate::migrations::fresh_db();
    let store = Store::new(&conn);
    for bad in [
        "not-a-stamp",
        "9999-01-01T00:00:00Z",
        "1999-01-01T00:00:00Z",
    ] {
        let snapshot = snapshot_from_json(&format!(
            r#"{{"version":1,"products":[
                {{"id":"p1","sku":"STAMP-BAD","name":"Bad","price_minor":100,"currency":"USD","track_serial":false,"is_active":true,"updated_at":"{bad}"}}],
                "tax_rates":[],"users":[]}}"#
        ));
        assert!(
            apply_snapshot(&store, &snapshot).is_err(),
            "updated_at={bad} must refuse"
        );
    }
    let snapshot = snapshot_from_json(
        r#"{"version":1,"products":[
            {"id":"p1","sku":"STAMP-OK","name":"Ok","price_minor":100,"currency":"USD","track_serial":false,"is_active":true,
             "created_at":"2026-01-01T07:00:00+07:00","updated_at":"2026-01-02T07:00:00+07:00"}],
            "tax_rates":[],"users":[]}"#,
    );
    apply_snapshot(&store, &snapshot).unwrap();
    let (created, updated): (String, String) = conn
        .query_row(
            "SELECT created_at, updated_at FROM products WHERE sku = 'STAMP-OK'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(created, "2026-01-01T00:00:00.000Z");
    assert_eq!(updated, "2026-01-02T00:00:00.000Z");
}
