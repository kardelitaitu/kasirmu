//! Cloud sync pull — snapshot fetch and local upsert, extracted from
//! `sync_client.rs` (F-011).
//!
//! Key items:
//! - [`Snapshot`] and its nested section types
//! - `fetch_snapshot_from_server`, `apply_snapshot`, `upsert_products`,
//!   `upsert_tax_rates`, `upsert_users`
//!
//! Invariants: SYNC-06 credential hygiene — users upsert with the
//! SNAPSHOT_PIN_HASH_PLACEHOLDER and pin_hash is omitted from UPDATE;
//! the pull applies in one transaction; `deny_unknown_fields` makes a
//! misbehaving server fail loudly.

use super::*;
use serde::Deserialize;

use crate::db::Store;
use crate::error::CoreError;
// ── Pull (snapshot import) ───────────────────────────────────────────
//
// `pull_snapshot` fetches the server's authoritative copy of the
// reference data (products, tax rates, users) and upserts it into the
// local DB inside a single transaction. Used by the `sync_pull`
// Tauri command when the user clicks "Pull from server" in the Sync
// tab — they want the server to be the new source of truth, and the
// local cache to match.

// Boolean B: a peer sending a number (2/-1) for a boolean column
// refuses by field name, never as an unnamed CHECK error at write.
foundation::exact_bool_deserializer!(de_track_serial, "track_serial");
foundation::exact_bool_deserializer!(de_is_active, "is_active");
foundation::exact_bool_deserializer!(de_is_default, "is_default");
foundation::exact_bool_deserializer!(de_is_inclusive, "is_inclusive");

/// Highest snapshot schema version this build understands.
///
/// Mirrors `platform_sync::transport::SNAPSHOT_SCHEMA_VERSION`; bump both together.
pub(crate) const SNAPSHOT_SCHEMA_VERSION: u32 = 1;

/// Server snapshot envelope. The server is expected to return the
/// flat column-shape for each row (matching the `products` / `tax_rates`
/// / `users` tables in the migrations) so the client can upsert
/// directly without remapping.
#[derive(Debug, Default, Deserialize)]
pub struct Snapshot {
    /// Schema version the server built this snapshot with.
    ///
    /// Absent means a legacy server (v1), mirroring
    /// `platform_sync::transport::SNAPSHOT_SCHEMA_VERSION`. A snapshot claiming a
    /// newer version is refused rather than half-applied (RUST-04 fail-closed).
    #[serde(default)]
    pub(crate) version: u32,
    /// Products to upsert, keyed by `sku`.
    ///
    /// REQUIRED, deliberately without `#[serde(default)]` — same
    /// ruling as the baseline flags below and the twin
    /// `platform_sync::transport::SyncSnapshotResponse`, whose Vec
    /// fields carry no default. The only producer always emits all
    /// three section keys, empty arrays included (the cloud
    /// snapshot handler builds the envelope from `snapshot_all`;
    /// the OpenAPI schema lists all three as required), so there
    /// is no partial-envelope shape: an absent section is a
    /// drifted payload, and defaulting it to empty would apply the
    /// rest and report success with 0 pulled — indistinguishable
    /// from a genuinely empty tenant section.
    pub(crate) products: Vec<SnapshotProduct>,
    /// Tax rates to upsert, keyed by `id`. REQUIRED — see `products`.
    pub(crate) tax_rates: Vec<SnapshotTaxRate>,
    /// Users to upsert, keyed by `username`. REQUIRED — see `products`.
    pub(crate) users: Vec<SnapshotUser>,
}

