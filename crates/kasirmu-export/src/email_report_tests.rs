use super::*;
use crate::rows::{
    CategoryBreakdownRow, DailyRevenueRow, HourlyHeatmapRow, LowStockAlert, StockAlertEvent,
    TopProductRow,
};
use crate::test_support::FakeSettings;
use crate::{AnalyticsBundle, ExportMetadata, SettingsStore};

// ── Helper: build a minimal AnalyticsBundle without DB ───────────────────────

fn minimal_bundle() -> AnalyticsBundle {
    AnalyticsBundle {
        metadata: ExportMetadata {
            exported_at: "2026-08-31T00:00:00Z".into(),
            tenant_id: "t1".into(),
            store_name: "Test".into(),
            version: "0.0.33".into(),
        },
        daily_revenue: vec![],
        weekly_revenue: vec![],
        monthly_revenue: vec![],
        top_products: vec![],
        hourly_heatmap: vec![],
        category_breakdown: vec![],
        low_stock_alerts: vec![],
        active_stock_alerts: vec![],
        category_popularity: vec![],
        category_forecast: vec![],
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// EXISTING TESTS (preserved)
// ═══════════════════════════════════════════════════════════════════════════════

#[test]
fn smtp_config_defaults() {
    let cfg = SmtpConfig::default();
    assert!(cfg.host.is_empty());
    assert_eq!(cfg.port, 587);
    assert!(cfg.username.is_none());
    assert!(cfg.password.is_none());
    assert!(cfg.from.is_empty());
    assert!(cfg.use_tls);
}

#[test]
fn smtp_config_valid_passes() {
    let cfg = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        username: Some("user".into()),
        password: Some("pass".into()),
        from: "reports@store.com".into(),
        use_tls: true,
    };
    assert!(cfg.validate().is_ok());
}

#[test]
fn smtp_config_empty_host_fails() {
    let cfg = SmtpConfig {
        host: String::default(),
        ..SmtpConfig::default()
    };
    let err = cfg.validate().unwrap_err();
    assert!(format!("{err}").contains("host"));
}

#[test]
fn smtp_config_zero_port_fails() {
    let cfg = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 0,
        ..SmtpConfig::default()
    };
    let err = cfg.validate().unwrap_err();
    assert!(format!("{err}").contains("port"));
}

#[test]
fn smtp_config_invalid_from_email_fails() {
    let cfg = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        from: "not-an-email".into(),
        ..SmtpConfig::default()
    };
    let err = cfg.validate().unwrap_err();
    assert!(format!("{err}").contains("valid email"));
}

#[test]
fn smtp_config_from_with_at_only_fails() {
    let cfg = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        from: "user@".into(),
        ..SmtpConfig::default()
    };
    let err = cfg.validate().unwrap_err();
    assert!(format!("{err}").contains("valid email"));
}

#[test]
fn smtp_config_save_and_load() {
    let s = FakeSettings::default();
    let loaded = get_smtp_config(&s).unwrap();
    assert!(loaded.is_none());

    let cfg = SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        username: Some("apikey".into()),
        password: Some("secret123".into()),
        from: "pos@mystore.com".into(),
        use_tls: true,
    };
    save_smtp_config(&s, &cfg).unwrap();
    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(loaded.host, "smtp.example.com");
    assert_eq!(loaded.port, 587);
    assert_eq!(loaded.username, Some("apikey".into()));
    assert_eq!(loaded.password, Some("secret123".into()));
    assert_eq!(loaded.from, "pos@mystore.com");
    assert!(loaded.use_tls);
}

#[test]
fn smtp_config_roundtrip_none_values() {
    let s = FakeSettings::default();
    let cfg = SmtpConfig {
        host: "mail.server.com".into(),
        port: 25,
        username: None,
        password: None,
        from: "noreply@server.com".into(),
        use_tls: false,
    };
    save_smtp_config(&s, &cfg).unwrap();
    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(loaded.host, "mail.server.com");
    assert!(loaded.username.is_none());
    assert!(loaded.password.is_none());
    assert!(!loaded.use_tls);
}
// ── Keep-on-blank merge (the smtp_config data-loss guard) ───────────────────

/// The bug this pins: `smtp_config` is on `SECRET_KEY_DENY_LIST`, so the
/// email-report card cannot read the stored password back. It renders an
/// empty field and saves a blob whose `password` is null. Before the merge,
/// that write replaced the stored secret with null and mail silently stopped
/// sending; now the stored password survives and every other field updates.
#[test]
fn save_smtp_config_null_password_preserves_stored_password() {
    let s = FakeSettings::default();
    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.old.com".into(),
            port: 465,
            username: Some("ops@mystore.com".into()),
            password: Some("stored-secret".into()),
            from: "reports@mystore.com".into(),
            use_tls: true,
        },
    )
    .unwrap();

    // What the card posts when the operator edits host/from and never
    // touches the (unreadable) password field.
    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.new.com".into(),
            port: 587,
            username: Some("new-user@mystore.com".into()),
            password: None,
            from: "changed@mystore.com".into(),
            use_tls: false,
        },
    )
    .unwrap();

    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(
        loaded.password.as_deref(),
        Some("stored-secret"),
        "an absent/null password means the masked field was not modified, not clear it"
    );
    // The rest of the blob must still update — the merge is password-only.
    assert_eq!(loaded.host, "smtp.new.com");
    assert_eq!(loaded.port, 587);
    assert_eq!(loaded.username.as_deref(), Some("new-user@mystore.com"));
    assert_eq!(loaded.from, "changed@mystore.com");
    assert!(!loaded.use_tls);
}

/// The same guard on the raw-JSON entry point the generic settings write
/// surface uses: a blob with an explicit `"password":null` keeps the secret.
#[test]
fn save_smtp_config_json_null_password_preserves_stored_password() {
    let s = FakeSettings::default();
    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.old.com".into(),
            from: "reports@mystore.com".into(),
            password: Some("stored-secret".into()),
            ..SmtpConfig::default()
        },
    )
    .unwrap();

    save_smtp_config_json(&s,
        r#"{"host":"smtp.new.com","port":2525,"username":null,"password":null,"from":"x@mystore.com","use_tls":false}"#,
    )
    .unwrap();

    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(loaded.password.as_deref(), Some("stored-secret"));
    assert_eq!(loaded.host, "smtp.new.com");
    assert_eq!(loaded.port, 2525);
    assert_eq!(loaded.from, "x@mystore.com");
}

/// Keep-on-blank must not become keep-forever: a genuinely supplied password
/// still overwrites the stored one, and it is still encrypted at rest.
#[test]
fn save_smtp_config_supplied_password_still_overwrites() {
    let s = FakeSettings::default();
    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.old.com".into(),
            from: "reports@mystore.com".into(),
            password: Some("old-secret".into()),
            ..SmtpConfig::default()
        },
    )
    .unwrap();

    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.old.com".into(),
            from: "reports@mystore.com".into(),
            password: Some("rotated-secret".into()),
            ..SmtpConfig::default()
        },
    )
    .unwrap();

    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(loaded.password.as_deref(), Some("rotated-secret"));
    let raw = s.get_setting(SMTP_CONFIG_SETTINGS_KEY).unwrap().unwrap();
    assert!(
        !raw.contains("rotated-secret"),
        "a supplied password must still be encrypted at rest, got: {raw}"
    );

    // An explicit empty string is the one shape that means clear.
    save_smtp_config_json(&s,
        r#"{"host":"smtp.old.com","port":587,"username":null,"password":"","from":"reports@mystore.com","use_tls":true}"#,
    )
    .unwrap();
    let cleared = get_smtp_config(&s).unwrap().unwrap();
    assert!(
        cleared.password.is_none(),
        "an explicit empty password is a clear, not a keep"
    );
}

