//! Tests for `metrics.rs` — registration and rendering invariants.
//!
//! The metrics are static `LazyLock` declarations that self-register on
//! first access. The invariants worth pinning:
//! - `render_metrics()` emits every metric family (none silently dropped)
//! - every metric name is a valid Prometheus name (`[a-zA-Z_:][a-zA-Z0-9_:]*`)
//! - the label vectors expose their declared label dimensions

use super::*;

/// Prometheus metric name grammar: `[a-zA-Z_:][a-zA-Z0-9_:]*`.
fn is_valid_prometheus_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == ':') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
}

#[test]
fn render_metrics_emits_every_family() {
    let output = render_metrics();
    for name in [
        "sync_pushes_total",
        "sync_anchor_expired_total",
        "sync_pull_row_decode_failures_total",
        "prune_queue_deleted_total",
        "prune_sent_reports_deleted_total",
        "rate_limit_429_total",
        "webhook_5xx_total",
        "sync_push_duration_ms",
        "sync_pull_duration_ms",
        "sync_batch_size_bytes",
        "health_checks_total",
        "health_check_failures_total",
        "health_db_latency_micros",
        "db_connection_contention_seconds",
        "oz_rls_enforced",
        "oz_rls_protected_tables",
        "oz_rls_forced_tables",
        "oz_rls_expected_policies",
        "oz_rls_granted_tables",
        "oz_tenantless_rejections_total",
    ] {
        assert!(
            output.contains(name),
            "render_metrics() must emit {name} (output: {output})"
        );
    }
}

#[test]
fn every_metric_name_is_a_valid_prometheus_name() {
    let output = render_metrics();
    // Collect the `# HELP <name>` / `# TYPE <name>` declarations.
    let declared: Vec<&str> = output
        .lines()
        .filter(|l| l.starts_with("# TYPE "))
        .map(|l| {
            l.trim_start_matches("# TYPE ")
                .split_whitespace()
                .next()
                .unwrap_or("")
        })
        .filter(|n| !n.is_empty())
        .collect();
    assert!(!declared.is_empty(), "render_metrics() declares families");
    for name in &declared {
        assert!(
            is_valid_prometheus_name(name),
            "invalid Prometheus metric name: {name}"
        );
    }
}

#[test]
fn all_declared_names_are_known_families() {
    // Guard against a typo'd metric name registering silently: every
    // declared family must be one we intentionally expose.
    //
    // **Re-derive this list, do not eyeball it.** It has to equal the metric
    // names declared in `metrics.rs`, and it silently drifts: the three
    // families below were missing until a test finally exercised the code
    // path that registers them, at which point an unrelated suite failed.
    // Compare with:
    //
    //   grep -n 'Counter::new(\|Gauge::new(\|HistogramOpts::new(' -A 2 \
    //     apps/cloud-server/src/metrics.rs | grep -o '"[a-z_0-9]*"' | sort -u
    let known = [
        "oz_image_bytes_used",
        "oz_image_gc_deleted_total",
        "sync_anchor_check_skipped_total",
        "sync_pushes_total",
        "sync_anchor_expired_total",
        "sync_pull_row_decode_failures_total",
        "prune_queue_deleted_total",
        "prune_sent_reports_deleted_total",
        "rate_limit_429_total",
        "webhook_5xx_total",
        "sync_push_duration_ms",
        "sync_pull_duration_ms",
        "sync_batch_size_bytes",
        "health_checks_total",
        "health_check_failures_total",
        "health_db_latency_micros",
        "db_connection_contention_seconds",
        "oz_rls_enforced",
        "oz_rls_protected_tables",
        "oz_rls_forced_tables",
        "oz_rls_expected_policies",
        "oz_rls_granted_tables",
        "oz_tenantless_rejections_total",
    ];
    let output = render_metrics();
    for line in output.lines().filter(|l| l.starts_with("# TYPE ")) {
        let name = line
            .trim_start_matches("# TYPE ")
            .split_whitespace()
            .next()
            .unwrap_or("");
        assert!(
            known.contains(&name),
            "undeclared metric family in output: {name}"
        );
    }
}