/// Flat product row matching the `products` table columns.
#[derive(Debug, Deserialize)]
pub(crate) struct SnapshotProduct {
    /// Internal row id (UUID v7). If absent, a fresh UUID is generated.
    id: Option<String>,
    /// Stock-keeping unit — UNIQUE column used for the upsert conflict target.
    sku: String,
    /// Display name.
    name: String,
    /// Price in minor units (e.g. cents).
    price_minor: i64,
    /// ISO-4217 currency code.
    currency: String,
    /// Optional category FK.
    category_id: Option<String>,
    /// Optional machine-readable barcode.
    barcode: Option<String>,
    /// ISO-8601 creation timestamp; `None` lets the DB default fill it.
    created_at: Option<String>,
    /// ISO-8601 last-update timestamp; defaults to `now()` on insert.
    updated_at: Option<String>,
    /// ISO-8601 last price-change timestamp; defaults to `now()`.
    price_updated_at: Option<String>,
    /// Whether the product requires serial-number capture at checkout.
    ///
    /// REQUIRED, deliberately without `#[serde(default)]` — same ruling as
    /// `SnapshotTaxRate::is_default` and the twin
    /// `platform_sync::transport::SnapshotProduct`: baseline column
    /// (`20260813_init.sql:450`), always emitted by both snapshot
    /// producers, and the upsert overwrites the stored flag, so a
    /// defaulted `false` would silently drop serial tracking.
    #[serde(deserialize_with = "de_track_serial")]
    track_serial: bool,
    /// Store scoping for the soft-scoping layer (migration 069/117).
    ///
    /// `None`/absent means the shared global catalog; `Some(id)` means the
    /// row is visible only to that store. Backward compatible: servers that
    /// omit the field deserialize as `None`, so every pulled row lands in
    /// the global catalog exactly as before.
    #[serde(default)]
    store_id: Option<String>,
    /// Product brand (free text, synced — ADR #36 D2).
    #[serde(default)]
    brand: Option<String>,
    /// Rack position code (synced).
    #[serde(default)]
    rack_location: Option<String>,
    /// Free-text notes (synced).
    #[serde(default)]
    notes: Option<String>,
    /// Unit of measure (synced).
    #[serde(default)]
    unit: Option<String>,
    /// Active/sellable status — synced so retirement propagates to every
    /// store. `cost_minor`, `default_supplier_id`, and `popularity_score` are
    /// deliberately absent (local-only, ADR #36 D2 / ADR #37 D4).
    ///
    /// REQUIRED, deliberately without a serde default: baseline column
    /// (`20260813_init.sql:457`), always emitted by both producers, and
    /// defaulting to `true` would resurrect a retired product as sellable
    /// on import, which overwrites the stored flag.
    #[serde(deserialize_with = "de_is_active")]
    is_active: bool,
}

/// Flat tax-rate row matching the `tax_rates` table columns.
#[derive(Debug, Deserialize)]
pub(crate) struct SnapshotTaxRate {
    /// Internal row id (UUID v7) — used as the upsert conflict target.
    id: String,
    /// Display name.
    name: String,
    /// Rate in basis points (1 bps = 0.01 %).
    rate_bps: i64,
    /// Whether this is the default tax rate for the store.
    ///
    /// REQUIRED, like `is_inclusive` below. Both mirrors of this wire struct —
    /// this one and `platform_sync::transport::SnapshotTaxRate` — carried
    /// `#[serde(default)]` on these two fields, so they agreed column-for-column
    /// on a default that is wrong. Keeping them in lockstep meant changing BOTH;
    /// the contract was satisfied, the value was not.
    /// Both columns exist in the BASELINE schema (`20260813_init.sql:885,888`), so
    /// the back-compat ruling that justifies the four scope/window fields below
    /// does not reach them — no server version could omit them. Defaulting to
    /// `false` is a MONEY bug rather than an absence: `is_inclusive = false` means
    /// "tax added on top", and the upsert overwrites the stored value with it.
    #[serde(deserialize_with = "de_is_default")]
    is_default: bool,
    /// Whether tax is included in the displayed price. Required — see `is_default`.
    #[serde(deserialize_with = "de_is_inclusive")]
    is_inclusive: bool,
    /// ISO-8601 creation timestamp.
    created_at: Option<String>,
    /// ISO-8601 last-update timestamp.
    updated_at: Option<String>,
    /// Scope: the legal entity, or `None` when this row is not entity-scoped.
    /// Mirrors `platform_sync::transport::SnapshotTaxRate` — the two structs
    /// are the two ends of one contract and must stay column-for-column.
    ///
    /// `#[serde(default)]` is the back-compat ruling, stated once and pinned by
    /// a test: a payload carrying NONE of the four scope/window keys lands as
    /// the tenant-global legacy row, which is exactly what every row written
    /// before 20260921 is. Absence here is not "unknown scope" and not an
    /// error — it is the pre-scoping shape.
    #[serde(default)]
    legal_entity_id: Option<String>,
    /// Scope: the location, or `None` when this row is not location-scoped.
    /// With the entity column this is one-or-the-other-or-neither;
    /// [`crate::db::tax::TaxRateScope`] is the type that cannot hold both.
    #[serde(default)]
    location_id: Option<String>,
    /// Validity window start, business date `YYYY-MM-DD`; `None` = no lower
    /// bound.
    #[serde(default)]
    effective_from: Option<String>,
    /// Validity window end, business date `YYYY-MM-DD`, EXCLUSIVE; `None` =
    /// does not expire. Carried verbatim rather than re-derived, so the
    /// boundary-day rule stays a single decision made in
    /// `crate::db::tax` and not one per transport.
    #[serde(default)]
    effective_to: Option<String>,
    /// E1 statutory rounding directive stored on the rate (`''` =
    /// no directive, the store preference applies; else a `RoundingMode`
    /// serde snake_case name). D64 binding condition (a): this field exists
    /// so a hub-authored mode reaches branches instead of landing `''`
    /// silently. Same back-compat ruling as the scope fields: payloads
    /// written before 20260929 carry no key, and absence IS the empty
    /// sentinel — every pre-E1 row. The branch-side reader refuses a value
    /// outside the statutory alphabet (see `upsert_tax_rates`).
    #[serde(default)]
    rounding_mode: String,
}