/// The bug the password-only merge left behind: `SmtpConfig` has TWO optional
/// fields and the carry-over named one of them. A relay account is not a
/// secret, but a stored password with a nulled account authenticates as
/// nobody, and the card cannot read either back (the whole key is
/// deny-listed). The rule is now derived from the struct, so this test is
/// about the SHAPE of the fix, not about `username`: any optional field added
/// to `SmtpConfig` later is preserved by the same code path with no edit here.
#[test]
fn merge_preserves_every_absent_optional_field_not_just_the_password() {
    let stored = r#"{"host":"smtp.old.com","port":587,"username":"relay-account","password":"stored-secret","from":"reports@mystore.com","use_tls":true}"#;
    // A save that moves the relay and supplies neither optional field.
    let merged = merge_smtp_password_json(
        r#"{"host":"smtp.new.com","port":465,"from":"changed@mystore.com","use_tls":false}"#,
        Some(stored),
    )
    .unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&merged).unwrap();
    assert_eq!(parsed.username.as_deref(), Some("relay-account"));
    assert_eq!(parsed.password.as_deref(), Some("stored-secret"));
    // The supplied fields still move.
    assert_eq!(parsed.host, "smtp.new.com");
    assert_eq!(parsed.port, 465);
    assert_eq!(parsed.from, "changed@mystore.com");
    assert!(!parsed.use_tls);
    // And an explicit null behaves exactly like an absent key.
    let also = merge_smtp_password_json(
        r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"changed@mystore.com","use_tls":false}"#,
        Some(stored),
    )
    .unwrap();
    let also: SmtpConfig = serde_json::from_str(&also).unwrap();
    assert_eq!(also.username.as_deref(), Some("relay-account"));
    assert_eq!(also.password.as_deref(), Some("stored-secret"));
}

/// Keep-on-blank must not become keep-forever on the field that was never
/// covered: a supplied account still replaces the stored one, and an explicit
/// empty string still clears it.
#[test]
fn merge_supplied_username_overwrites_and_empty_username_clears() {
    let stored = r#"{"host":"smtp.old.com","port":587,"username":"relay-account","password":"stored-secret","from":"reports@mystore.com","use_tls":true}"#;
    let rotated = merge_smtp_password_json(
        r#"{"host":"smtp.old.com","port":587,"username":"new-account","password":"stored-secret","from":"reports@mystore.com","use_tls":true}"#,
        Some(stored),
    )
    .unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&rotated).unwrap();
    assert_eq!(
        parsed.username.as_deref(),
        Some("new-account"),
        "a supplied username must replace the stored one"
    );

    let cleared = merge_smtp_password_json(
        r#"{"host":"smtp.old.com","port":587,"username":"","password":"stored-secret","from":"reports@mystore.com","use_tls":true}"#,
        Some(stored),
    )
    .unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&cleared).unwrap();
    assert!(
        parsed.username.is_none(),
        "an explicit empty username is a clear, not a keep: {cleared}"
    );

    // The password in this blob is SUPPLIED, not absent, so it takes the one
    // per-field branch the merge has: it is replaced by its ciphertext. That
    // is the only way this assertion differs from the absent-password one
    // above, and pinning it here keeps the two policies from being conflated.
    let supplied = parsed
        .password
        .as_deref()
        .expect("a supplied password must survive the merge");
    assert_ne!(
        supplied, "stored-secret",
        "a supplied password must be encrypted at rest, never written as cleartext: {cleared}"
    );
    assert_eq!(
        kasirmu_crypto::decrypt_smtp_at_rest(supplied).unwrap(),
        "stored-secret",
        "the ciphertext must decode to the password the caller supplied"
    );
}

/// The generic settings write stores whatever blob it is handed, so a password
/// saved from the card lands as PLAINTEXT in the settings row — only
/// `save_smtp_config` encrypts. This pins the two properties that make the
/// routed path safe to switch on, using the same row the generic path writes.
///
/// NOTE: `save_smtp_config_json` has no production caller yet. The shells route
/// `smtp_config` through `run_set_setting` -> `Settings::set_tracked`, which
/// writes the blob verbatim. Until that routing lands this test pins the
/// CONTRACT of the routed path, not the behaviour of the shipped card.
#[test]
fn plaintext_blob_from_the_generic_path_is_readable_then_encrypted_on_save() {
    let s = FakeSettings::default();

    // Exactly what set_setting_scoped leaves in the settings row: the card
    // posts a blob, the generic setter writes it verbatim, no encryption.
    s.set_setting(
        SMTP_CONFIG_SETTINGS_KEY,
        r#"{"host":"smtp.legacy.com","port":587,"username":"ops","password":"plaintext-pass","from":"a@b.com","use_tls":true}"#,
    )
    .unwrap();
    let raw = s.get_setting(SMTP_CONFIG_SETTINGS_KEY).unwrap().unwrap();
    assert!(
        raw.contains("plaintext-pass"),
        "the generic path stores the password in cleartext, got: {raw}"
    );

    // Still readable: decrypt_smtp_at_rest passes non-ciphertext through, so a
    // cleartext legacy value is not a parse failure.
    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(loaded.password.as_deref(), Some("plaintext-pass"));

    // Keep-on-blank over a cleartext blob carries it forward verbatim rather
    // than nulling it — the merge never decrypts what it is only preserving.
    save_smtp_config_json(&s,
        r#"{"host":"smtp.changed.com","port":465,"username":"ops","password":null,"from":"a@b.com","use_tls":true}"#,
    )
    .unwrap();
    let kept = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(
        kept.password.as_deref(),
        Some("plaintext-pass"),
        "a cleartext stored password must survive a password-less save"
    );
    assert_eq!(kept.host, "smtp.changed.com");

    // The next save that DOES supply a password closes the cleartext hole.
    save_smtp_config_json(&s,
        r#"{"host":"smtp.changed.com","port":465,"username":"ops","password":"rotated-pass","from":"a@b.com","use_tls":true}"#,
    )
    .unwrap();
    let raw = s.get_setting(SMTP_CONFIG_SETTINGS_KEY).unwrap().unwrap();
    assert!(
        !raw.contains("rotated-pass"),
        "must not store cleartext: {raw}"
    );
    assert!(
        !raw.contains("plaintext-pass"),
        "cleartext must be replaced: {raw}"
    );
    let upgraded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(upgraded.password.as_deref(), Some("rotated-pass"));
}

/// The seam BOTH shells route `smtp_config` through. This is the call that
/// actually closes the data-loss bug: the card writes through the generic
/// settings setter, which asks here for the value to persist and then does its
/// own tracked write.
#[test]
fn merged_smtp_password_json_keeps_the_secret_for_a_passwordless_blob() {
    let s = FakeSettings::default();
    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.old.com".into(),
            from: "a@b.com".into(),
            password: Some("stored-secret".into()),
            ..SmtpConfig::default()
        },
    )
    .unwrap();

    let merged = merged_smtp_password_json(&s,
            r#"{"host":"smtp.new.com","port":25,"username":null,"password":null,"from":"b@c.com","use_tls":false}"#,
        )
        .unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&merged).unwrap();
    assert_eq!(parsed.host, "smtp.new.com");
    assert_eq!(parsed.port, 25);
    assert_eq!(parsed.from, "b@c.com");
    assert!(!parsed.use_tls);

    // Carried AS STORED — the seam never decrypts what it is only preserving,
    // so the field is byte-identical to the stored ciphertext, not cleartext.
    let stored_raw = s.get_setting(SMTP_CONFIG_SETTINGS_KEY).unwrap().unwrap();
    let stored: SmtpConfig = serde_json::from_str(&stored_raw).unwrap();
    assert_eq!(
        parsed.password, stored.password,
        "the password field must be carried over verbatim, not re-derived"
    );
    assert!(
        stored.password.is_some(),
        "the stored blob must hold a secret"
    );
    assert!(
        !merged.contains("stored-secret"),
        "the merged blob must not contain a cleartext secret: {merged}"
    );

    // The point of the whole exercise: what the generic writer persists with
    // this value still reads back as the operator's password.
    s.set_setting(SMTP_CONFIG_SETTINGS_KEY, &merged).unwrap();
    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(
        loaded.password.as_deref(),
        Some("stored-secret"),
        "a passwordless save routed through the seam must keep the secret"
    );
    assert_eq!(loaded.host, "smtp.new.com");
}

/// Lenient by contract: the generic setter has never required this key to hold
/// parseable JSON, so a non-blob value must pass through unchanged rather than
/// turning a data-loss fix into a write-path contract change. This is what
/// keeps `get_setting_redacts_secret_keys` — which stores the bare string
/// "smtp-secret" under this key — green.
#[test]
fn merged_smtp_password_json_passes_a_non_blob_value_through_unchanged() {
    let s = FakeSettings::default();
    assert_eq!(
        merged_smtp_password_json(&s, "smtp-secret").unwrap(),
        "smtp-secret"
    );
    assert_eq!(merged_smtp_password_json(&s, "").unwrap(), "");
}

