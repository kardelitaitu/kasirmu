//! Unit tests for the Postgres popularity twin's pure helpers.
//!
//! The async query functions need a live Postgres pool (their integration
//! arms are `pg-tests`-gated in `Cargo.toml`), so only the pure period-key
//! handling is covered here — which is exactly where this module drifted from
//! `kasirmu_core::db::popularity`.

use super::*;

#[test]
fn a_monthly_bucket_key_parses_into_a_date() {
    // The twin's trend query emits the same bucket keys the SQLite original
    // does: `YYYY-MM-DD` for daily/weekly and `LEFT(created_at, 7)` — that
    // is `YYYY-MM` — for monthly. A key that fails to parse is dropped from
    // its category's series, and the forecast then reports zeros for every
    // category instead of failing.
    assert!(
        parse_period_start("2026-07-15").is_some(),
        "daily/weekly bucket key must parse"
    );
    assert!(
        parse_period_start("2026-07").is_some(),
        "monthly bucket key must parse, not be silently dropped"
    );
}

#[test]
fn a_full_means_map_parses_every_category_and_the_global_entry() {
    let raw = r#"{"": {"sales": 10, "search": 20, "edits": 30},
                 "bev": {"sales": 1.5, "search": 2.5, "edits": 3.5}}"#;
    let map = parse_category_means(raw);
    assert_eq!(
        map.len(),
        2,
        "both the global and the category entry survive"
    );
    assert_eq!(map[""], (10.0, 20.0, 30.0));
    assert_eq!(map["bev"], (1.5, 2.5, 3.5));
}

#[test]
fn an_absent_unparseable_or_non_object_means_cache_parses_to_an_empty_map() {
    // The cache is locally rebuilt, not a source of truth, so every shape
    // that is not the expected `{category: {sales,search,edits}}` object
    // degrades to empty rather than erroring — the trend then scores against
    // (0,0,0), which is what the pre-O-M02 per-category reader produced.
    for raw in [
        "",                  // nothing written yet
        "not json at all",   // truncated / hand-edited value
        "[1, 2, 3]",         // array, not an object
        "\"a bare string\"", // string
        "42",                // number
        "{}",                // object with no categories at all
    ] {
        assert!(
            parse_category_means(raw).is_empty(),
            "{raw} must parse to an empty map, not a partial one"
        );
    }
}

#[test]
fn a_means_entry_defaults_its_missing_or_non_numeric_fields_to_zero() {
    let raw = r#"{"partial": {"sales": 3.5}, "bad": {"sales": "many", "search": null}}"#;
    let map = parse_category_means(raw);
    assert_eq!(map["partial"], (3.5, 0.0, 0.0));
    assert_eq!(
        map["bad"],
        (0.0, 0.0, 0.0),
        "a non-numeric field reads as 0.0"
    );
}

#[test]
fn a_point_resolves_its_category_mean_then_the_global_then_zero() {
    let empty = std::collections::HashMap::new();
    assert_eq!(
        resolve_point_means(&empty, "bev"),
        (0.0, 0.0, 0.0),
        "an empty cache must not panic and must read as no smoothing data"
    );

    let map = parse_category_means(
        r#"{"": {"sales": 10, "search": 20, "edits": 30},
             "bev": {"sales": 1, "search": 2, "edits": 3}}"#,
    );
    assert_eq!(resolve_point_means(&map, "bev"), (1.0, 2.0, 3.0));
    assert_eq!(
        resolve_point_means(&map, "unmapped-category"),
        (10.0, 20.0, 30.0),
        "an uncached category falls back to the \"\" global entry"
    );

    let no_global = parse_category_means(r#"{"bev": {"sales": 1, "search": 2, "edits": 3}}"#);
    assert_eq!(
        resolve_point_means(&no_global, "other"),
        (0.0, 0.0, 0.0),
        "with no \"\" entry there is no fallback, and the zero triple stands"
    );
}