/// Placeholder written into `users.pin_hash` for snapshot-imported users.
///
/// SYNC-06: the snapshot contract deliberately carries NO credential
/// material, so `upsert_users` cannot write a real verifier. This sentinel
/// can never match a bcrypt/argon2 verification, so a snapshot-imported
/// user cannot authenticate until a local administrator provisions their
/// PIN through the normal identity-management flow.
///
/// Shared with `platform-sync`'s `import_snapshot` so the sentinel lives
/// in exactly one place.
pub const SNAPSHOT_PIN_HASH_PLACEHOLDER: &str = "!snapshot-no-credential!";

/// Flat user row matching the `users` table columns (minus secrets).
///
/// SYNC-06: `pin_hash` is intentionally absent from the snapshot
/// contract — a sync token with snapshot access must never receive
/// credential-verifier material for tenant users. `deny_unknown_fields`
/// makes the client fail loudly if a (buggy/older) server ever sends a
/// `pin_hash` field instead of silently importing it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotUser {
    /// Internal row id (UUID v7).
    pub(crate) id: Option<String>,
    /// Login username — UNIQUE column used for the upsert conflict target.
    pub(crate) username: String,
    /// Display name shown on the POS UI.
    pub(crate) display_name: String,
    /// FK to `roles.id`.
    pub(crate) role_id: String,
    /// Whether this user can log in.
    ///
    /// REQUIRED, deliberately without a serde default: baseline column
    /// (`20260813_init.sql:978`), always emitted by both producers, and
    /// defaulting to `true` would re-enable a disabled operator on
    /// import, which overwrites the stored flag.
    #[serde(deserialize_with = "de_is_active")]
    pub(crate) is_active: bool,
    /// ISO-8601 creation timestamp.
    pub(crate) created_at: Option<String>,
    /// ISO-8601 last-update timestamp.
    pub(crate) updated_at: Option<String>,
}

/// Fetch a snapshot from the server via `GET /api/sync/snapshot` (async).
#[cfg(feature = "sync-http")]
pub async fn fetch_snapshot_from_server(config: &SyncConfig) -> Result<Snapshot, SyncHttpError> {
    let url = format!(
        "{}/api/sync/snapshot",
        config.server_url.trim_end_matches('/')
    );
    // COR-31: this was a bare Client::new(), which has no timeout at all —
    // an unreachable or stalled server parked the sync loop here forever,
    // with no error surfaced and no progress. The sync_client.rs stamp
    // suggested 60s; 120s is used instead because reqwest's timeout also
    // covers the body read, and a snapshot is a bulk payload — the same
    // reasoning behind HTTP_REQUEST_TIMEOUT on the export path. The goal is
    // to turn an unbounded hang into a reported failure, not to be tight:
    // a timeout short enough to cut off a legitimate large pull on a slow
    // shop link would trade one outage for another.
    let mut request = hardened_http_client_builder(std::time::Duration::from_secs(120))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| SyncHttpError::Network(format!("http client: {e}")))?
        .get(&url)
        .header("Accept", "application/json");

    if let Some(ref key) = config.api_key {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }

    let resp = request
        .send()
        .await
        .map_err(|e| SyncHttpError::Network(e.to_string()))?;

    let resp = ensure_http_success(resp).await?;

    // 64 MiB snapshot cap: whole reference catalog, generous by design
    // (see SYNC_SNAPSHOT_MAX_BYTES) but a gzip bomb is refused on its
    // decompressed size instead of buffering to EOF.
    let snapshot: Snapshot =
        read_sync_response_json(resp, SYNC_SNAPSHOT_MAX_BYTES, "snapshot").await?;

    Ok(snapshot)
}