/// The masked read-back ships a boolean and nothing else — the deny list
/// stays intact, so no surface returns the password itself.
#[test]
fn smtp_password_configured_reports_boolean_only() {
    let s = FakeSettings::default();
    assert!(!smtp_password_configured(&s).unwrap());

    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.test.com".into(),
            from: "t@t.com".into(),
            password: Some("a-secret".into()),
            ..SmtpConfig::default()
        },
    )
    .unwrap();
    assert!(smtp_password_configured(&s).unwrap());

    // A save that omits the password leaves the indicator true.
    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.other.com".into(),
            from: "t@t.com".into(),
            password: None,
            ..SmtpConfig::default()
        },
    )
    .unwrap();
    assert!(smtp_password_configured(&s).unwrap());
}

fn sample_bundle() -> AnalyticsBundle {
    // Hand-built rows: the DB assembly that used to produce this bundle
    // is pinned in kasirmu-core's export tests; the builder only reads
    // the rows.
    let mut bundle = minimal_bundle();
    bundle.daily_revenue = vec![DailyRevenueRow {
        date: "2026-07-20".into(),
        total_minor: 15_000,
        currency: "USD".into(),
        sale_count: 2,
        cogs_minor: 8_000,
        gross_profit_minor: 7_000,
        gross_margin_percent: 46.7,
        refund_minor: 0,
        net_revenue_minor: 15_000,
    }];
    bundle.top_products = vec![
        TopProductRow {
            currency: "USD".into(),
            product_id: "p-coffee".into(),
            sku: "COFFEE".into(),
            name: "Coffee".into(),
            total_qty: 2,
            total_minor: 7_000,
            cogs_minor: 4_000,
            gross_profit_minor: 3_000,
            gross_margin_percent: 42.9,
        },
        TopProductRow {
            currency: "USD".into(),
            product_id: "p-bagel".into(),
            sku: "BAGEL".into(),
            name: "Bagel".into(),
            total_qty: 1,
            total_minor: 8_000,
            cogs_minor: 4_000,
            gross_profit_minor: 4_000,
            gross_margin_percent: 50.0,
        },
    ];
    bundle
}

#[test]
fn report_email_subject_contains_store_and_date() {
    let bundle = sample_bundle();
    let email = ReportEmailBuilder::build(&bundle, "My Store", "2026-07-20");
    assert!(email.subject.contains("My Store"));
    assert!(email.subject.contains("2026-07-20"));
    assert!(email.subject.contains("kasir.mu Report"));
}

#[test]
fn report_email_html_contains_tables() {
    let bundle = sample_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.html_body.contains("<table"));
    assert!(email.html_body.contains("Daily Revenue"));
    assert!(email.html_body.contains("Top Products"));
    assert!(email.html_body.contains("Gross Profit"));
    assert!(email.html_body.contains("Margin"));
    assert!(email.html_body.contains("kasir.mu Report"));
    assert!(email.html_body.contains("</html>"));
}

#[test]
fn report_email_text_contains_sections() {
    let bundle = sample_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.text_body.contains("DAILY REVENUE"));
    assert!(email.text_body.contains("TOP PRODUCTS"));
    assert!(email.text_body.contains("Gross Profit"));
    assert!(email.text_body.contains("Margin"));
    assert!(email.text_body.contains("kasir.mu Report"));
}

