//! Table-discovery snapshot for the desktop LAN shell: the union of
//! every open store's active tables, minus rows a peer would refuse
//! or cannot key on. Split from `setup_lan.rs` for the file-size
//! budget; the provider wiring stays there.

use foundation::identity::validate_optional_identity_exact;

/// Table states for the discovery payload: the union of every open
/// store's active tables.
///
/// Extracted from the provider closure so the union is drivable
/// without a Tauri app. A store that cannot be opened, locked or
/// read contributes nothing and only logs: the peer applies the
/// snapshot monotonically (unknown rows created, known rows only
/// when newer), so a partial union can leave a table stale but can
/// never roll one back or delete it -- refusing the whole snapshot
/// for one unreadable store would withhold every other store's
/// tables for no gain. The log line is the point: the closure this
/// replaces skipped a failed store silently, so a reconnecting peer
/// served a partial floor plan with nothing anywhere saying why.
///
/// A table id read from two stores publishes NEITHER copy: the peer
/// applies the union into one database keyed by id, so two rows
/// with one identity would let whichever copy lands last overwrite
/// the other store's table on its floor plan (the same ambiguity
/// the KDS snapshot rebuild refuses). The unambiguous tables still
/// publish.
///
/// A row the peer would refuse is withheld the same way (see
/// [`table_discovery_plausible`]): the peer validates the snapshot
/// whole before applying any of it, so one garbled local row would
/// otherwise reject every healthy table on every reconnect.
pub(crate) fn collect_table_states(
    db_manager: &platform_core::StoreDatabaseManager,
) -> Vec<kasirmu_core::Table> {
    let mut all_tables = Vec::new();
    for store_id in db_manager.open_store_ids() {
        let conn = match db_manager.open_store(&store_id) {
            Ok(conn) => conn,
            Err(e) => {
                tracing::warn!(store_id, error = ?e, "table discovery: store db unavailable; serving the other stores");
                continue;
            }
        };
        let db = match conn.lock() {
            Ok(db) => db,
            Err(_) => {
                tracing::warn!(
                    store_id,
                    "table discovery: store db lock poisoned; serving the other stores"
                );
                continue;
            }
        };
        let store = kasirmu_core::db::Store::new(&db);
        match store.list_tables(None) {
            Ok(tables) => all_tables.extend(tables),
            Err(e) => {
                tracing::warn!(store_id, error = %e, "table discovery: listing tables failed; serving the other stores");
            }
        }
    }
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut duplicated: std::collections::HashSet<String> = std::collections::HashSet::new();
    for table in &all_tables {
        if !seen.insert(table.id.as_str()) {
            duplicated.insert(table.id.clone());
        }
    }
    if !duplicated.is_empty() {
        tracing::warn!(
            duplicated = duplicated.len(),
            "table discovery: table id claimed by two stores; publishing neither copy"
        );
        all_tables.retain(|table| !duplicated.contains(table.id.as_str()));
    }
    let before = all_tables.len();
    all_tables.retain(table_discovery_plausible);
    if all_tables.len() != before {
        tracing::warn!(
            withheld = before - all_tables.len(),
            "table discovery: withholding rows a peer would refuse whole-snapshot"
        );
    }
    // Judged believable above is not enough: the peer stores a
    // present stamp verbatim as the row freshness, so publish the
    // canonical spelling the freshness doors compare as text.
    // Blank stays blank, the legacy spelling of absent.
    for table in &mut all_tables {
        for stamp in [&mut table.created_at, &mut table.updated_at] {
            if let Some(canonical) =
                foundation::timestamp::canonical_optional_stamp(Some(stamp.as_str()))
            {
                *stamp = canonical;
            }
        }
    }
    all_tables
}

/// Whether one table row may ride the discovery snapshot: the shape
/// the peer's whole-batch validation accepts (non-blank name,
/// non-negative capacity, finite in-bounds geometry at least the
/// producer minimum size, a status in the floor-plan vocabulary
/// paired with a sale link exactly when occupied -- the pair the
/// receive arm refuses whole when no producer could have minted
/// it, since core writes it verbatim and an inconsistent pair
/// wedges the peer floor plan occupied-yet-unopenable or
/// free-yet-owned), under an identity the peer can key on. A
/// blank id is not merely refused there -- the peer mints a fresh UUID for it on each
/// discovery, accumulating phantom tables -- and a padded or
/// control-bearing id (or active-sale link) is matched verbatim
/// downstream, so it names nothing a status/lease frame can
/// exact-match. Interior whitespace stays legitimate, matching the
/// lease tracker's table identity. Geometry bounds mirror the core
/// table validation the peer runs; the KDS snapshot gate above
/// mirrors its peer vocabulary the same way. The stamps must be
/// believable too (blank stays the legacy spelling of absent, which
/// the peer treats as create-only): the peer stores a present
/// `updated_at` verbatim as the row freshness, so a garbled or
/// far-future spelling parks that freshness beyond every legitimate
/// later edit or status transition, freezing the peer floor plan.
/// A believable stamp therefore publishes canonical (see
/// [`collect_table_states`]), not an offset or whole-second
/// spelling that sorts on the wrong side of the canonical shape
/// the freshness doors compare as text.
fn table_discovery_plausible(table: &kasirmu_core::Table) -> bool {
    foundation::identity::validate_identity_exact("table_id", &table.id).is_ok()
        && validate_optional_identity_exact("active_sale_id", table.active_sale_id.as_deref())
            .is_ok()
        && !table.name.trim().is_empty()
        && table.capacity >= 0
        && [table.pos_x, table.pos_y, table.width, table.height]
            .iter()
            .all(|value| value.is_finite() && (0.0..=100.0).contains(value))
        && table.width >= 2.0
        && table.height >= 2.0
        && kasirmu_core::TableStatus::from_str(&table.status).is_some()
        && (table.status == "occupied") == table.active_sale_id.is_some()
        && foundation::timestamp::bounded_stamps(&[
            ("created_at", Some(table.created_at.as_str())),
            ("updated_at", Some(table.updated_at.as_str())),
        ])
        .is_ok()
}