/// Stub used when `sync-http` feature is disabled.
///
/// C53: this was the ONE sibling that did not match the rest — it returned
/// [`SyncHttpError::Network`] with a longer, pull-specific message, where the
/// other five returned [`SyncHttpError::Client`] with the plain one. The
/// divergence is unified here, deliberately, for two reasons established by
/// reading the callers rather than by preference:
///
/// 1. **A build with no HTTP is not a network failure.** `Network` means a
///    request was attempted and failed; nothing is attempted here. `Client`
///    is the honest variant, and it is the one every sibling already used.
/// 2. **No caller branches on the variant.** The only match on the pull
///    result that names a variant is `matches!(snapshot, Err(AuthExpired))`
///    (crates/kasirmu-bridge/src/sync.rs:698); the error is otherwise consumed
///    by a catch-all `Err(e) => Ok(PullResult { error: Some(e.to_string()), .. })`
///    (crates/kasirmu-bridge/src/sync.rs:94-99). So the
///    variant carries no behaviour for a caller to lose — but the MESSAGE
///    does reach an operator through that `to_string()`, which is why the
///    wording is now the shared one and not a pull-only second phrasing.
#[cfg(not(feature = "sync-http"))]
pub async fn fetch_snapshot_from_server(_config: &SyncConfig) -> Result<Snapshot, SyncHttpError> {
    Err(crate::sync_client::sync_http_disabled_error())
}

/// The barcode a snapshot product lands with: trimmed, blank as NULL.
///
/// Mirrors the local door's `normalise_barcode` (MSL-45) and the twin
/// applier's `snapshot_barcode` (`platform/sync/src/lib.rs`): a blank
/// value must not occupy the UNIQUE barcode slot while reading back
/// as absent. A server row carrying `''` travels as `Some("")` — the
/// producers omit only NULL optionals — so without this the bulk path
/// stored a barcode no other door would accept. The trim/blank rule
/// itself is foundation's [`foundation::Barcode`], shared by both
/// appliers.
fn snapshot_barcode(raw: Option<&str>) -> Option<String> {
    raw.and_then(|barcode| foundation::Barcode::new(barcode).ok())
        .map(|barcode| barcode.as_str().to_owned())
}

/// Refuse a snapshot carrying garbage or duplicate rows, before the
/// transaction opens — the whole snapshot, never a partial apply.
///
/// This is the same policy the twin applier enforces in
/// `platform/sync/src/lib.rs::import_snapshot` (b79b347e4); the two
/// must stay in lockstep. It is mirrored rather than shared because
/// the wire row shapes differ (here product/user `id` is optional —
/// absent generates a UUID, present-but-blank refuses — where the
/// twin's is required), so a single validator would need an adapter
/// per applier anyway; the primitives that can be shared already
/// are ([`foundation::Currency`], [`foundation::Barcode`]).
///
/// Duplicate identities inside one snapshot refuse the whole import:
/// both producers select a single tenant's rows from tables carrying
/// UNIQUE(tenant_id, sku) / UNIQUE(tenant_id, username) / PK(id), so
/// a duplicate cannot come from an honest producer — it is tenant
/// mixing or corruption, and the upserts' last-wins would silently
/// pick one row's price/role/rate while the pulled count claimed
/// both. Currency is a free TEXT column server-side, so garbage can
/// travel; every queue arm parses it through [`foundation::Currency`]
/// (trim, three ASCII letters, canonical uppercase), and this path
/// must not store the payload bytes verbatim. The sku/name ceilings
/// are the local door's (`create_product_with_attributes`).
/// One snapshot row's stamps, bounded — the twin of platform-sync's
/// `snapshot_stamps_are_bounded`. Present stamps must parse, sit
/// at/after the floor, not be beyond the future skew tolerance,
/// and `created_at` must not postdate `updated_at`; absent stays
/// absent. Whole-snapshot refusal, like every guard here.
fn snapshot_stamps_are_bounded(
    row: &str,
    stamps: &[(&str, Option<&str>)],
) -> Result<(), CoreError> {
    foundation::timestamp::bounded_stamps(stamps)
        .map_err(|(field, fault)| CoreError::Internal(format!("snapshot {row} {field} {fault}")))
}