#[test]
fn report_email_top_products_show_gross_profit_and_margin() {
    // The row the DB assembly produced for 2 x COFFEE at 350.00 with a
    // 200.00 unit cost: revenue 700.00, gross profit 300.00, margin 42.9%.
    let mut bundle = minimal_bundle();
    bundle.top_products = vec![TopProductRow {
        currency: "USD".into(),
        product_id: "p-coffee".into(),
        sku: "COFFEE".into(),
        name: "Coffee".into(),
        total_qty: 2,
        total_minor: 70_000,
        cogs_minor: 40_000,
        gross_profit_minor: 30_000,
        gross_margin_percent: 42.857,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    // EML-CUR-01: the amount carries the row currency, so the cell reads
    // `300.00 USD` and not an unlabelled `300.00`.
    assert!(email.html_body.contains(">300.00 USD</td>"));
    assert!(email.html_body.contains("42.9%"));
    assert!(email.text_body.contains("300.00"));
    assert!(email.text_body.contains("42.9%"));
}

#[test]
fn report_email_empty_bundle_generates_minimal() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Empty Store", "period");
    assert!(email.html_body.contains("kasir.mu Report"));
    assert!(!email.html_body.contains("Daily Revenue"));
    assert!(email.text_body.contains("kasir.mu Report"));
}

#[test]
fn html_escape_handles_special_chars() {
    assert_eq!(html_escape("a&b<c>d\"e"), "a&amp;b&lt;c&gt;d&quot;e");
}

// ═══════════════════════════════════════════════════════════════════════════════
// NEW TESTS: COR-36 bug, format_amount, edge cases, sections
// ═══════════════════════════════════════════════════════════════════════════════

// ── COR-36: char-boundary truncation (fixed) ──────────────────────────────────
//
// render_text previously truncated product names at byte 21: `&row.name[..21]`,
// which panicked on multi-byte UTF-8. Now uses char_indices for char-boundary
// slicing — multi-byte names are truncated safely with `…` appended.

#[test]
fn render_text_multibyte_name_truncates_safely() {
    // "Café Latte 拿鐵 濃縮" is 28 bytes in UTF-8.
    // Byte 21 falls inside the 3-byte character 拿 (bytes 20-22).
    // The old code panicked — the new code truncates at char boundary.
    let name = "Café Latte 拿鐵 濃縮";
    let mut bundle = minimal_bundle();
    bundle.top_products = vec![TopProductRow {
        currency: "USD".into(),
        product_id: "p1".into(),
        sku: "COFFEE".into(),
        name: name.to_string(),
        total_qty: 10,
        total_minor: 3500,
        cogs_minor: 2000,
        gross_profit_minor: 1500,
        gross_margin_percent: 42.9,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today").text_body;
    // COR-36: must not panic — the truncated name ends with `…`.
    assert!(
        email.contains('…'),
        "multi-byte name should be truncated with …"
    );
    // The full name should NOT appear (it's longer than 22 chars).
    assert!(
        !email.contains("濃縮"),
        "full multi-byte name must not appear"
    );
}

#[test]
fn render_text_ascii_name_truncates_correctly() {
    // ASCII name > 22 bytes should be truncated safely.
    let name = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"; // 26 bytes
    let mut bundle = minimal_bundle();
    bundle.top_products = vec![TopProductRow {
        currency: "USD".into(),
        product_id: "p1".into(),
        sku: "SKU".into(),
        name: name.to_string(),
        total_qty: 5,
        total_minor: 1000,
        cogs_minor: 500,
        gross_profit_minor: 500,
        gross_margin_percent: 50.0,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    // ASCII truncation: &name[..21] = "ABCDEFGHIJKLMNO……PQRSTU" + "\u{2026}"
    assert!(email.text_body.contains("ABCDEFGHIJKLMNO"));
    // The full name should NOT appear (it's longer than 22 chars)
    assert!(!email.text_body.contains(name));
}

#[test]
fn render_text_short_name_not_truncated() {
    // Name ≤ 22 bytes should NOT be truncated.
    let name = "Latte"; // 5 bytes
    let mut bundle = minimal_bundle();
    bundle.top_products = vec![TopProductRow {
        currency: "USD".into(),
        product_id: "p1".into(),
        sku: "SKU".into(),
        name: name.to_string(),
        total_qty: 5,
        total_minor: 1000,
        cogs_minor: 500,
        gross_profit_minor: 500,
        gross_margin_percent: 50.0,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.text_body.contains("Latte"));
    assert!(!email.text_body.contains("Latte…"));
}

// ── EML-CUR-01: every table must format in the row's own currency ───────────

/// A store selling in IDR has no minor unit, so 1_500_000 minor units is
/// 1_500_000 rupiah. The old renderer passed an empty currency code and
/// divided by 100, printing 15000.00 next to a Daily Revenue table that
/// printed the same money correctly.
#[test]
fn top_products_revenue_uses_the_row_currency_exponent() {
    let mut bundle = minimal_bundle();
    bundle.top_products = vec![TopProductRow {
        currency: "IDR".into(),
        product_id: "p1".into(),
        sku: "KOPI".into(),
        name: "Kopi Susu".into(),
        total_qty: 150,
        total_minor: 1_500_000,
        cogs_minor: 1_000_000,
        gross_profit_minor: 500_000,
        gross_margin_percent: 33.3,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Toko", "hari ini");
    assert!(
        email.text_body.contains("1500000 IDR"),
        "plain text lost the rupiah amount: {}",
        email.text_body
    );
    assert!(
        email.html_body.contains("1500000 IDR"),
        "html lost the rupiah amount: {}",
        email.html_body
    );
    assert!(
        email.text_body.contains("500000 IDR"),
        "gross profit must use the same exponent: {}",
        email.text_body
    );
    assert!(
        !email.text_body.contains("15000.00"),
        "a zero-exponent currency must not be divided by 100: {}",
        email.text_body
    );
}

#[test]
fn category_breakdown_revenue_uses_the_row_currency_exponent() {
    let mut bundle = minimal_bundle();
    bundle.category_breakdown = vec![CategoryBreakdownRow {
        currency: "IDR".into(),
        category_id: Some("cat-1".into()),
        category_name: "Minuman".into(),
        total_minor: 2_000_000,
        sale_count: 40,
        percentage: 75.0,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Toko", "hari ini");
    assert!(
        email.text_body.contains("2000000 IDR"),
        "category revenue lost its exponent: {}",
        email.text_body
    );
    assert!(
        email.html_body.contains("2000000 IDR"),
        "category revenue lost its exponent in html: {}",
        email.html_body
    );
}

/// The other direction: a three-decimal currency must not be divided by 100.
#[test]
fn top_products_revenue_uses_a_three_decimal_currency_exponent() {
    let mut bundle = minimal_bundle();
    bundle.top_products = vec![TopProductRow {
        currency: "KWD".into(),
        product_id: "p1".into(),
        sku: "DATES".into(),
        name: "Dates".into(),
        total_qty: 3,
        total_minor: 1_500,
        cogs_minor: 900,
        gross_profit_minor: 600,
        gross_margin_percent: 40.0,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(
        email.text_body.contains("1.500 KWD"),
        "a three-decimal currency must render three decimals: {}",
        email.text_body
    );
}

// ── format_amount ────────────────────────────────────────────────────────────

#[test]
fn format_amount_with_currency() {
    let result = format_amount(35000, "USD");
    assert!(result.contains("USD"));
    assert!(result.contains("350.00"));
}

#[test]
fn format_amount_without_currency() {
    let result = format_amount(35000, "");
    assert!(!result.contains("USD"));
    assert!(result.contains("350.00"));
}

#[test]
fn format_amount_zero() {
    let result = format_amount(0, "USD");
    assert!(result.contains("0.00"));
}

#[test]
fn format_amount_negative() {
    let result = format_amount(-5000, "USD");
    assert!(result.contains("-50.00"));
}

#[test]
fn format_amount_large_value() {
    let result = format_amount(100_000_000, "USD");
    assert!(result.contains("1000000.00"));
    assert!(result.contains("USD"));
}

// ── html_escape edge cases ───────────────────────────────────────────────────

#[test]
fn html_escape_empty_string() {
    assert_eq!(html_escape(""), "");
}

#[test]
fn html_escape_no_special_chars() {
    assert_eq!(html_escape("hello world"), "hello world");
}

#[test]
fn html_escape_multiple_special_chars() {
    let input = "a&b<c>d\"e'f";
    let escaped = html_escape(input);
    assert!(escaped.contains("&amp;"));
    assert!(escaped.contains("&lt;"));
    assert!(escaped.contains("&gt;"));
    assert!(escaped.contains("&quot;"));
    // Note: single quotes are NOT escaped by the current implementation
}

#[test]
fn html_escape_unicode_passthrough() {
    let input = "Café ☕ 日本語";
    assert_eq!(html_escape(input), input);
}

// ── SmtpConfig serde roundtrip ───────────────────────────────────────────────

#[test]
fn smtp_config_serde_roundtrip() {
    let cfg = SmtpConfig {
        host: "smtp.gmail.com".into(),
        port: 465,
        username: Some("user@gmail.com".into()),
        password: Some("app-password".into()),
        from: "reports@mystore.com".into(),
        use_tls: true,
    };
    let json = serde_json::to_string(&cfg).unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.host, "smtp.gmail.com");
    assert_eq!(parsed.port, 465);
    assert_eq!(parsed.username, Some("user@gmail.com".into()));
    assert_eq!(parsed.password, Some("app-password".into()));
    assert_eq!(parsed.from, "reports@mystore.com");
    assert!(parsed.use_tls);
}

#[test]
fn smtp_config_serde_with_none_fields() {
    let cfg = SmtpConfig {
        host: "mail.test.com".into(),
        port: 25,
        username: None,
        password: None,
        from: "test@test.com".into(),
        use_tls: false,
    };
    let json = serde_json::to_string(&cfg).unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&json).unwrap();
    assert!(parsed.username.is_none());
    assert!(parsed.password.is_none());
}

#[test]
fn smtp_config_debug_and_clone() {
    let cfg = SmtpConfig::default();
    let cloned = cfg.clone();
    assert_eq!(cloned.host, cfg.host);

    let debug = format!("{cfg:?}");
    assert!(debug.contains("SmtpConfig"));
}

// ── SmtpConfig validation edge cases ─────────────────────────────────────────

#[test]
fn smtp_config_whitespace_only_host_fails() {
    let cfg = SmtpConfig {
        host: "   ".into(),
        ..SmtpConfig::default()
    };
    assert!(cfg.validate().is_err());
}

#[test]
fn smtp_config_whitespace_only_from_fails() {
    let cfg = SmtpConfig {
        host: "smtp.test.com".into(),
        from: "   ".into(),
        ..SmtpConfig::default()
    };
    assert!(cfg.validate().is_err());
}

#[test]
fn smtp_config_from_without_dot_fails() {
    let cfg = SmtpConfig {
        host: "smtp.test.com".into(),
        from: "user@localhost".into(),
        ..SmtpConfig::default()
    };
    let err = cfg.validate().unwrap_err();
    assert!(format!("{err}").contains("valid email"));
}

#[test]
fn smtp_config_from_without_at_sign_fails() {
    // Mutation survivor: the dot half of the from-address check was
    // pinned (user@localhost above) but the '@' half was not — dropping
    // it let a bare domain through validate(), so the save door stored
    // a from-address lettre can only refuse at send time.
    let cfg = SmtpConfig {
        host: "smtp.test.com".into(),
        from: "reports.store.com".into(),
        ..SmtpConfig::default()
    };
    match cfg.validate().unwrap_err() {
        ExportError::Validation { field, .. } => assert_eq!(field, "smtp_from"),
        other => panic!("expected Validation error, got {other:?}"),
    }
}

#[test]
fn smtp_config_port_max_valid() {
    let cfg = SmtpConfig {
        host: "smtp.test.com".into(),
        port: 65535,
        from: "test@test.com".into(),
        ..SmtpConfig::default()
    };
    assert!(cfg.validate().is_ok());
}

#[test]
fn smtp_config_port_one_valid() {
    let cfg = SmtpConfig {
        host: "smtp.test.com".into(),
        port: 1,
        from: "test@test.com".into(),
        ..SmtpConfig::default()
    };
    assert!(cfg.validate().is_ok());
}

// ── validate()/build_smtp_transport parity ───────────────────────────────────
// `validate()` is the cloud save door (pre-merge) and the cloud sender's
// first check; `build_smtp_transport` is the shared choke point every
// sender reaches. A config validate() accepts but the builder refuses is
// stored successfully and then fails at send time naming nothing. The
// rules below mirror the builder for every field that is complete at
// validate() time. Credentials are the exception: validate() also runs
// on the pre-merge blob, where a masked password is legitimately absent
// (keep-on-blank), so a half pair must pass here and is refused by the
// builder on the merged config at send time.

fn parity_smtp() -> SmtpConfig {
    SmtpConfig {
        host: "smtp.example.com".into(),
        port: 587,
        username: Some("user".into()),
        password: Some("secret".into()),
        from: "reports@store.com".into(),
        use_tls: true,
    }
}

fn validation_field(cfg: &SmtpConfig) -> &'static str {
    match cfg.validate().unwrap_err() {
        ExportError::Validation { field, .. } => field,
        other => panic!("expected Validation error, got {other:?}"),
    }
}

#[test]
fn smtp_validate_refuses_host_the_transport_builder_refuses() {
    for host in [
        "smtp example.com",
        "smtp\texample.com",
        "smtp\r\nexample.com",
        // Credential-in-URL / scheme shapes: no hostname contains '@' or
        // '/', and the plaintext builder would try to resolve them as-is.
        "user:secret@smtp.example.com",
        "smtp://smtp.example.com",
    ] {
        let cfg = SmtpConfig {
            host: host.into(),
            ..parity_smtp()
        };
        assert_eq!(validation_field(&cfg), "smtp_host", "host {host:?}");
    }
    // Surrounding padding is the copy-paste case both doors trim.
    let cfg = SmtpConfig {
        host: "  smtp.example.com  ".into(),
        ..parity_smtp()
    };
    assert!(cfg.validate().is_ok());
}

#[test]
fn smtp_validate_refuses_control_characters_in_from() {
    for from in [
        "reports@store.com\r\nBcc: other@example.com",
        "reports@store.com\nBcc: other@example.com",
        "reports\u{0}@store.com",
    ] {
        let cfg = SmtpConfig {
            from: from.into(),
            ..parity_smtp()
        };
        assert_eq!(validation_field(&cfg), "smtp_from", "from {from:?}");
    }
    // A display-name mailbox is sendable through lettre and stays valid.
    let cfg = SmtpConfig {
        from: "Store Reports <reports@store.com>".into(),
        ..parity_smtp()
    };
    assert!(cfg.validate().is_ok());
}

#[test]
fn smtp_validate_refuses_plaintext_with_both_credentials() {
    // COR-34 at the save door: both halves supplied, no TLS, not the
    // implicit-TLS port — the merged config can never send, so storing
    // it only moves the refusal to send time.
    let cfg = SmtpConfig {
        port: 25,
        use_tls: false,
        ..parity_smtp()
    };
    assert_eq!(validation_field(&cfg), "smtp_credentials");
    // Unauthenticated plaintext relay and implicit-TLS port stay valid.
    let cfg = SmtpConfig {
        port: 25,
        username: None,
        password: None,
        use_tls: false,
        ..parity_smtp()
    };
    assert!(cfg.validate().is_ok());
    let cfg = SmtpConfig {
        port: 465,
        use_tls: false,
        ..parity_smtp()
    };
    assert!(cfg.validate().is_ok());
    // Half a pair passes validate() (pre-merge masked field); the
    // transport builder refuses it on the merged config at send time.
    let cfg = SmtpConfig {
        password: None,
        ..parity_smtp()
    };
    assert!(cfg.validate().is_ok());
}

// ── ReportEmail struct ───────────────────────────────────────────────────────

#[test]
fn report_email_debug_and_clone() {
    let email = ReportEmail {
        subject: "Test".into(),
        html_body: "<p>Hi</p>".into(),
        text_body: "Hi".into(),
    };
    let cloned = email.clone();
    assert_eq!(cloned.subject, "Test");

    let debug = format!("{email:?}");
    assert!(debug.contains("ReportEmail"));
}

// ── Low Stock Alerts section ─────────────────────────────────────────────────

#[test]
fn report_email_low_stock_alerts_html() {
    let mut bundle = minimal_bundle();
    bundle.low_stock_alerts = vec![LowStockAlert {
        product_id: "p1".into(),
        sku: "WIDGET".into(),
        name: "Widget".into(),
        current_qty: 2,
        threshold: 10,
        currency: "USD".into(),
        price_minor: 1000,
        cost_minor: 500,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.html_body.contains("Low Stock Alerts"));
    assert!(email.html_body.contains("WIDGET"));
    assert!(email.html_body.contains("Widget"));
    assert!(email.html_body.contains('2')); // current_qty
    assert!(email.html_body.contains("10")); // threshold
}

#[test]
fn report_email_low_stock_alerts_text() {
    let mut bundle = minimal_bundle();
    bundle.low_stock_alerts = vec![LowStockAlert {
        product_id: "p1".into(),
        sku: "WIDGET".into(),
        name: "Widget".into(),
        current_qty: 2,
        threshold: 10,
        currency: "USD".into(),
        price_minor: 1000,
        cost_minor: 500,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.text_body.contains("LOW STOCK ALERTS"));
    assert!(email.text_body.contains("WIDGET"));
    assert!(email.text_body.contains("2 in stock"));
    assert!(email.text_body.contains("threshold: 10"));
}

// ── Active Stock Alerts section ──────────────────────────────────────────────
//
// The low_stock_alerts checkbox governs two bundle sections (see
// filter_analytics_bundle in email_sender.rs): low_stock_alerts and
// active_stock_alerts. The builder must render both, or a checked section
// silently never reaches the recipient.

fn active_alert_bundle() -> AnalyticsBundle {
    let mut bundle = minimal_bundle();
    bundle.active_stock_alerts = vec![StockAlertEvent {
        id: "alert-1".into(),
        threshold_id: "thr-1".into(),
        product_id: "p1".into(),
        location_id: "loc-1".into(),
        current_qty: 3,
        threshold: 7,
        status: "acknowledged".into(),
        triggered_at: "2026-12-29T08:30:00Z".into(),
        acknowledged_at: Some("2026-12-29T09:00:00Z".into()),
        resolved_at: None,
        acknowledged_by: Some("u1".into()),
        product_sku: "GADGET-9".into(),
        product_name: "Gadget <Nine>".into(),
    }];
    bundle
}

#[test]
fn report_email_active_stock_alerts_html() {
    let email = ReportEmailBuilder::build(&active_alert_bundle(), "Store", "today");
    assert!(email.html_body.contains("Active Stock Alerts"));
    assert!(email.html_body.contains("GADGET-9"));
    // User-controlled name is escaped, never raw markup.
    assert!(email.html_body.contains("Gadget &lt;Nine&gt;"));
    assert!(!email.html_body.contains("Gadget <Nine>"));
    assert!(email.html_body.contains("acknowledged"));
    assert!(email.html_body.contains("2026-12-29T08:30:00Z"));
}

#[test]
fn report_email_active_stock_alerts_text() {
    let email = ReportEmailBuilder::build(&active_alert_bundle(), "Store", "today");
    assert!(email.text_body.contains("ACTIVE STOCK ALERTS"));
    assert!(email.text_body.contains("GADGET-9"));
    assert!(email.text_body.contains("Gadget <Nine>"));
    assert!(email.text_body.contains("acknowledged"));
    assert!(email.text_body.contains("3 in stock"));
    assert!(email.text_body.contains("threshold: 7"));
    assert!(email.text_body.contains("2026-12-29T08:30:00Z"));
}

#[test]
fn report_email_empty_active_stock_no_section() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(!email.html_body.contains("Active Stock"));
    assert!(!email.text_body.contains("ACTIVE STOCK"));
}

#[test]
fn report_email_empty_low_stock_no_section() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(!email.html_body.contains("Low Stock"));
    assert!(!email.text_body.contains("LOW STOCK"));
}

// ── Hourly Heatmap section ───────────────────────────────────────────────────

#[test]
fn report_email_hourly_heatmap_html() {
    let mut bundle = minimal_bundle();
    bundle.hourly_heatmap = vec![
        HourlyHeatmapRow {
            currency: "USD".into(),
            day_of_week: 1,
            hour: 9,
            total_minor: 5000,
            sale_count: 10,
        },
        HourlyHeatmapRow {
            currency: "USD".into(),
            day_of_week: 1,
            hour: 12,
            total_minor: 8000,
            sale_count: 15,
        },
    ];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.html_body.contains("Hourly Activity"));
    assert!(email.html_body.contains("Peak hour"));
    assert!(email.html_body.contains("15 sales")); // peak
}

#[test]
fn report_email_hourly_heatmap_text() {
    let mut bundle = minimal_bundle();
    bundle.hourly_heatmap = vec![
        HourlyHeatmapRow {
            currency: "USD".into(),
            day_of_week: 1,
            hour: 9,
            total_minor: 5000,
            sale_count: 10,
        },
        HourlyHeatmapRow {
            currency: "USD".into(),
            day_of_week: 1,
            hour: 12,
            total_minor: 8000,
            sale_count: 15,
        },
    ];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.text_body.contains("HOURLY ACTIVITY"));
    assert!(email.text_body.contains("Peak"));
    assert!(email.text_body.contains("15 sales"));
}

#[test]
fn report_email_hourly_peak_aggregates_currency_rows_in_one_cell() {
    // REP-06: hourly_heatmap carries one row per (day, hour, currency),
    // so the peak cell is the SUM of its currency rows. Picking the
    // largest single row reports day 1 hour 12 (15 USD sales) here,
    // while day 1 hour 9 actually sold 10 + 8 = 18 across currencies.
    let mut bundle = minimal_bundle();
    bundle.hourly_heatmap = vec![
        HourlyHeatmapRow {
            currency: "USD".into(),
            day_of_week: 1,
            hour: 9,
            total_minor: 5000,
            sale_count: 10,
        },
        HourlyHeatmapRow {
            currency: "IDR".into(),
            day_of_week: 1,
            hour: 9,
            total_minor: 900_000,
            sale_count: 8,
        },
        HourlyHeatmapRow {
            currency: "USD".into(),
            day_of_week: 1,
            hour: 12,
            total_minor: 8000,
            sale_count: 15,
        },
    ];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(
        email.html_body.contains("Day 1 at 09:00"),
        "html peak must be the aggregated cell:\n{}",
        email.html_body
    );
    assert!(email.html_body.contains("18 sales"));
    assert!(
        email.text_body.contains("Day 1 at 09:00"),
        "text peak must be the aggregated cell:\n{}",
        email.text_body
    );
    assert!(email.text_body.contains("18 sales"));

    // A tie between cells resolves to the earliest day/hour whatever
    // order the rows arrive in, so reordering the query cannot move
    // the reported peak.
    bundle.hourly_heatmap.reverse();
    bundle.hourly_heatmap.push(HourlyHeatmapRow {
        currency: "USD".into(),
        day_of_week: 2,
        hour: 9,
        total_minor: 8000,
        sale_count: 18,
    });
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.html_body.contains("Day 1 at 09:00"));
    assert!(email.text_body.contains("Day 1 at 09:00"));
}

// ── Category Breakdown section ───────────────────────────────────────────────

#[test]
fn report_email_category_breakdown_html() {
    let mut bundle = minimal_bundle();
    bundle.category_breakdown = vec![CategoryBreakdownRow {
        currency: "USD".into(),
        category_id: Some("cat-1".into()),
        category_name: "Drinks".into(),
        total_minor: 10000,
        sale_count: 20,
        percentage: 60.0,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.html_body.contains("Category Breakdown"));
    assert!(email.html_body.contains("Drinks"));
    assert!(email.html_body.contains("60.0%"));
}

#[test]
fn report_email_category_breakdown_text() {
    let mut bundle = minimal_bundle();
    bundle.category_breakdown = vec![CategoryBreakdownRow {
        currency: "USD".into(),
        category_id: Some("cat-1".into()),
        category_name: "Drinks".into(),
        total_minor: 10000,
        sale_count: 20,
        percentage: 60.0,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.text_body.contains("CATEGORY BREAKDOWN"));
    assert!(email.text_body.contains("Drinks"));
    assert!(email.text_body.contains("60.0%"));
}

// ── Empty sections ───────────────────────────────────────────────────────────

#[test]
fn report_email_empty_daily_revenue_no_section() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(!email.html_body.contains("Daily Revenue"));
    assert!(!email.text_body.contains("DAILY REVENUE"));
}

#[test]
fn report_email_empty_top_products_no_section() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(!email.html_body.contains("Top Products"));
    assert!(!email.text_body.contains("TOP PRODUCTS"));
}

#[test]
fn report_email_empty_category_no_section() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(!email.html_body.contains("Category Breakdown"));
    assert!(!email.text_body.contains("CATEGORY BREAKDOWN"));
}

#[test]
fn report_email_empty_hourly_no_section() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(!email.html_body.contains("Hourly Activity"));
    assert!(!email.text_body.contains("HOURLY ACTIVITY"));
}

// ── HTML structure ───────────────────────────────────────────────────────────

#[test]
fn report_email_html_is_valid_document() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.html_body.starts_with("<!DOCTYPE html>"));
    assert!(email.html_body.contains("<html"));
    assert!(email.html_body.contains("</html>"));
    assert!(email.html_body.contains("<head>"));
    assert!(email.html_body.contains("<body"));
    assert!(email.html_body.contains("</body>"));
}

#[test]
fn report_email_html_escapes_store_name() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "<script>alert(1)</script>", "today");
    assert!(email.html_body.contains("&lt;script&gt;"));
    assert!(!email.html_body.contains("<script>"));
}