#[test]
fn rate_limit_429_exposes_both_limiter_labels() {
    // ensure_registered() pre-creates sync + token labels; both must
    // appear in the rendered output as distinct series.
    let output = render_metrics();
    assert!(
        output.contains("limiter=\"sync\""),
        "sync limiter series must render"
    );
    assert!(
        output.contains("limiter=\"token\""),
        "token limiter series must render"
    );
}

// ── D3 (ADR #43): /metrics render cache ─────────────────────────────────

#[test]
fn render_cache_serves_stored_text_within_ttl() {
    let cache = MetricsRenderCache::new();
    assert_eq!(cache.get(METRICS_RENDER_TTL), None, "fresh cache is empty");

    cache.store("fake exposition".to_owned());
    let served = cache.get(METRICS_RENDER_TTL);
    assert_eq!(
        served.as_deref(),
        Some("fake exposition"),
        "stored text must be served while younger than the TTL"
    );
}

#[test]
fn render_cache_expires_after_ttl() {
    let cache = MetricsRenderCache::new();
    cache.store("stale text".to_owned());
    // A zero-length TTL makes any stored entry older than the window.
    assert_eq!(
        cache.get(std::time::Duration::ZERO),
        None,
        "entry older than the TTL must be treated as expired"
    );
}

#[test]
fn render_metrics_cached_returns_identical_text_on_repeat_calls() {
    // Within the TTL the cache must hand back the exact same bytes (no
    // drift in ordering or formatting between scrapes).
    let first = render_metrics_cached();
    let second = render_metrics_cached();
    assert_eq!(first, second, "cached /metrics body must be byte-identical");
    assert!(!first.is_empty(), "cached /metrics body must not be empty");
}

/// The tenantless-rejection counter must add only the delta between samples:
/// two renders after one refusal must not count it twice, and a later refusal
/// must still land.
#[test]
fn tenantless_rejections_are_counted_once_per_delta() {
    let base = TENANTLESS_REJECTIONS_TOTAL.get();
    let start = kasirmu_api::auth::tenantless_rejections_total();

    record_tenantless_sample(start + 2);
    record_tenantless_sample(start + 2); // same reading again — no double count
    record_tenantless_sample(start + 5);

    assert_eq!(
        TENANTLESS_REJECTIONS_TOTAL.get(),
        base + 5,
        "three samples of one monotonic reading must add exactly its growth"
    );
}

/// The posture gauges must mirror the facts `/health` just read, so a scrape
/// cannot show `enforced=1` beside a zero protected-table count.
#[test]
fn rls_gauges_follow_the_recorded_facts() {
    let facts = crate::db::RlsFacts {
        role: "oz_app".into(),
        is_superuser: false,
        can_bypass_rls: false,
        forced_tables: 31,
        protected_tables: 31,
        expected_tables_present: 31,
        tenant_scoped_policy_tables: 31,
        rls_enabled_tables: 31,
        granted_tables: 31,
    };
    record_rls_facts(&facts, true);
    assert_eq!(RLS_ENFORCED.get(), 1);
    assert_eq!(RLS_PROTECTED_TABLES.get(), 31);
    assert_eq!(RLS_FORCED_TABLES.get(), 31);
    assert_eq!(RLS_GRANTED_TABLES.get(), 31);
    // Derived from the pinned list rather than a literal: adding a table to
    // EXPECTED_RLS_TABLES must not turn this guard red for the wrong reason.
    assert_eq!(
        RLS_EXPECTED_POLICIES.get(),
        crate::db::EXPECTED_RLS_TABLES.len() as i64
    );

    let mut degraded = facts;
    degraded.granted_tables = 30;
    record_rls_facts(&degraded, false);
    assert_eq!(RLS_ENFORCED.get(), 0, "a grant gap must clear enforced");
    assert_eq!(RLS_GRANTED_TABLES.get(), 30);
}