/// Validate a snapshot before applying it (see the module policy above).
fn validate_snapshot(snapshot: &Snapshot) -> Result<(), CoreError> {
    let mut seen_product_skus = std::collections::HashSet::new();
    let mut seen_product_ids = std::collections::HashSet::new();
    let mut seen_barcodes = std::collections::HashSet::new();
    for p in &snapshot.products {
        // Every identity on the row — primary (id/sku) and reference
        // (category_id/store_id) — must be canonical: blank, padded, or
        // control-bearing names no stored row. A padded SKU lands verbatim
        // as a phantom product PO creation/receiving can never resolve; a
        // padded store_id is neither NULL-global nor its store, invisible
        // to every store reader; references otherwise fail FK-opaque or
        // land verbatim where the per-connection pragma is off. Absent
        // optionals are legitimate. Queue arms refuse the same shapes.
        if p.name.trim().is_empty() || p.currency.trim().is_empty() {
            return Err(CoreError::Internal(format!(
                "snapshot product has blank required field (sku='{}', name='{}', currency='{}')",
                p.sku, p.name, p.currency
            )));
        }
        if let Some((field, value)) = foundation::first_noncanonical_reference(&[
            ("id", p.id.as_deref()),
            ("sku", Some(&p.sku)),
            ("category_id", p.category_id.as_deref()),
            ("store_id", p.store_id.as_deref()),
        ]) {
            return Err(CoreError::Internal(format!(
                "snapshot product has noncanonical {field} '{value}'"
            )));
        }
        if p.sku.chars().count() > 50 || p.name.chars().count() > 255 {
            return Err(CoreError::Internal(format!(
                "snapshot product '{}' has oversize sku or name ({} / {} chars, caps 50 / 255)",
                p.sku,
                p.sku.chars().count(),
                p.name.chars().count()
            )));
        }
        if p.currency.trim().parse::<foundation::Currency>().is_err() {
            return Err(CoreError::Internal(format!(
                "snapshot product '{}' has invalid currency '{}'",
                p.sku, p.currency
            )));
        }
        if !seen_product_skus.insert(p.sku.as_str())
            || p.id
                .as_deref()
                .is_some_and(|id| !seen_product_ids.insert(id))
            || snapshot_barcode(p.barcode.as_deref())
                .is_some_and(|barcode| !seen_barcodes.insert(barcode))
        {
            return Err(CoreError::Internal(format!(
                "snapshot product '{}' duplicates an earlier row's sku, id, or barcode",
                p.sku
            )));
        }
        snapshot_stamps_are_bounded(
            &format!("product '{}'", p.sku),
            &[
                ("created_at", p.created_at.as_deref()),
                ("updated_at", p.updated_at.as_deref()),
                ("price_updated_at", p.price_updated_at.as_deref()),
            ],
        )?;
    }
    let mut seen_tax_rate_ids = std::collections::HashSet::new();
    for r in &snapshot.tax_rates {
        if !seen_tax_rate_ids.insert(r.id.as_str()) {
            return Err(CoreError::Internal(format!(
                "snapshot tax rate '{}' duplicates an earlier row's id",
                r.id
            )));
        }
        if r.name.trim().is_empty() {
            return Err(CoreError::Internal(
                "snapshot tax rate has blank name".to_owned(),
            ));
        }
        // Id plus scope identities, canonical like the product row above:
        // a noncanonical scope exact-match-misses the applicability probe,
        // so the rate is silently SKIPPED and the global rate prices that
        // scope. Absent scope stays the legitimate tenant-global row.
        if let Some((field, value)) = foundation::first_noncanonical_reference(&[
            ("id", Some(&r.id)),
            ("legal_entity_id", r.legal_entity_id.as_deref()),
            ("location_id", r.location_id.as_deref()),
        ]) {
            return Err(CoreError::Internal(format!(
                "snapshot tax rate has noncanonical {field} '{value}'"
            )));
        }
        snapshot_stamps_are_bounded(
            &format!("tax rate '{}'", r.id),
            &[
                ("created_at", r.created_at.as_deref()),
                ("updated_at", r.updated_at.as_deref()),
            ],
        )?;
    }
    let mut seen_usernames = std::collections::HashSet::new();
    let mut seen_user_ids = std::collections::HashSet::new();
    for u in &snapshot.users {
        if u.display_name.trim().is_empty() {
            return Err(CoreError::Internal(format!(
                "snapshot user '{}' has blank display_name",
                u.username
            )));
        }
        // Id/username/role_id canonical, same ruling as the rows above.
        if let Some((field, value)) = foundation::first_noncanonical_reference(&[
            ("id", u.id.as_deref()),
            ("username", Some(&u.username)),
            ("role_id", Some(&u.role_id)),
        ]) {
            return Err(CoreError::Internal(format!(
                "snapshot user has noncanonical {field} '{value}'"
            )));
        }
        if !seen_usernames.insert(u.username.as_str())
            || u.id.as_deref().is_some_and(|id| !seen_user_ids.insert(id))
        {
            return Err(CoreError::Internal(format!(
                "snapshot user '{}' duplicates an earlier row's username or id",
                u.username
            )));
        }
        snapshot_stamps_are_bounded(
            &format!("user '{}'", u.username),
            &[
                ("created_at", u.created_at.as_deref()),
                ("updated_at", u.updated_at.as_deref()),
            ],
        )?;
    }
    Ok(())
}