// ── Unicode in data ──────────────────────────────────────────────────────────

#[test]
fn report_email_unicode_category_name() {
    let mut bundle = minimal_bundle();
    bundle.category_breakdown = vec![CategoryBreakdownRow {
        currency: "USD".into(),
        category_id: Some("cat-1".into()),
        category_name: "Minuman ☕".into(),
        total_minor: 5000,
        sale_count: 10,
        percentage: 100.0,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Toko", "hari ini");
    assert!(email.html_body.contains("Minuman ☕"));
    assert!(email.text_body.contains("Minuman ☕"));
}

#[test]
fn report_email_unicode_store_name() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Toko Kopi ☕", "2026-08-31");
    assert!(email.subject.contains("Toko Kopi ☕"));
    assert!(email.html_body.contains("Toko Kopi ☕"));
    assert!(email.text_body.contains("Toko Kopi ☕"));
}

// ── Version in footer ────────────────────────────────────────────────────────

#[test]
fn report_email_html_contains_version_footer() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.html_body.contains("Generated by kasir.mu v"));
}

#[test]
fn report_email_text_contains_version_footer() {
    let bundle = minimal_bundle();
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.text_body.contains("Generated by kasir.mu v"));
}

// ── Multiple daily revenue rows ──────────────────────────────────────────────