/// Apply a fetched snapshot to the local database inside a single
/// transaction. This is the DB-only phase that runs after the async
/// `fetch_snapshot_from_server` call completes.
pub fn apply_snapshot(store: &Store, snapshot: &Snapshot) -> Result<PullResult, CoreError> {
    // SYNC-PULL-SCHEMA-VERSION-01: the sibling applier refuses a snapshot built by
    // a NEWER server (`platform/sync/src/lib.rs:539-543`); this one applied its rows
    // into a schema that does not know their columns.
    if snapshot.version > SNAPSHOT_SCHEMA_VERSION {
        return Err(CoreError::Internal(format!(
            "snapshot schema version {} is newer than this build supports ({SNAPSHOT_SCHEMA_VERSION})",
            snapshot.version
        )));
    }
    validate_snapshot(snapshot)?;
    let tx = store.conn.unchecked_transaction()?;

    let products_pulled = upsert_products(&tx, &snapshot.products)?;
    let tax_rates_pulled = upsert_tax_rates(&tx, &snapshot.tax_rates)?;
    let users_pulled = upsert_users(&tx, &snapshot.users)?;

    tx.commit()?;

    tracing::info!(
        products = products_pulled,
        tax_rates = tax_rates_pulled,
        users = users_pulled,
        "applied server snapshot to local db"
    );

    Ok(PullResult {
        products_pulled,
        tax_rates_pulled,
        users_pulled,
        error: None,
    })
}

fn upsert_products(
    tx: &rusqlite::Transaction<'_>,
    rows: &[SnapshotProduct],
) -> Result<usize, CoreError> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut count = 0usize;
    let mut stmt = tx.prepare(
        "INSERT INTO products (id, sku, name, price_minor, currency,
                               category_id, barcode, created_at, updated_at,
                               price_updated_at, track_serial, store_id,
                               brand, rack_location, notes, unit, is_active)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7,
                 COALESCE(?8, ?11), COALESCE(?9, ?11), COALESCE(?10, ?11), ?12, ?13,
                 ?14, ?15, ?16, ?17, ?18)
         ON CONFLICT (tenant_id, sku) DO UPDATE SET
             name            = excluded.name,
             price_minor     = excluded.price_minor,
             currency        = excluded.currency,
             category_id     = excluded.category_id,
             barcode         = excluded.barcode,
             updated_at      = COALESCE(excluded.updated_at, ?11),
             price_updated_at = COALESCE(excluded.price_updated_at, ?11),
             track_serial    = excluded.track_serial,
             store_id        = excluded.store_id,
             brand           = excluded.brand,
             rack_location   = excluded.rack_location,
             notes           = excluded.notes,
             unit            = excluded.unit,
             is_active       = excluded.is_active",
    )?;
    for p in rows {
        // SYNC-PULL-PRICE-UNVALIDATED-01: the sibling snapshot applier refuses a
        // negative price (`platform/sync/src/lib.rs:553-558`) and the local doors do
        // too (`products_crud.rs:382-387`); this one wrote it. Skip the row and keep
        // the local copy, the convention the tax-rate arm below already uses.
        if p.price_minor < 0 {
            tracing::warn!(sku = %p.sku, price_minor = p.price_minor, "snapshot product skipped: negative price");
            continue;
        }
        // MONEY-BOUNDS: ceiling twin of the sign guard above — the local
        // product doors refuse a price above MAX_MINOR_UNITS, so a
        // snapshot must not smuggle one in. Same skip-the-row convention.
        if !foundation::money::minor_within_ceiling(p.price_minor) {
            tracing::warn!(sku = %p.sku, price_minor = p.price_minor, "snapshot product skipped: price above ceiling");
            continue;
        }
        let id =
            p.id.clone()
                .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
        // Validated in `validate_snapshot`; store the canonical code,
        // never the payload spelling (the queue arms'
        // parse_pull_currency ruling, mirrored from the twin applier).
        let currency = p
            .currency
            .trim()
            .parse::<foundation::Currency>()
            .map_or_else(|_| p.currency.clone(), |c| c.to_string());
        let barcode = snapshot_barcode(p.barcode.as_deref());
        stmt.execute(rusqlite::params![
            id,
            p.sku,
            p.name,
            p.price_minor,
            currency,
            p.category_id,
            barcode.as_deref(),
            foundation::timestamp::canonical_optional_stamp(p.created_at.as_deref()),
            foundation::timestamp::canonical_optional_stamp(p.updated_at.as_deref()),
            foundation::timestamp::canonical_optional_stamp(p.price_updated_at.as_deref()),
            now,
            i64::from(p.track_serial),
            p.store_id,
            p.brand,
            p.rack_location,
            p.notes,
            p.unit,
            i64::from(p.is_active),
        ])?;
        count += 1;
    }
    Ok(count)
}