#[test]
fn report_email_multiple_daily_revenue_rows() {
    let mut bundle = minimal_bundle();
    bundle.daily_revenue = vec![
        DailyRevenueRow {
            date: "2026-08-29".into(),
            total_minor: 50000,
            currency: "USD".into(),
            sale_count: 10,
            cogs_minor: 30000,
            gross_profit_minor: 20000,
            gross_margin_percent: 40.0,
            refund_minor: 0,
            net_revenue_minor: 0,
        },
        DailyRevenueRow {
            date: "2026-08-30".into(),
            total_minor: 75000,
            currency: "USD".into(),
            sale_count: 15,
            cogs_minor: 45000,
            gross_profit_minor: 30000,
            gross_margin_percent: 40.0,
            refund_minor: 0,
            net_revenue_minor: 0,
        },
    ];
    let email = ReportEmailBuilder::build(&bundle, "Store", "Aug 29-30");
    assert!(email.html_body.contains("2026-08-29"));
    assert!(email.html_body.contains("2026-08-30"));
    assert!(email.text_body.contains("2026-08-29"));
    assert!(email.text_body.contains("2026-08-30"));
}

// ── Multiple top products ────────────────────────────────────────────────────

#[test]
fn report_email_multiple_top_products() {
    let mut bundle = minimal_bundle();
    bundle.top_products = vec![
        TopProductRow {
            currency: "USD".into(),
            product_id: "p1".into(),
            sku: "COFFEE".into(),
            name: "Coffee".into(),
            total_qty: 50,
            total_minor: 175000,
            cogs_minor: 100000,
            gross_profit_minor: 75000,
            gross_margin_percent: 42.9,
        },
        TopProductRow {
            currency: "USD".into(),
            product_id: "p2".into(),
            sku: "BAGEL".into(),
            name: "Bagel".into(),
            total_qty: 30,
            total_minor: 135000,
            cogs_minor: 90000,
            gross_profit_minor: 45000,
            gross_margin_percent: 33.3,
        },
    ];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(email.html_body.contains("COFFEE"));
    assert!(email.html_body.contains("BAGEL"));
    assert!(email.text_body.contains("COFFEE"));
    assert!(email.text_body.contains("BAGEL"));
}

// ── At-rest sealing (moved from the inline store_tests) ─────────────

#[test]
fn smtp_password_encrypted_at_rest() {
    let s = FakeSettings::default();

    let cfg = SmtpConfig {
        host: "smtp.test.com".into(),
        port: 587,
        username: Some("user".into()),
        password: Some("my-secret-password".into()),
        from: "test@test.com".into(),
        use_tls: true,
    };
    save_smtp_config(&s, &cfg).unwrap();

    // Read the raw JSON from settings — password should be encrypted
    let raw = s.get_setting(SMTP_CONFIG_SETTINGS_KEY).unwrap().unwrap();
    assert!(
        !raw.contains("my-secret-password"),
        "password should be encrypted at rest, got: {raw}"
    );

    // But get_smtp_config should decrypt transparently
    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(loaded.password, Some("my-secret-password".into()));
}

#[test]
fn smtp_legacy_plaintext_password_still_readable() {
    let s = FakeSettings::default();

    // Simulate legacy plaintext storage by writing directly
    let legacy_json = r#"{"host":"old.smtp.com","port":25,"username":null,"password":"legacy-pass","from":"old@old.com","use_tls":false}"#;
    s.set_setting(SMTP_CONFIG_SETTINGS_KEY, legacy_json)
        .unwrap();

    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(
        loaded.password,
        Some("legacy-pass".into()),
        "legacy plaintext passwords should be readable"
    );
}