/// Whether a snapshot tax rate's scope can be honoured in THIS database.
///
/// `true` means the row may be written. Three cases return `false`:
///
/// * the row is scoped to an entity or location that does not exist locally —
///   writing it would fail the FK, and NULLing the scope out instead is the
///   exact bug this function exists to prevent: a rate meant for one location
///   silently becoming the tenant-global answer for every location;
/// * the row is scoped to BOTH (ambiguous — no tier may claim it, so the
///   branch refuses it rather than guessing, matching
///   [`crate::db::tax::TaxRateScope::classify`]).
///
/// Skipping is safe in a way flattening is not: the resolver's answer for "no
/// scoped row matches" is the tenant-global row, which is the same answer the
/// branch had before the pull. Nothing is priced with a rate meant for
/// somewhere else.
fn snapshot_tax_rate_scope_is_applicable(
    tx: &rusqlite::Transaction<'_>,
    rate: &SnapshotTaxRate,
) -> Result<bool, CoreError> {
    let exists = |sql: &str, id: &str| -> Result<bool, CoreError> {
        match tx.query_row(sql, rusqlite::params![id], |_| Ok(())) {
            Ok(()) => Ok(true),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(e) => Err(e.into()),
        }
    };
    match (rate.legal_entity_id.as_deref(), rate.location_id.as_deref()) {
        (None, None) => Ok(true),
        (Some(_), Some(_)) => Ok(false),
        (Some(entity), None) => exists("SELECT 1 FROM legal_entities WHERE id = ?1", entity),
        (None, Some(location)) => exists("SELECT 1 FROM locations WHERE id = ?1", location),
    }
}

fn upsert_tax_rates(
    tx: &rusqlite::Transaction<'_>,
    rows: &[SnapshotTaxRate],
) -> Result<usize, CoreError> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut count = 0usize;
    let mut skipped: Vec<String> = Vec::new();
    let mut skipped_rounding: Vec<(String, String)> = Vec::new();
    let mut skipped_rate: Vec<(String, i64)> = Vec::new();
    let mut skipped_window: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    let mut stmt = tx.prepare(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive,
                                created_at, updated_at,
                                legal_entity_id, location_id,
                                effective_from, effective_to,
                                rounding_mode)
         VALUES (?1, ?2, ?3, ?4, ?5,
                 COALESCE(?6, ?8), COALESCE(?7, ?8),
                 ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
             name            = excluded.name,
             rate_bps        = excluded.rate_bps,
             is_default      = excluded.is_default,
             is_inclusive    = excluded.is_inclusive,
             updated_at      = COALESCE(excluded.updated_at, ?8),
             legal_entity_id = excluded.legal_entity_id,
             location_id     = excluded.location_id,
             effective_from  = excluded.effective_from,
             effective_to    = excluded.effective_to,
             rounding_mode   = excluded.rounding_mode",
    )?;
    for r in rows {
        if !snapshot_tax_rate_scope_is_applicable(tx, r)? {
            skipped.push(r.id.clone());
            continue;
        }
        // E1: a directive outside the statutory alphabet would fail the
        // schema CHECK mid-pull; skipping keeps the rest of the snapshot
        // importing and is logged below. Flattening to '' is what is NOT
        // allowed — that would round a statutory rate with the preference.
        if !matches!(r.rounding_mode.as_str(), "" | "half_up" | "truncate") {
            skipped_rounding.push((r.id.clone(), r.rounding_mode.clone()));
            continue;
        }
        // TAX-CEIL-01 follow-up: the device APPLY path re-validates the
        // authoring ceiling instead of trusting a snapshot that bypassed the
        // API. A rate outside 0..=MAX_TAX_RATE_BPS is REFUSED (skip and warn),
        // never clamped or flattened; the local copy, if any, keeps its value.
        if !(0..=crate::db::tax::MAX_TAX_RATE_BPS).contains(&r.rate_bps) {
            skipped_rate.push((r.id.clone(), r.rate_bps));
            continue;
        }
        // A malformed or inverted validity window is refused the
        // same way: the resolver reads an unparseable window as
        // "does not cover", so writing it over a good local row
        // would silently disable the rate. Skip and warn; the
        // local copy, if any, keeps its window.
        if !foundation::tax::snapshot_tax_window_is_applicable(
            r.effective_from.as_deref(),
            r.effective_to.as_deref(),
        ) {
            skipped_window.push((
                r.id.clone(),
                r.effective_from.clone(),
                r.effective_to.clone(),
            ));
            continue;
        }
        // The four scope/window columns are assigned UNCONDITIONALLY on
        // conflict, deliberately NOT COALESCE(excluded.x, tax_rates.x). The
        // server is the authoritative copy here (that is the whole premise of
        // a pull), so a scope REMOVED at the hub must clear at the branch;
        // COALESCE would keep a stale scope alive forever and the branch would
        // keep applying a location rate it was told to stop scoping.
        stmt.execute(rusqlite::params![
            r.id,
            r.name,
            r.rate_bps,
            i64::from(r.is_default),
            i64::from(r.is_inclusive),
            foundation::timestamp::canonical_optional_stamp(r.created_at.as_deref()),
            foundation::timestamp::canonical_optional_stamp(r.updated_at.as_deref()),
            now,
            r.legal_entity_id,
            r.location_id,
            r.effective_from,
            r.effective_to,
            r.rounding_mode,
        ])?;
        count += 1;
    }
    if !skipped.is_empty() {
        tracing::warn!(
            tax_rate_ids = ?skipped,
            count = skipped.len(),
            "snapshot tax rates skipped: their scope target is absent locally, or the              row is scoped to both an entity and a location. Flattening the scope would              make a rate meant for one location answer for every location, so the row is              refused instead and the tenant-global rate keeps applying."
        );
    }
    if !skipped_rounding.is_empty() {
        tracing::warn!(
            skipped = ?skipped_rounding,
            count = skipped_rounding.len(),
            "snapshot tax rates skipped: rounding_mode outside the statutory              alphabet ('', 'half_up', 'truncate'). Flattening it to '' would round a              statutory rate with the store preference, so the row is refused and the              local copy, if any, keeps its current value."
        );
    }
    if !skipped_window.is_empty() {
        tracing::warn!(
            skipped = ?skipped_window,
            count = skipped_window.len(),
            "snapshot tax rates skipped: validity window malformed or inverted; the local copy, if any, keeps its window"
        );
    }
    if !skipped_rate.is_empty() {
        tracing::warn!(
            skipped = ?skipped_rate,
            count = skipped_rate.len(),
            max_bps = crate::db::tax::MAX_TAX_RATE_BPS,
            "snapshot tax rates skipped: rate_bps outside the authoring ceiling 0..=MAX_TAX_RATE_BPS"
        );
    }
    Ok(count)
}