#[test]
fn smtp_null_password_unchanged() {
    let s = FakeSettings::default();

    let cfg = SmtpConfig {
        host: "smtp.test.com".into(),
        port: 587,
        username: None,
        password: None,
        from: "test@test.com".into(),
        use_tls: false,
    };
    save_smtp_config(&s, &cfg).unwrap();

    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert!(loaded.password.is_none());
}

/// A stored optional field with the wrong JSON type (the generic settings
/// setter stores blobs verbatim, so this row is reachable) must not be
/// carried into the merged blob: carrying it persists a config that no
/// longer deserializes, and every later read fails. The valid secret in
/// the same blob is still recoverable and must still be preserved.
#[test]
fn merge_drops_stored_optional_values_with_the_wrong_json_type() {
    let stored = r#"{"host":"smtp.old.com","port":587,"username":12345,"password":"stored-secret","from":"reports@mystore.com","use_tls":true}"#;
    let merged = merge_smtp_password_json(
        r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"changed@mystore.com","use_tls":false}"#,
        Some(stored),
    )
    .unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&merged)
        .unwrap_or_else(|e| panic!("merged blob must stay readable: {e}: {merged}"));
    assert!(
        parsed.username.is_none(),
        "a non-string stored username preserves nothing: {merged}"
    );
    assert_eq!(
        parsed.password.as_deref(),
        Some("stored-secret"),
        "the recoverable secret in the same blob must survive"
    );

    // Same shape on the secret itself: a non-string stored password is
    // not a secret worth carrying, and must not corrupt the blob either.
    let stored = r#"{"host":"smtp.old.com","port":587,"username":"relay-account","password":true,"from":"reports@mystore.com","use_tls":true}"#;
    let merged = merge_smtp_password_json(
        r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"changed@mystore.com","use_tls":false}"#,
        Some(stored),
    )
    .unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&merged)
        .unwrap_or_else(|e| panic!("merged blob must stay readable: {e}: {merged}"));
    assert!(parsed.password.is_none(), "got: {merged}");
    assert_eq!(parsed.username.as_deref(), Some("relay-account"));
}

// ── Error paths: fail loud, never echo the secret ────────────────────

/// A stored blob that no longer deserializes must error, and the error
/// must not echo the blob — it carries the (possibly cleartext, legacy)
/// password, and errors travel to logs and UI surfaces.
#[test]
fn get_smtp_config_corrupt_blob_errors_without_echoing_the_secret() {
    let s = FakeSettings::default();
    s.set_setting(
        SMTP_CONFIG_SETTINGS_KEY,
        r#"{"host":"smtp.old.com","port":"not-a-port","username":"ops","password":"cleartext-secret","from":"a@b.com","use_tls":true}"#,
    )
    .unwrap();
    let err = get_smtp_config(&s).unwrap_err();
    assert!(
        !err.to_string().contains("cleartext-secret"),
        "error must not echo the stored secret: {err}"
    );
}

/// Tampered ciphertext fails closed (F-029): the read errors instead of
/// handing back ciphertext or cleartext, and the error names neither.
#[test]
fn get_smtp_config_tampered_ciphertext_fails_closed() {
    let s = FakeSettings::default();
    save_smtp_config(
        &s,
        &SmtpConfig {
            host: "smtp.test.com".into(),
            from: "t@t.com".into(),
            password: Some("tamper-target-secret".into()),
            ..SmtpConfig::default()
        },
    )
    .unwrap();
    let raw = s.get_setting(SMTP_CONFIG_SETTINGS_KEY).unwrap().unwrap();
    let mut blob: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let sealed = blob["password"].as_str().unwrap().to_string();
    // Flip one interior base64 character to a different valid character:
    // same format, failed authentication.
    let mut chars: Vec<char> = sealed.chars().collect();
    let mid = chars.len() / 2;
    chars[mid] = if chars[mid] == 'A' { 'B' } else { 'A' };
    blob["password"] = serde_json::Value::String(chars.into_iter().collect());
    s.set_setting(SMTP_CONFIG_SETTINGS_KEY, &blob.to_string())
        .unwrap();

    let err = get_smtp_config(&s).unwrap_err();
    assert!(
        !err.to_string().contains("tamper-target-secret"),
        "error must not echo the secret: {err}"
    );
}

/// The merge refuses an incoming blob it cannot parse, while a stored
/// value it cannot parse (or that is not an object at all, or holds only
/// empty strings) simply preserves nothing.
#[test]
fn merge_unparseable_incoming_errors_unparseable_stored_preserves_nothing() {
    assert!(merge_smtp_password_json("not json", None).is_err());
    assert!(merge_smtp_password_json(r#"{"host":1}"#, None).is_err());

    let incoming = r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"a@b.com","use_tls":true}"#;
    for stored in ["not json", "[1,2,3]", r#"{"username":"","password":""}"#] {
        let merged = merge_smtp_password_json(incoming, Some(stored)).unwrap();
        let parsed: SmtpConfig = serde_json::from_str(&merged).unwrap();
        assert!(parsed.username.is_none(), "stored {stored}: {merged}");
        assert!(parsed.password.is_none(), "stored {stored}: {merged}");
    }
}

/// A settings store that fails: every entry point propagates the error
/// instead of reporting "not configured" / "saved" — the silent-success
/// shape. A failed read on save must also not reach the write.
#[test]
fn settings_store_errors_propagate_from_every_smtp_entry_point() {
    struct FailingSettings {
        fail_get: bool,
        fail_set: bool,
        writes: std::cell::Cell<usize>,
    }
    impl SettingsStore for FailingSettings {
        type Error = ExportError;
        fn get_setting(&self, _key: &str) -> Result<Option<String>, ExportError> {
            if self.fail_get {
                Err(ExportError::Internal("store read failed".into()))
            } else {
                Ok(None)
            }
        }
        fn set_setting(&self, _key: &str, _value: &str) -> Result<(), ExportError> {
            self.writes.set(self.writes.get() + 1);
            if self.fail_set {
                Err(ExportError::Internal("store write failed".into()))
            } else {
                Ok(())
            }
        }
        fn delete_settings_with_prefix_except(
            &self,
            _prefix: &str,
            _keep_prefix: &str,
        ) -> Result<usize, ExportError> {
            Ok(0)
        }
    }

    let blob = r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"a@b.com","use_tls":true}"#;
    let read_fails = FailingSettings {
        fail_get: true,
        fail_set: false,
        writes: std::cell::Cell::new(0),
    };
    assert!(get_smtp_config(&read_fails).is_err());
    assert!(smtp_password_configured(&read_fails).is_err());
    assert!(merged_smtp_password_json(&read_fails, blob).is_err());
    assert!(save_smtp_config_json(&read_fails, blob).is_err());
    assert_eq!(
        read_fails.writes.get(),
        0,
        "a save whose read failed must not write"
    );

    let write_fails = FailingSettings {
        fail_get: false,
        fail_set: true,
        writes: std::cell::Cell::new(0),
    };
    assert!(save_smtp_config_json(&write_fails, blob).is_err());
}

/// The configured-boolean reads the raw blob: an ill-typed, empty, or
/// absent stored password is "not configured", never an error and never
/// a leak of the value.
#[test]
fn smtp_password_configured_false_for_ill_typed_or_empty_stored_password() {
    let s = FakeSettings::default();
    for blob in [
        r#"{"password":12345}"#,
        r#"{"password":""}"#,
        r#"{"password":"   "}"#,
        r#"{"password":"\t\n"}"#,
        r#"{"password":null}"#,
        r#"{"host":"smtp.old.com"}"#,
        "not json",
    ] {
        s.set_setting(SMTP_CONFIG_SETTINGS_KEY, blob).unwrap();
        assert!(
            !smtp_password_configured(&s).unwrap(),
            "blob {blob} must read as not configured"
        );
    }
}