#[cfg(test)]
#[path = "sync_pull_tests.rs"]
mod tests;

fn upsert_users(tx: &rusqlite::Transaction<'_>, rows: &[SnapshotUser]) -> Result<usize, CoreError> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    // SYNC-06: `pin_hash` is never taken from the snapshot. New rows get a
    // non-verifiable placeholder, and on conflict the EXISTING local hash
    // is preserved (the UPDATE clause deliberately omits `pin_hash`) — a
    // snapshot pull can neither replicate credentials nor lock out an
    // operator who already has a working PIN.
    // The conflict arm likewise never reactivates a locally trashed
    // user: the snapshot carries no `deleted_at`, so assigning
    // `excluded.is_active` unconditionally manufactured a
    // trashed-but-active holder (tombstone retained, flag set) that
    // every holder gate then had to refuse. A pull is not a restore
    // door — clearing the tombstone would also resurrect the
    // preserved local PIN — so a trashed row stays inactive while
    // its profile fields still sync.
    let mut stmt = tx.prepare(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id,
                            is_active, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6,
                 COALESCE(?7, ?9), COALESCE(?8, ?9))
         ON CONFLICT (tenant_id, username) DO UPDATE SET
             display_name = excluded.display_name,
             role_id      = excluded.role_id,
             is_active    = CASE WHEN users.deleted_at IS NOT NULL
                                 THEN 0 ELSE excluded.is_active END,
             updated_at   = COALESCE(excluded.updated_at, ?9)",
    )?;
    for u in rows {
        let id =
            u.id.clone()
                .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
        stmt.execute(rusqlite::params![
            id,                                                                       // ?1
            u.username,                                                               // ?2
            SNAPSHOT_PIN_HASH_PLACEHOLDER, // ?3 — never a real verifier
            u.display_name,                // ?4
            u.role_id,                     // ?5
            i64::from(u.is_active),        // ?6
            foundation::timestamp::canonical_optional_stamp(u.created_at.as_deref()), // ?7
            foundation::timestamp::canonical_optional_stamp(u.updated_at.as_deref()), // ?8
            now,                           // ?9 — default for created_at / updated_at
        ])?;
    }
    Ok(rows.len())
}