/// Twin of the blank-credential configured-boolean: a whitespace-only
/// stored username/password is no credential, so the keep-on-blank merge
/// must not carry it forward on a null save — carrying it poisons every
/// later save (the sender reads a blank username as absent but a blank
/// password as present, so the pair refuses as half-configured forever,
/// while `smtp_password_configured` already reports false). A padded
/// real value is still a credential and carries verbatim.
#[test]
fn merge_blank_stored_optional_fields_are_not_carried() {
    let stored = r#"{"host":"smtp.old.com","port":587,"username":"   ","password":"\t","from":"reports@mystore.com","use_tls":true}"#;
    let merged = merge_smtp_password_json(
        r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"changed@mystore.com","use_tls":false}"#,
        Some(stored),
    )
    .unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&merged).unwrap();
    assert!(
        parsed.username.is_none(),
        "a whitespace-only stored username must not be carried: {merged}"
    );
    assert!(
        parsed.password.is_none(),
        "a whitespace-only stored password must not be carried: {merged}"
    );

    // Counter-pin: padding around a real value is part of the stored
    // credential and carries exactly as stored.
    let padded = r#"{"host":"smtp.old.com","port":587,"username":" relay ","password":" secret ","from":"reports@mystore.com","use_tls":true}"#;
    let merged = merge_smtp_password_json(
        r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"changed@mystore.com","use_tls":false}"#,
        Some(padded),
    )
    .unwrap();
    let parsed: SmtpConfig = serde_json::from_str(&merged).unwrap();
    assert_eq!(parsed.username.as_deref(), Some(" relay "));
    assert_eq!(parsed.password.as_deref(), Some(" secret "));
}

/// A supplied whitespace-only optional field is the clear signal spelled
/// with spaces, exactly like the empty string: it must clear the stored
/// value, never replace it — and a blank supplied password must not be
/// encrypted into a ciphertext that then reads as configured.
#[test]
fn merge_supplied_blank_optional_fields_clear_not_encrypt() {
    let s = FakeSettings::default();
    save_smtp_config_json(
        &s,
        r#"{"host":"smtp.old.com","port":587,"username":"relay-account","password":"stored-secret","from":"reports@mystore.com","use_tls":true}"#,
    )
    .unwrap();
    assert!(smtp_password_configured(&s).unwrap());

    save_smtp_config_json(
        &s,
        r#"{"host":"smtp.old.com","port":587,"username":"  ","password":"   ","from":"reports@mystore.com","use_tls":true}"#,
    )
    .unwrap();
    let cleared = get_smtp_config(&s).unwrap().unwrap();
    assert!(
        cleared.username.is_none(),
        "a supplied blank username is a clear, not a credential"
    );
    assert!(
        cleared.password.is_none(),
        "a supplied blank password is a clear, not a credential"
    );
    assert!(
        !smtp_password_configured(&s).unwrap(),
        "a blank supplied password must not encrypt into a configured secret"
    );
    // The persisted blob itself must carry nulls, not the supplied
    // whitespace: the read doors above blank whitespace on the way
    // out, so asserting only through them cannot tell a cleared
    // field from a stored blank one (mutation-proven: narrowing the
    // merge clear to the empty string survived those assertions).
    let raw = s.get_setting(SMTP_CONFIG_SETTINGS_KEY).unwrap().unwrap();
    let stored: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert!(
        stored["username"].is_null(),
        "a supplied blank username must persist as null: {raw}"
    );
    assert!(
        stored["password"].is_null(),
        "a supplied blank password must persist as null: {raw}"
    );
}

/// The read door agrees with the configured-boolean: blank stored
/// credentials (legacy plaintext or ciphertext of blanks) read absent,
/// padded real values read verbatim.
#[test]
fn get_smtp_config_blank_credentials_read_absent_padded_preserved() {
    let s = FakeSettings::default();
    s.set_setting(
        SMTP_CONFIG_SETTINGS_KEY,
        r#"{"host":"smtp.old.com","port":587,"username":"   ","password":"  ","from":"a@b.com","use_tls":true}"#,
    )
    .unwrap();
    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert!(loaded.username.is_none(), "blank username reads absent");
    assert!(loaded.password.is_none(), "blank password reads absent");

    let sealed_blank = kasirmu_crypto::encrypt_smtp_at_rest("   ").unwrap();
    let blob = format!(
        r#"{{"host":"smtp.old.com","port":587,"username":"ops","password":"{sealed_blank}","from":"a@b.com","use_tls":true}}"#
    );
    s.set_setting(SMTP_CONFIG_SETTINGS_KEY, &blob).unwrap();
    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert!(
        loaded.password.is_none(),
        "ciphertext of a blank password still reads absent"
    );

    s.set_setting(
        SMTP_CONFIG_SETTINGS_KEY,
        r#"{"host":"smtp.old.com","port":587,"username":" ops ","password":" pass ","from":"a@b.com","use_tls":true}"#,
    )
    .unwrap();
    let loaded = get_smtp_config(&s).unwrap().unwrap();
    assert_eq!(loaded.username.as_deref(), Some(" ops "));
    assert_eq!(loaded.password.as_deref(), Some(" pass "));
}

/// The schedule UI offers weekly/monthly revenue checkboxes and the
/// filter keeps those sections, so the builder must render them: a
/// checked section that never reaches the email reads as "no revenue
/// that week/month" to the recipient.
#[test]
fn email_renders_weekly_and_monthly_revenue_sections() {
    use crate::rows::{MonthlyRevenueRow, WeeklyRevenueRow};

    let mut bundle = minimal_bundle();
    bundle.weekly_revenue = vec![WeeklyRevenueRow {
        week_start: "2026-12-21".into(),
        total_minor: 1_500_000,
        currency: "IDR".into(),
        sale_count: 42,
        cogs_minor: 0,
        gross_profit_minor: 0,
        gross_margin_percent: 0.0,
        refund_minor: 0,
        net_revenue_minor: 1_500_000,
    }];
    bundle.monthly_revenue = vec![MonthlyRevenueRow {
        month: "2026-12".into(),
        total_minor: 25_050,
        currency: "USD".into(),
        sale_count: 7,
        cogs_minor: 0,
        gross_profit_minor: 0,
        gross_margin_percent: 0.0,
        refund_minor: 0,
        net_revenue_minor: 25_050,
    }];

    let email = ReportEmailBuilder::build(&bundle, "Test", "2026-12-01 to 2026-12-28");
    for body in [&email.html_body, &email.text_body] {
        assert!(body.contains("2026-12-21"), "week_start missing: {body}");
        assert!(body.contains("2026-12"), "month missing: {body}");
        assert!(body.contains("42"), "weekly sale count missing: {body}");
    }
    assert!(email.html_body.contains("Weekly Revenue"));
    assert!(email.html_body.contains("Monthly Revenue"));
    assert!(email.text_body.contains("WEEKLY REVENUE"));
    assert!(email.text_body.contains("MONTHLY REVENUE"));
    // Amounts render per-row currency, like the daily section: IDR is
    // zero-exponent, USD carries cents.
    assert!(
        email.html_body.contains("1500000 IDR") || email.html_body.contains("1,500,000 IDR"),
        "weekly amount missing: {}",
        email.html_body
    );
    assert!(
        email.text_body.contains("250.50 USD"),
        "monthly amount missing: {}",
        email.text_body
    );
}

#[test]
fn report_email_html_escapes_hostile_currency_label() {
    // Currency columns are unconstrained TEXT and import/sync can carry
    // an unparseable value in (see the COR-14 note in kasirmu-core's
    // products module), so a row currency is user-controlled text like
    // a product name. Every other string cell in render_html goes
    // through html_escape; the amount cells must too, or the label
    // lands in the recipient's mailbox as live HTML (link/image
    // injection) while the header stamp claims all cells are escaped.
    let hostile = r#"<a href="https://evil.example">USD</a>"#;
    let mut bundle = minimal_bundle();
    bundle.daily_revenue = vec![DailyRevenueRow {
        date: "2026-12-31".into(),
        total_minor: 50_000,
        currency: hostile.into(),
        sale_count: 3,
        cogs_minor: 0,
        gross_profit_minor: 50_000,
        gross_margin_percent: 100.0,
        refund_minor: 0,
        net_revenue_minor: 50_000,
    }];
    bundle.top_products = vec![TopProductRow {
        currency: hostile.into(),
        product_id: "p1".into(),
        sku: "SKU-1".into(),
        name: "Kopi".into(),
        total_qty: 2,
        total_minor: 50_000,
        cogs_minor: 0,
        gross_profit_minor: 50_000,
        gross_margin_percent: 100.0,
    }];
    let email = ReportEmailBuilder::build(&bundle, "Store", "today");
    assert!(
        !email.html_body.contains(hostile),
        "hostile currency reached HTML unescaped: {}",
        email.html_body
    );
    assert!(
        email
            .html_body
            .contains("&lt;a href=&quot;https://evil.example&quot;&gt;USD&lt;/a&gt;"),
        "escaped currency label missing from HTML: {}",
        email.html_body
    );
    // The plain-text twin is not HTML: the label stays verbatim there.
    assert!(
        email.text_body.contains(hostile),
        "text body should carry the label verbatim: {}",
        email.text_body
    );
}
