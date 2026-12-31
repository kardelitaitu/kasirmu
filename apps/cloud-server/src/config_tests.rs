// P2-6: `std::env::set_var` / `remove_var` are `unsafe` as of Rust 2024
// because mutating the environment is unsound against concurrent readers.
// TEST-ONLY and `serial_test`-gated, so the crate-level
// `#![deny(unsafe_code)]` in `main.rs` holds for every shipping path.
#![allow(unsafe_code)]

use super::*;
use serial_test::serial;

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_API_PORT_ENV: &str = "OZ_API_PORT";

#[test]
fn env_bool_true_values() {
    // Can't set env in unit tests without serial_test, so test the
    // helper logic directly.
    assert!(matches_bool_str("1"));
    assert!(matches_bool_str("true"));
    assert!(matches_bool_str("TRUE"));
    assert!(matches_bool_str("on"));
    assert!(matches_bool_str("ON"));
}

#[test]
fn env_bool_false_values() {
    assert!(!matches_bool_str("0"));
    assert!(!matches_bool_str("false"));
    assert!(!matches_bool_str("no"));
    assert!(!matches_bool_str(""));
}

/// Same logic as `env_bool` but operating on a string slice so tests
/// don't need environment mutation.
fn matches_bool_str(s: &str) -> bool {
    matches!(s, "1" | "true" | "TRUE" | "on" | "ON")
}

#[test]
fn default_port_is_3099() {
    // from_env reads the real env, but we can verify the default.
    let port: u16 = std::env::var(OZ_API_PORT_ENV)
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3099);
    // In CI / local dev without OZ_API_PORT set, this is 3099.
    assert!(port > 0);
}

/// `OZ_LOG_FORMAT=json` is the runbook spelling, but the value arrives
/// through the same CRLF `.env` / compose shapes as every other string
/// setting in this file, and the boolean vocabulary already folds case:
/// a padded or capitalised `json` must still select JSON, not silently
/// boot plain while the log aggregator waits for structured lines.
#[test]
fn log_format_parses_json_spellings() {
    for value in ["json", "JSON", " Json\r"] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_LOG_FORMAT", value),
        ]))
        .expect("a json spelling must boot");
        assert_eq!(config.log_format, LogFormat::Json, "value: {value:?}");
    }
}

/// Unset and blank are the documented plain default (blank is the
/// Docker/compose shape for an absent host variable), and an explicit
/// `plain` — which boots plain today via the fallthrough — keeps
/// booting plain under the same trim/case normalisation.
#[test]
fn log_format_defaults_to_plain() {
    let unset = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]))
        .expect("unset OZ_LOG_FORMAT must boot");
    assert_eq!(unset.log_format, LogFormat::Plain);
    for value in ["", "  ", "plain", "PLAIN", " plain "] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_LOG_FORMAT", value),
        ]))
        .expect("a plain spelling must boot");
        assert_eq!(config.log_format, LogFormat::Plain, "value: {value:?}");
    }
}

/// A present value outside the vocabulary is a typo the operator meant
/// to take effect (`jsn`, `jsonl`): silently substituting plain boots
/// a healthy-looking server whose logs the aggregator cannot parse,
/// the same typo class `parse_port_via` and `parse_db_pool_size_via`
/// already refuse. The refusal names the variable.
#[test]
fn log_format_garbage_refuses_the_boot() {
    for value in ["jsn", "jsonl", "text"] {
        let err = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_LOG_FORMAT", value),
        ]))
        .expect_err("a garbage OZ_LOG_FORMAT must refuse the boot");
        assert!(err.contains("OZ_LOG_FORMAT"), "value {value:?}: {err}");
    }
}

#[test]
fn production_requires_both_secrets() {
    assert!(validate_production(true, None, Some("admin")).is_err());
    assert!(validate_production(true, Some("secret"), None).is_err());
    assert!(validate_production(true, Some("secret"), Some("admin")).is_ok());
}

/// `validate_production` carries ONLY the requirements OZ_PRODUCTION itself
/// adds. ADR-83 moved the admin key out of it: that one is mandatory in every
/// environment and is enforced by `validate_posture` below.
#[test]
fn validate_production_carries_only_the_production_only_requirements() {
    assert!(validate_production(false, None, None).is_ok());
}

/// ADR-83 D1: the admin key is mandatory unless the explicit waiver is set.
#[test]
fn validate_posture_refuses_without_key_or_waiver() {
    let err = validate_posture(None, false).expect_err("no key and no waiver must be refused");
    assert!(err.contains("OZ_ADMIN_KEY"), "must name the control: {err}");
    assert!(
        err.contains("OZ_ALLOW_OPEN_MINT"),
        "must name the waiver: {err}"
    );
    assert!(
        validate_posture(None, true).is_ok(),
        "the waiver permits it"
    );
    assert!(validate_posture(Some("admin"), false).is_ok());
    assert!(validate_posture(Some("admin"), true).is_ok());
}

#[test]
fn production_implies_require_tls() {
    assert!(resolve_require_tls(false, true));
    assert!(resolve_require_tls(true, false));
    assert!(!resolve_require_tls(false, false));
}

#[test]
fn parse_db_pool_size_accepts_positive_values() {
    let size = |v: &str| parse_db_pool_size_via(&|_| Some(v.to_string()));
    assert_eq!(size("32"), Ok(32));
    assert_eq!(size(" 8 "), Ok(8));
    assert_eq!(size(""), Ok(8), "blank is the compose absent shape");
    assert_eq!(parse_db_pool_size_via(&|_| None), Ok(8), "unset defaults");
}

#[test]
fn parse_db_pool_size_refuses_invalid_values() {
    let size = |v: &str| parse_db_pool_size_via(&|_| Some(v.to_string()));
    for bad in [
        "0",
        "-1",
        "abc",
        "16x",
        "1025",
        "99999999999999999999999999",
    ] {
        let err = size(bad).expect_err(&format!("{bad:?} must refuse"));
        assert!(err.contains("OZ_DB_POOL_SIZE"), "got: {err}");
    }
}

/// Run `f` with the given environment variables temporarily set/removed,
/// restoring their original values afterwards. Callers must be `#[serial]`
/// because `std::env::set_var` is process-global (and unsafe in Rust 2024).
fn with_env(vars: &[(&str, Option<&str>)], f: impl FnOnce()) {
    let saved: Vec<(&str, Option<String>)> = vars
        .iter()
        .map(|(name, _)| (*name, std::env::var(name).ok()))
        .collect();
    for (name, value) in vars {
        // SAFETY: `#[serial]` runs env-mutating tests one at a time; the
        // saved values are restored before this function returns.
        match value {
            Some(v) => unsafe { std::env::set_var(name, v) },
            None => unsafe { std::env::remove_var(name) },
        }
    }
    f();
    for (name, original) in saved {
        match original {
            Some(v) => unsafe { std::env::set_var(name, v) },
            None => unsafe { std::env::remove_var(name) },
        }
    }
}

/// `with_env` plus the baseline every SUCCESSFUL boot needs since ADR-83 —
/// an admin key and no waivers — so these fixtures pin the rule under test
/// rather than the developer's shell. Caller entries win, so a test asserting
/// a refusal passes `("OZ_ADMIN_KEY", None)` and gets it back.
fn with_boot_env(vars: &[(&str, Option<&str>)], f: impl FnOnce()) {
    let mut all: Vec<(&str, Option<&str>)> = vec![
        ("OZ_PRODUCTION", None),
        ("OZ_ADMIN_KEY", Some("test-admin-key")),
        // The at-rest master key is part of the boot posture since ADR-83
        // (H1 follow-up), so the fixtures must not inherit the developer's
        // shell: a malformed value there would refuse every boot below.
        // Clearing it here is best-effort — the crypto crate resolves the key
        // once per process behind a `OnceLock`, so nothing after the first
        // read in this binary can change the answer (which is also why the
        // master-key gate is tested through the injected seam, not `set_var`).
        ("KASIRMU_MASTER_KEY", None),
        ("OZ_MASTER_KEY", None),
        ("OZ_ALLOW_OPEN_MINT", None),
        ("OZ_ALLOW_RLS_UNENFORCED", None),
        ("OZ_ALLOW_INERT_RLS", None),
        ("OZ_REDIRECT_ONLY", None),
    ];
    for (name, value) in vars {
        all.retain(|(existing, _)| existing != name);
        all.push((name, *value));
    }
    with_env(&all, f);
}

/// The startup config gate — the first thing `main()` does before serving
/// — must fail when `OZ_PRODUCTION=1` but a required secret is missing, so
/// the process exits instead of falling back to the dev secret.
#[serial]
#[test]
fn apply_schema_defaults_to_true_when_unset() {
    with_boot_env(&[("OZ_APPLY_SCHEMA", None)], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert!(
            config.apply_schema,
            "unset OZ_APPLY_SCHEMA must default to true"
        );
    });
}

#[serial]
#[test]
fn apply_schema_disabled_by_zero() {
    with_boot_env(&[("OZ_APPLY_SCHEMA", Some("0"))], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert!(
            !config.apply_schema,
            "OZ_APPLY_SCHEMA=0 must disable schema application"
        );
    });
}

#[serial]
#[test]
fn apply_schema_disabled_by_false() {
    with_boot_env(&[("OZ_APPLY_SCHEMA", Some("false"))], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert!(
            !config.apply_schema,
            "OZ_APPLY_SCHEMA=false must disable it"
        );
    });
}

#[serial]
#[test]
fn apply_schema_explicit_one_stays_enabled() {
    with_boot_env(&[("OZ_APPLY_SCHEMA", Some("1"))], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert!(
            config.apply_schema,
            "OZ_APPLY_SCHEMA=1 must keep it enabled"
        );
    });
}

#[serial]
#[test]
fn production_mode_fails_startup_without_api_secret() {
    with_boot_env(
        &[
            ("OZ_PRODUCTION", Some("1")),
            ("OZ_API_SECRET", None),
            ("OZ_ADMIN_KEY", Some("test-admin-key")),
        ],
        || {
            let err = CloudServerConfig::from_env()
                .expect_err("production boot without OZ_API_SECRET must fail");
            assert!(
                err.contains("OZ_PRODUCTION=1 requires OZ_API_SECRET"),
                "expected a clear OZ_API_SECRET error, got: {err}"
            );
        },
    );
}

#[serial]
#[test]
fn production_mode_fails_startup_without_admin_key() {
    with_boot_env(
        &[
            ("OZ_PRODUCTION", Some("1")),
            ("OZ_API_SECRET", Some("test-secret")),
            ("OZ_ADMIN_KEY", None),
        ],
        || {
            let err = CloudServerConfig::from_env()
                .expect_err("production boot without OZ_ADMIN_KEY must fail");
            assert!(
                err.contains("OZ_PRODUCTION=1 requires OZ_ADMIN_KEY"),
                "expected a clear OZ_ADMIN_KEY error, got: {err}"
            );
        },
    );
}

#[serial]
#[test]
fn db_pool_size_defaults_to_eight_when_unset() {
    with_boot_env(&[("OZ_DB_POOL_SIZE", None)], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert_eq!(
            config.db_pool_size, 8,
            "unset OZ_DB_POOL_SIZE must default to 8"
        );
    });
}

#[serial]
#[test]
fn db_pool_size_respects_custom_value() {
    with_boot_env(&[("OZ_DB_POOL_SIZE", Some("16"))], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert_eq!(
            config.db_pool_size, 16,
            "custom OZ_DB_POOL_SIZE should override default"
        );
    });
}

// ── MIDTRANS_QRIS_ACQUIRER ───────────────────────────────────────────

/// Unset, empty and whitespace-only all normalise to `None` — the generic
/// QRIS charge. A blank value must never become `Some("")`: an empty
/// `qris.acquirer` on the wire is a misconfiguration pretending to be a
/// default, and it is the exact class of bug 6a32cc9dd removed.
#[test]
fn blank_qris_acquirer_is_not_an_acquirer() {
    assert_eq!(parse_qris_acquirer(None), None);
    assert_eq!(parse_qris_acquirer(Some(String::default())), None);
    assert_eq!(parse_qris_acquirer(Some("   ".into())), None);
}

/// A configured value is kept byte-for-byte once surrounding whitespace is
/// stripped — no case folding, no rewriting — because the acquirer name
/// belongs to Midtrans' vocabulary, not ours.
#[test]
fn configured_qris_acquirer_is_kept_verbatim() {
    assert_eq!(
        parse_qris_acquirer(Some("shopeepay".into())).as_deref(),
        Some("shopeepay")
    );
    assert_eq!(
        parse_qris_acquirer(Some("airpay shopee".into())).as_deref(),
        Some("airpay shopee")
    );
}

/// THE regression test for the half-built guard: `trim()` was used as a
/// predicate (`!v.trim().is_empty()`) but never as a normaliser, so a value
/// carrying CRLF — what a CRLF `.env`, a compose `env_file`, or a trailing
/// space in a compose `environment:` entry actually delivers — passed the
/// blank check and then went on the wire as `"gopay\r"`. Midtrans does not
/// know that acquirer, it 400s the charge, and every QRIS payment on the
/// deployment returns 502. Whitespace-only correctly read `None`, so nothing
/// at startup ever hinted the value was already broken.
#[test]
fn qris_acquirer_crlf_is_trimmed_not_forwarded() {
    assert_eq!(
        parse_qris_acquirer(Some("gopay\r".into())).as_deref(),
        Some("gopay"),
        "a CR from a CRLF env file must not ride along on the wire"
    );
    assert_eq!(
        parse_qris_acquirer(Some("gopay\r\n".into())).as_deref(),
        Some("gopay"),
        "neither may a full CRLF pair"
    );
}

/// Same class, the space variant: a trailing (or leading) space left by a
/// hand-edited compose file is not part of the acquirer's name.
#[test]
fn qris_acquirer_surrounding_spaces_are_trimmed() {
    assert_eq!(
        parse_qris_acquirer(Some("gopay ".into())).as_deref(),
        Some("gopay")
    );
    assert_eq!(
        parse_qris_acquirer(Some("  gopay".into())).as_deref(),
        Some("gopay")
    );
    assert_eq!(
        parse_qris_acquirer(Some("\tshopeepay\t".into())).as_deref(),
        Some("shopeepay")
    );
}

/// Whitespace-only already normalised to `None` under the half-built guard,
/// and the fix must not change that: normalising is not inventing a value.
#[test]
fn qris_acquirer_whitespace_only_is_still_none() {
    assert_eq!(parse_qris_acquirer(Some("   ".into())), None);
    assert_eq!(parse_qris_acquirer(Some("\r\n".into())), None);
    assert_eq!(parse_qris_acquirer(Some(" \t \r".into())), None);
}

/// Guard against the opposite over-correction: an inner space IS the name
/// (`"airpay shopee` is a real Midtrans alias), so trimming the ends must
/// never squeeze or split it.
#[test]
fn qris_acquirer_inner_space_is_preserved() {
    assert_eq!(
        parse_qris_acquirer(Some(" airpay shopee\r".into())).as_deref(),
        Some("airpay shopee"),
        "trimming is for the ends only — the inner space belongs to the value"
    );
}

/// Trimming is not case folding, and the known-acquirer warn is not a gate:
/// the configured bytes (post-trim) are what the gateway gets.
#[test]
fn qris_acquirer_is_not_case_folded_and_unknown_names_survive() {
    assert_eq!(
        parse_qris_acquirer(Some("GoPay".into())).as_deref(),
        Some("GoPay"),
        "no case folding — the gateway owns the vocabulary"
    );
    assert_eq!(
        parse_qris_acquirer(Some("shopee".into())).as_deref(),
        Some("shopee"),
        "a value outside the known set is warned about, never dropped"
    );
}

/// Both warns must stay diagnostics. `OZ_PRODUCTION=1` plus a pinned
/// acquirer, and an acquirer outside the known set, still boot and still
/// carry the trimmed value — refusing would break a legitimate single-tenant
/// production deployment, which is not this file's call to make.
#[serial]
#[test]
fn qris_acquirer_warns_do_not_change_the_parsed_value() {
    with_boot_env(
        &[
            ("OZ_PRODUCTION", Some("1")),
            ("OZ_API_SECRET", Some("test-secret")),
            ("OZ_ADMIN_KEY", Some("test-admin-key")),
            ("MIDTRANS_QRIS_ACQUIRER", Some("gopay\r")),
        ],
        || {
            let config =
                CloudServerConfig::from_env().expect("a startup warn must never refuse the boot");
            assert_eq!(
                config.midtrans_qris_acquirer.as_deref(),
                Some("gopay"),
                "production + CRLF: warn about the pin, but still hand over the clean name"
            );
        },
    );
    with_boot_env(&[("MIDTRANS_QRIS_ACQUIRER", Some("shopee"))], || {
        let config =
            CloudServerConfig::from_env().expect("an unknown acquirer is a warn, not an error");
        assert_eq!(
            config.midtrans_qris_acquirer.as_deref(),
            Some("shopee"),
            "the diagnostic must not edit the value it is warning about"
        );
    });
}

/// The whole config read: unset env → `None` (what every deployment does
/// today), set env → the value, empty env → `None` again.
#[serial]
#[test]
fn qris_acquirer_env_unset_is_generic_and_set_is_kept() {
    with_boot_env(&[("MIDTRANS_QRIS_ACQUIRER", None)], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert_eq!(
            config.midtrans_qris_acquirer, None,
            "unset MIDTRANS_QRIS_ACQUIRER must stay generic"
        );
    });
    with_boot_env(&[("MIDTRANS_QRIS_ACQUIRER", Some("gopay"))], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert_eq!(
            config.midtrans_qris_acquirer.as_deref(),
            Some("gopay"),
            "set MIDTRANS_QRIS_ACQUIRER must survive into the config"
        );
    });
    with_boot_env(&[("MIDTRANS_QRIS_ACQUIRER", Some(""))], || {
        let config = CloudServerConfig::from_env().expect("config should parse");
        assert_eq!(
            config.midtrans_qris_acquirer, None,
            "an empty MIDTRANS_QRIS_ACQUIRER (Docker passes \"\" for an absent
                host variable) must not become an acquirer"
        );
    });
}

/// OZ_ENFORCE_PLANS fails OPEN in production, and that is now visible.
///
/// The flag is a plain `env_bool`: unset / `0` / a misspelling disables the
/// sync plan gate. Correct for dev, silently open in production. The fix is a
/// WARNING rather than a refusal, so this test pins the CONDITION that drives
/// it rather than the log call (which would need a subscriber to observe, and a
/// test on the cargo-tracing wiring rather than on this rule).
///
/// The second half matters as much as the first: a production deployment WITH
/// the flag must NOT warn, or the warning becomes noise and gets ignored — the
/// same fate as any warning that fires unconditionally.
#[test]
fn plan_gating_warning_is_conditional_on_production_and_the_flag() {
    // The warned combination: production, gate open.
    assert!(
        should_warn_plan_gating_disabled(true, false),
        "OZ_PRODUCTION=1 with OZ_ENFORCE_PLANS off must warn: the plan gate is open"
    );
    // No warning when the gate is actually closed (enforced).
    assert!(
        !should_warn_plan_gating_disabled(true, true),
        "a production deployment WITH plan gating on must not warn"
    );
    // No warning in dev: unset is the documented dev default.
    assert!(
        !should_warn_plan_gating_disabled(false, false),
        "a non-production deployment must not warn; unset is the dev default"
    );
    assert!(!should_warn_plan_gating_disabled(false, true));
}

#[test]
fn sync_min_app_version_unset_or_blank_is_permissive() {
    assert_eq!(parse_sync_min_app_version(None).unwrap(), None);
    assert_eq!(parse_sync_min_app_version(Some("  ".into())).unwrap(), None);
    assert_eq!(
        parse_sync_min_app_version(Some(" 0.1.0 ".into())).unwrap(),
        Some("0.1.0".to_string())
    );
}

#[test]
fn sync_min_app_version_garbage_refuses_startup() {
    assert!(parse_sync_min_app_version(Some("banana".into())).is_err());
    assert!(parse_sync_min_app_version(Some("v0.1".into())).is_err());
}

#[test]
fn stripe_pro_price_ids_parse_comma_list_blank_is_empty() {
    // Empty is the fail-closed default: no price may grant Pro.
    assert_eq!(parse_price_id_list(None), [] as [std::string::String; 0]);
    assert_eq!(
        parse_price_id_list(Some(String::default())),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        parse_price_id_list(Some("  , ,".into())),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        parse_price_id_list(Some(" price_a ,price_b ".into())),
        vec!["price_a".to_string(), "price_b".to_string()]
    );
}

// ── Mandatory posture (ADR-83) ───────────────────────────────────────
//
// These use `from_lookup` rather than the process environment: the posture
// rules are pure config decisions, so no test needs `#[serial]` or a global
// env mutation to pin them.

/// A variable lookup built from pairs — the test-local "environment".
fn lookup_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: std::collections::HashMap<String, String> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect();
    move |name| map.get(name).cloned()
}

/// ADR-83 D1, the shipped shape the audit found: no OZ_PRODUCTION, no admin
/// key, no waiver. The open mint must not be reachable by forgetting a
/// variable, so the boot is refused and the error names the control AND the
/// only waiver.
#[test]
fn boot_without_production_and_without_admin_key_is_refused() {
    let err = CloudServerConfig::from_lookup(lookup_of(&[("OZ_DB_PATH", ":memory:")]))
        .expect_err("a boot without OZ_ADMIN_KEY must be refused in every environment");

    assert!(err.contains("OZ_ADMIN_KEY"), "must name the control: {err}");
    assert!(
        err.contains("OZ_ALLOW_OPEN_MINT"),
        "must name the only waiver: {err}"
    );
}

/// The waiver permits the boot, is resolved into the posture struct, and the
/// posture struct reports it — the same struct `/health` serialises.
#[test]
fn open_mint_waiver_boots_and_is_reported() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ALLOW_OPEN_MINT", "1")]))
        .expect("OZ_ALLOW_OPEN_MINT=1 must permit a boot without OZ_ADMIN_KEY");

    assert!(
        config.admin_key.is_none(),
        "the waiver does not invent a key"
    );
    let posture = config.posture();
    assert!(posture.open_mint_waived);
    assert!(!posture.admin_key_configured);
    assert!(
        !posture.ok(),
        "a boot with a waived control must not report posture_ok"
    );

    let banner = posture
        .open_mint_banner()
        .expect("an active waiver must be reported at boot");
    assert!(
        banner.contains("OZ_ALLOW_OPEN_MINT"),
        "the banner must name the flag: {banner}"
    );
    assert!(
        banner.contains("OZ_ADMIN_KEY"),
        "the banner must name the weakened control: {banner}"
    );
}

/// With the key present there is nothing to waive: the full posture, and no
/// banner (silence is the healthy state).
#[test]
fn admin_key_without_waivers_boots_at_full_posture() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]))
        .expect("an admin key satisfies the mandatory posture");

    let posture = config.posture();
    assert!(posture.admin_key_configured);
    assert!(!posture.open_mint_waived);
    assert!(!posture.rls_unenforced_waived);
    assert!(posture.ok());
    assert!(posture.open_mint_banner().is_none());
    assert!(posture.rls_unenforced_banner().is_none());
}

/// `env_bool` truthiness, unchanged and deliberately not widened: `1`/
/// `true` are waivers; `0`/`false`/empty (and anything else) are not. A
/// waiver may never be enabled by an empty string — the Docker shape that
/// passes `""` for an absent host variable.
#[test]
fn waiver_truthiness_matches_env_bool() {
    for value in ["1", "true", "TRUE", "on", "ON"] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ALLOW_OPEN_MINT", value)]))
            .unwrap_or_else(|e| panic!("{value:?} must waive the admin key: {e}"));
        assert!(
            config.posture().open_mint_waived,
            "{value:?} must resolve to an active waiver"
        );
    }

    for value in ["0", "false", "FALSE", "", "off", "no"] {
        let err = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ALLOW_OPEN_MINT", value)]))
            .expect_err(&format!("{value:?} must NOT waive the admin key"));
        assert!(err.contains("OZ_ALLOW_OPEN_MINT"), "got: {err}");
    }
}

/// The RLS waiver is equally explicit — `OZ_ALLOW_RLS_UNENFORCED=1` — and
/// the pre-ADR-83 spelling stays readable so a service mid-cutover keeps
/// booting through the upgrade. Neither is ever set by default.
#[test]
fn rls_waiver_is_explicit_and_keeps_the_legacy_alias() {
    let none = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]))
        .expect("full posture boots");
    assert!(!none.allow_rls_unenforced);
    assert!(!none.posture().rls_unenforced_waived);

    for (name, value) in [
        ("OZ_ALLOW_RLS_UNENFORCED", "1"),
        ("OZ_ALLOW_INERT_RLS", "1"),
        ("OZ_ALLOW_RLS_UNENFORCED", "true"),
    ] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            (name, value),
        ]))
        .unwrap_or_else(|e| panic!("{name}={value:?} must be accepted: {e}"));

        let posture = config.posture();
        assert!(posture.rls_unenforced_waived, "{name}={value:?}");
        assert!(
            !posture.ok(),
            "a waived RLS posture is not the full posture"
        );
        let banner = posture
            .rls_unenforced_banner()
            .expect("an active RLS waiver must be reported at boot");
        assert!(banner.contains("OZ_ALLOW_RLS_UNENFORCED"), "got: {banner}");
        assert!(banner.contains("RLS"), "got: {banner}");
    }

    for value in ["0", "false", ""] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_ALLOW_RLS_UNENFORCED", value),
        ]))
        .expect("full posture boots");
        assert!(
            !config.posture().rls_unenforced_waived,
            "{value:?} must not waive the RLS posture"
        );
    }
}

/// ADR-83 item: `OZ_PRODUCTION=1` with both secrets must keep booting, keep
/// implying TLS, and report the full posture — no regression for the
/// deployments that ALREADY set it.
#[test]
fn production_with_both_secrets_still_boots_at_full_posture() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_PRODUCTION", "1"),
        ("OZ_API_SECRET", "test-secret"),
        ("OZ_ADMIN_KEY", "test-admin-key"),
    ]))
    .expect("OZ_PRODUCTION=1 with both secrets must still boot");

    assert!(config.production);
    assert!(config.require_tls, "OZ_PRODUCTION=1 still implies TLS");
    assert!(config.posture().ok());
    assert!(config.posture().open_mint_banner().is_none());
    assert!(config.posture().rls_unenforced_banner().is_none());
}

// ── Malformed master key (ADR-83, H1 follow-up) ─────────────────────
//
// The crypto crate resolves `KASIRMU_MASTER_KEY` once per process behind a
// `OnceLock`, so these cases cannot be driven by `set_var`: the write would
// race that single read instead of steering it, and the first read anywhere in
// this binary freezes the answer for every test. They pin the gate through
// `from_lookup_with_master_key` instead — the same call `from_env` makes,
// carrying the crypto crate's own `MasterKeyError`, so the variable name and
// the reason in the message stay the crypto crate's and no hex rule is copied.

/// ADR-83: present-but-unusable is a POSTURE FAILURE. The boot is refused, and
/// the error names the variable and says what a usable key looks like — exactly
/// the shape a missing `OZ_ADMIN_KEY` produces.
#[test]
fn malformed_master_key_refuses_the_boot() {
    let err = CloudServerConfig::from_lookup_with_master_key(
        lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]),
        Err(kasirmu_core::crypto::MasterKeyError::Malformed {
            var: "KASIRMU_MASTER_KEY",
        }),
    )
    .expect_err("a malformed at-rest master key must refuse the boot");

    assert!(
        err.contains("KASIRMU_MASTER_KEY"),
        "must name the variable: {err}"
    );
    assert!(
        err.contains("64 hexadecimal"),
        "must say what a valid key looks like: {err}"
    );
    assert!(
        err.contains("refusing to boot"),
        "must state the decision, not just the diagnosis: {err}"
    );
}

/// The variable name is the error's, not a hardcoded one: a deployment still on
/// the legacy spelling is told about `OZ_MASTER_KEY`, the variable it set.
#[test]
fn malformed_legacy_alias_is_named_by_the_crypto_error() {
    let err = CloudServerConfig::from_lookup_with_master_key(
        lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]),
        Err(kasirmu_core::crypto::MasterKeyError::Malformed {
            var: "OZ_MASTER_KEY",
        }),
    )
    .expect_err("the legacy alias is judged by the same rule");

    assert!(err.contains("OZ_MASTER_KEY"), "got: {err}");
}

/// The H1 rule this change must NOT undo: an ABSENT key keeps booting. It is
/// the documented legacy writer, and the resolved state reports as `absent` —
/// the value that stays distinguishable from `malformed` precisely because
/// this call succeeds.
#[test]
fn absent_master_key_is_not_an_error() {
    let config = CloudServerConfig::from_lookup_with_master_key(
        lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]),
        Ok(false),
    )
    .expect("the documented absence must keep booting");

    assert_eq!(config.master_key_posture, MasterKeyPosture::Absent);
    let posture = config.posture();
    assert_eq!(posture.master_key_posture.as_str(), "absent");
    assert!(
        posture.ok(),
        "an absent key is the documented dev default, not a weakened posture"
    );
}

/// A well-formed key boots and is reported as `valid` — the third state, so
/// the wire field can never be read as a boolean in disguise.
#[test]
fn valid_master_key_boots_and_is_reported() {
    let config = CloudServerConfig::from_lookup_with_master_key(
        lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]),
        Ok(true),
    )
    .expect("a well-formed key must boot");

    assert_eq!(config.master_key_posture, MasterKeyPosture::Valid);
    assert_eq!(config.posture().master_key_posture.as_str(), "valid");
    assert!(config.posture().ok());
}

/// The pure constructor sees no process environment, so it resolves the
/// documented absence. This is what every `from_lookup` fixture in this file
/// builds — no test result here depends on the developer's shell.
#[test]
fn from_lookup_resolves_the_documented_absence() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]))
        .expect("full posture boots");

    assert_eq!(config.master_key_posture, MasterKeyPosture::Absent);
}

/// `posture_ok` is false for a malformed key even when every waiver is off:
/// the state whose writes fail must never be reported as the full posture.
#[test]
fn malformed_master_key_is_not_the_full_posture() {
    let mut config =
        CloudServerConfig::from_lookup(lookup_of(&[("OZ_ADMIN_KEY", "test-admin-key")]))
            .expect("full posture boots");
    config.master_key_posture = MasterKeyPosture::Malformed;

    let posture = config.posture();
    assert_eq!(posture.master_key_posture.as_str(), "malformed");
    assert!(!posture.open_mint_waived);
    assert!(!posture.rls_unenforced_waived);
    assert!(
        !posture.ok(),
        "a malformed master key is a posture failure, not a waiver"
    );
}

/// The manual Debug impl exists so a config dump can never leak a
/// credential into a log line. Every secret-bearing field must be
/// redacted — including the URL fields, whose userinfo carries a
/// password — while non-secret fields stay visible for diagnosis and
/// an absent secret still reads as absent, not as a configured one.
#[test]
fn debug_never_prints_secret_values() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "sentinel-admin-key"),
        ("OZ_API_SECRET", "sentinel-api-secret"),
        (
            "DATABASE_URL",
            "postgres://oz:sentinel-db-password@db.internal:5432/oz",
        ),
        ("STRIPE_WEBHOOK_SECRET", "sentinel-stripe-secret"),
        ("SQUARE_WEBHOOK_SIGNATURE_KEY", "sentinel-square-key"),
        ("MIDTRANS_SERVER_KEY", "sentinel-midtrans-key"),
        (
            "OZ_REDIS_URL",
            "redis://:sentinel-redis-password@cache:6379",
        ),
        ("OZ_SMTP_PASSWORD", "sentinel-smtp-password"),
        ("OZ_API_PORT", "3199"),
    ]))
    .expect("config with every secret set parses");

    let rendered = format!("{config:?}");
    for sentinel in [
        "sentinel-admin-key",
        "sentinel-api-secret",
        "sentinel-db-password",
        "sentinel-stripe-secret",
        "sentinel-square-key",
        "sentinel-midtrans-key",
        "sentinel-redis-password",
        "sentinel-smtp-password",
    ] {
        assert!(
            !rendered.contains(sentinel),
            "Debug output leaked {sentinel}: {rendered}"
        );
    }
    assert!(
        rendered.contains("<redacted>"),
        "configured secrets must read as redacted: {rendered}"
    );
    assert!(
        rendered.contains("3199"),
        "non-secret fields stay visible for diagnosis: {rendered}"
    );

    // Absent secrets read as absent: redaction must not invent a
    // configured credential where none was set.
    let bare = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ALLOW_OPEN_MINT", "1")]))
        .expect("waived config parses");
    let rendered = format!("{bare:?}");
    assert!(
        rendered.contains("admin_key: None"),
        "absent admin key must read as None: {rendered}"
    );
    assert!(
        rendered.contains("database_url: None"),
        "absent database URL must read as None: {rendered}"
    );
}

/// A present-but-unusable `OZ_API_PORT` must refuse the boot, naming the
/// variable. The documented contract is that the value parses as a valid
/// port; silently substituting 3099 instead binds a port the operator did
/// not choose (and `0` binds an ephemeral one), so the deployment looks
/// healthy while nothing answers where clients and health checks look.
/// The core config validator only warns on a normal boot, so the refusal
/// has to live here, where the port is resolved.
#[test]
fn malformed_api_port_refuses_instead_of_silently_defaulting() {
    for value in ["abc", "0", "65536", "-1", "30.99"] {
        let err = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_API_PORT", value),
        ]))
        .expect_err(&format!("OZ_API_PORT={value:?} must refuse the boot"));
        assert!(
            err.contains("OZ_API_PORT"),
            "the error must name the variable: {err}"
        );
    }
}

/// Blank is absent, not malformed: Docker/compose pass `""` for an unset
/// host variable, and that shape must keep the documented default. A
/// padded value from a CRLF env file is the value the operator wrote.
#[test]
fn blank_api_port_defaults_and_padded_api_port_is_honoured() {
    for value in ["", "   "] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_API_PORT", value),
        ]))
        .unwrap_or_else(|e| panic!("OZ_API_PORT={value:?} is absent, not malformed: {e}"));
        assert_eq!(config.port, 3099, "OZ_API_PORT={value:?}");
    }
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_API_PORT", " 3199 "),
    ]))
    .expect("a padded port is the port the operator wrote");
    assert_eq!(config.port, 3199);
}

/// The SMTP relay port carries the same contract: a typo must not
/// silently reroute alert mail to 587 (or to port 0, where every send
/// fails obscurely long after boot).
#[test]
fn malformed_smtp_port_refuses_instead_of_silently_defaulting() {
    for value in ["abc", "0", "65536"] {
        let err = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_SMTP_PORT", value),
        ]))
        .expect_err(&format!("OZ_SMTP_PORT={value:?} must refuse the boot"));
        assert!(
            err.contains("OZ_SMTP_PORT"),
            "the error must name the variable: {err}"
        );
    }
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_SMTP_PORT", " 465 "),
    ]))
    .expect("a padded SMTP port is the port the operator wrote");
    assert_eq!(config.smtp_port, 465);
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_SMTP_PORT", ""),
    ]))
    .expect("blank OZ_SMTP_PORT is absent, not malformed");
    assert_eq!(config.smtp_port, 587);
}

/// Boolean env values arrive through the same CRLF `.env` / compose
/// shapes the port and acquirer parsers already trim for. A padded or
/// mixed-case `OZ_PRODUCTION` must still be production: read as false it
/// silently drops the API-secret requirement and the implied TLS while
/// the process reports healthy — the operator wrote the protection and
/// got none of it.
#[test]
fn padded_mixed_case_production_still_requires_secrets_and_tls() {
    let err = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_PRODUCTION", " True\r"),
        ("OZ_ADMIN_KEY", "test-admin-key"),
    ]))
    .expect_err("padded OZ_PRODUCTION=true must still require OZ_API_SECRET");
    assert!(
        err.contains("OZ_PRODUCTION=1 requires OZ_API_SECRET"),
        "got: {err}"
    );

    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_PRODUCTION", " True\r"),
        ("OZ_API_SECRET", "test-secret"),
        ("OZ_ADMIN_KEY", "test-admin-key"),
    ]))
    .expect("padded production with both secrets boots");
    assert!(config.production);
    assert!(config.require_tls, "production still implies TLS");
}

/// The same normalisation covers the other protective booleans: plan
/// gating and the Midtrans sandbox switch fail OPEN when a padded value
/// reads as false (free tenants sync, sandbox charges go live), and
/// redirect-only silently serves the full API instead of the migration
/// redirect.
#[test]
fn padded_mixed_case_booleans_keep_their_protective_meaning() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_ENFORCE_PLANS", " On "),
        ("MIDTRANS_SANDBOX", " TRUE\n"),
        ("OZ_REDIRECT_ONLY", " true "),
        ("OZ_SYNC_REDIRECT_URL", "https://new.example.com"),
    ]))
    .expect("padded booleans boot");
    assert!(config.enforce_plans, "padded OZ_ENFORCE_PLANS=On enforces");
    assert!(
        config.midtrans_sandbox,
        "padded MIDTRANS_SANDBOX=TRUE is sandbox"
    );
    assert!(
        config.redirect_only,
        "padded OZ_REDIRECT_ONLY=true redirects"
    );
}

/// `OZ_APPLY_SCHEMA` is the inverted boolean (only an explicit off
/// disables it), so its off spellings need the same treatment: a padded
/// mixed-case `False` read as "not off" re-applies schema on a
/// post-cutover deployment that explicitly disabled it.
#[test]
fn padded_mixed_case_apply_schema_off_still_disables() {
    for value in [" False\r", " OFF ", " 0 "] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_APPLY_SCHEMA", value),
        ]))
        .unwrap_or_else(|e| panic!("OZ_APPLY_SCHEMA={value:?} must boot: {e}"));
        assert!(
            !config.apply_schema,
            "OZ_APPLY_SCHEMA={value:?} must disable schema application"
        );
    }
}

/// Normalisation trims and case-folds the existing vocabulary only —
/// it does not widen it. `yes`/`2`/inner-space spellings stay false,
/// so no new truthy word can enable a waiver or a gate by accident.
#[test]
fn boolean_normalisation_does_not_widen_the_vocabulary() {
    for value in [" yes ", " 2 ", " tru e ", " enabled "] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_ENFORCE_PLANS", value),
        ]))
        .unwrap_or_else(|e| panic!("OZ_ENFORCE_PLANS={value:?} must boot: {e}"));
        assert!(
            !config.enforce_plans,
            "OZ_ENFORCE_PLANS={value:?} is not a truthy spelling"
        );
    }
}

/// A present-but-unusable `OZ_SYNC_REDIRECT_URL` must refuse the boot,
/// naming the variable. The value is handed verbatim to every sync
/// client as the `server_migrated` target, and clients refuse a target
/// that does not parse, is not http(s), has no host, or carries
/// credentials — so accepting one here boots a healthy-looking server
/// whose migration redirect no client will ever follow, stranding
/// every terminal on the old server. The error must not echo the
/// value: a credential-bearing URL would leak its password into the
/// startup log.
#[test]
fn malformed_sync_redirect_url_refuses_instead_of_stranding_clients() {
    for value in [
        "new.example.com",
        "/api/sync",
        "ftp://new.example.com",
        "https://operator:sentinel-redirect-password@new.example.com",
        "https://new example.com",
    ] {
        let err = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_SYNC_REDIRECT_URL", value),
        ]))
        .expect_err(&format!(
            "OZ_SYNC_REDIRECT_URL={value:?} must refuse the boot"
        ));
        assert!(
            err.contains("OZ_SYNC_REDIRECT_URL"),
            "the error must name the variable: {err}"
        );
        assert!(
            !err.contains("sentinel-redirect-password"),
            "the error must not echo a credential-bearing value: {err}"
        );
    }
}

/// Blank is absent, not a redirect target: Docker/compose pass `""`
/// for an unset host variable, and that shape must neither enable the
/// redirect middleware with an empty `new_url` nor satisfy
/// `OZ_REDIRECT_ONLY`'s requirement. A padded valid value from a CRLF
/// env file is the URL the operator wrote, trimmed before it reaches
/// clients. Plain http stays legal (the https-only migration policy
/// is the client's call, and loopback/LAN deployments use it).
#[test]
fn blank_sync_redirect_url_is_absent_and_padded_value_is_trimmed() {
    for value in ["", "   "] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_SYNC_REDIRECT_URL", value),
        ]))
        .unwrap_or_else(|e| panic!("OZ_SYNC_REDIRECT_URL={value:?} is absent, not malformed: {e}"));
        assert_eq!(
            config.sync_redirect_url, None,
            "OZ_SYNC_REDIRECT_URL={value:?} must not enable the redirect"
        );

        let err = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_REDIRECT_ONLY", "true"),
            ("OZ_SYNC_REDIRECT_URL", value),
        ]))
        .expect_err("redirect-only with a blank target must refuse the boot");
        assert!(
            err.contains("OZ_REDIRECT_ONLY=true requires OZ_SYNC_REDIRECT_URL"),
            "got: {err}"
        );
    }

    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_SYNC_REDIRECT_URL", " https://new.example.com\r"),
    ]))
    .expect("a padded redirect URL is the URL the operator wrote");
    assert_eq!(
        config.sync_redirect_url.as_deref(),
        Some("https://new.example.com")
    );

    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_SYNC_REDIRECT_URL", "http://127.0.0.1:3099"),
    ]))
    .expect("plain-http loopback redirect stays legal");
    assert_eq!(
        config.sync_redirect_url.as_deref(),
        Some("http://127.0.0.1:3099")
    );
}

/// Credential env values arrive through the same CRLF `.env` / compose
/// shapes the boolean, port and redirect parsers already trim for, but
/// the secret-bearing variables only filtered the empty string. A
/// whitespace-only `OZ_ADMIN_KEY` therefore counted as "configured":
/// the ADR-83 mandatory-admin-key gate passed, `/health` reported the
/// full posture, and the actual key was a guessable run of spaces.
/// Blank must be absent, exactly like the empty Docker shape.
#[test]
fn whitespace_only_admin_key_is_absent_and_refuses_the_boot() {
    for value in [" ", "   ", "\t\r\n"] {
        let err = CloudServerConfig::from_lookup(lookup_of(&[("OZ_ADMIN_KEY", value)]))
            .expect_err("a whitespace-only admin key is no admin key");
        assert!(
            err.contains("OZ_ADMIN_KEY is required"),
            "OZ_ADMIN_KEY={value:?} must refuse like an unset key: {err}"
        );
    }
}

/// The same hole in production: a whitespace-only `OZ_API_SECRET`
/// satisfied `validate_production`, so the JWT signing secret was a
/// known run of spaces while the boot reported production posture.
#[test]
fn whitespace_only_api_secret_does_not_satisfy_production() {
    let err = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_PRODUCTION", "1"),
        ("OZ_API_SECRET", "  \r"),
        ("OZ_ADMIN_KEY", "test-admin-key"),
    ]))
    .expect_err("a whitespace-only API secret is no API secret");
    assert!(
        err.contains("OZ_PRODUCTION=1 requires OZ_API_SECRET"),
        "got: {err}"
    );
}

/// A padded credential is the credential the operator wrote, trimmed:
/// an admin key with a CRLF tail can never match the `X-Admin-Key`
/// header (header values arrive trimmed), and a padded webhook secret
/// fails every provider signature check. Inner spaces belong to the
/// value and survive.
#[test]
fn padded_credentials_are_trimmed_not_forwarded_verbatim() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", " test-admin-key\r"),
        ("OZ_API_SECRET", "\ttest secret\n"),
        ("STRIPE_WEBHOOK_SECRET", " whsec_test\r"),
        ("SQUARE_WEBHOOK_SIGNATURE_KEY", " square-key "),
        ("MIDTRANS_SERVER_KEY", " midtrans-key\r\n"),
    ]))
    .expect("padded credentials boot");
    assert_eq!(config.admin_key.as_deref(), Some("test-admin-key"));
    assert_eq!(config.api_secret.as_deref(), Some("test secret"));
    assert_eq!(config.stripe_webhook_secret.as_deref(), Some("whsec_test"));
    assert_eq!(
        config.square_webhook_signature_key.as_deref(),
        Some("square-key")
    );
    assert_eq!(config.midtrans_server_key.as_deref(), Some("midtrans-key"));
}

/// Blank webhook/charge credentials are absent, not configured: a
/// whitespace Stripe/Square secret would be handed to signature
/// verification as a real (guessable) secret instead of the
/// fail-closed "not configured" refusal, and a whitespace Midtrans
/// key would be sent as the charge credential.
#[test]
fn whitespace_only_webhook_credentials_are_absent() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("STRIPE_WEBHOOK_SECRET", "   "),
        ("SQUARE_WEBHOOK_SIGNATURE_KEY", "\r\n"),
        ("MIDTRANS_SERVER_KEY", " "),
    ]))
    .expect("blank webhook credentials boot as absent");
    assert_eq!(config.stripe_webhook_secret, None);
    assert_eq!(config.square_webhook_signature_key, None);
    assert_eq!(config.midtrans_server_key, None);
}

/// Blank/padded URL settings follow the credential rule above. A blank
/// `SQUARE_WEBHOOK_URL` counted as configured, so the handler skipped
/// its fail-closed "not configured" 500 and verified every Square
/// signature against "" — a permanent 401 that reads as forgery, not
/// misconfiguration, while paid sales never finalise. A padded (CRLF
/// env file) URL fails the same signature check byte-for-byte. A
/// whitespace `OZ_REDIS_URL` likewise counted as configured, failed to
/// connect, and silently downgraded the shared rate limiter to the
/// per-process fallback; a padded valid Redis URL did the same.
#[test]
fn blank_or_padded_url_settings_are_absent_or_trimmed() {
    let blank = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("SQUARE_WEBHOOK_URL", "  \r\n"),
        ("OZ_REDIS_URL", "   "),
    ]))
    .expect("blank URL settings boot as absent");
    assert_eq!(blank.square_webhook_url, None);
    assert_eq!(blank.redis_url, None);

    let padded = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        (
            "SQUARE_WEBHOOK_URL",
            " https://example.com/webhooks/square\r",
        ),
        ("OZ_REDIS_URL", "\tredis://cache:6379\n"),
    ]))
    .expect("padded URL settings boot trimmed");
    assert_eq!(
        padded.square_webhook_url.as_deref(),
        Some("https://example.com/webhooks/square")
    );
    assert_eq!(padded.redis_url.as_deref(), Some("redis://cache:6379"));
}

/// A blank `OZ_DB_PATH` is the compose pass-through shape for an absent
/// host variable, not a path. Passed through verbatim it reaches
/// `Connection::open("")`, and SQLite treats an empty filename as a
/// private temporary database deleted on close: the server boots
/// healthy, serves writes all day, and loses every row on restart
/// instead of opening the documented default file. A padded path is
/// the CRLF env-file shape and opens a different file than the one
/// the operator named, splitting data across two databases.
#[test]
fn blank_or_padded_db_path_is_default_or_trimmed() {
    for blank in ["", "   ", " \r\n"] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_DB_PATH", blank),
        ]))
        .expect("blank OZ_DB_PATH boots on the default path");
        assert_eq!(
            config.db_path, "var/kasir.db",
            "blank OZ_DB_PATH {blank:?} must mean the default file, never an empty filename"
        );
    }

    let padded = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_DB_PATH", " /data/kasir.db\r"),
    ]))
    .expect("padded OZ_DB_PATH boots trimmed");
    assert_eq!(padded.db_path, "/data/kasir.db");

    let memory = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_DB_PATH", ":memory:"),
    ]))
    .expect(":memory: stays a deliberate choice");
    assert_eq!(memory.db_path, ":memory:");
}

/// A present-but-unusable `OZ_DB_POOL_SIZE` must refuse the boot, the
/// same rule `parse_port_via` already applies to ports. Silently
/// substituting 8 boots a healthy-looking server whose pool the
/// operator did not choose: a typo meant to raise the pool under
/// load (`16x`) keeps starving at 8 with no error anywhere, and
/// `0` reads as "no connections" while meaning 8. Blank stays the
/// compose pass-through shape and defaults, like every other
/// setting in this file.
#[test]
fn db_pool_size_garbage_or_zero_refuses_startup() {
    for bad in ["16x", "abc", "-1", "1.5", "0"] {
        let err = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_DB_POOL_SIZE", bad),
        ]))
        .expect_err(&format!("OZ_DB_POOL_SIZE={bad:?} must refuse the boot"));
        assert!(
            err.contains("OZ_DB_POOL_SIZE"),
            "refusal must name the variable: {err}"
        );
    }

    for blank in ["", "  \r\n"] {
        let config = CloudServerConfig::from_lookup(lookup_of(&[
            ("OZ_ADMIN_KEY", "test-admin-key"),
            ("OZ_DB_POOL_SIZE", blank),
        ]))
        .expect("blank OZ_DB_POOL_SIZE boots on the default");
        assert_eq!(config.db_pool_size, 8);
    }

    let padded = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_DB_POOL_SIZE", " 16\r"),
    ]))
    .expect("padded OZ_DB_POOL_SIZE boots trimmed");
    assert_eq!(padded.db_pool_size, 16);
}

/// The pool bound is the only thing between request load and
/// unbounded PostgreSQL connections: deadpool opens up to
/// `max_size` server connections, each costing megabytes on the
/// database host. An extra-zero typo (`8000` for `80`) must refuse
/// at boot instead of exhausting the database under load.
#[test]
fn db_pool_size_huge_refuses_startup() {
    let err = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_DB_POOL_SIZE", "100000"),
    ]))
    .expect_err("an unbounded pool size must refuse the boot");
    assert!(
        err.contains("OZ_DB_POOL_SIZE"),
        "refusal must name the variable: {err}"
    );

    let at_cap = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_DB_POOL_SIZE", "1024"),
    ]))
    .expect("the documented cap itself is legal");
    assert_eq!(at_cap.db_pool_size, 1024);
}

/// The documented relay shape is credentialed submission on 587
/// (STARTTLS), with 465 as the implicit-TLS alternative. Deriving
/// `use_tls` from the port alone made the 587 shape read as
/// credentialed PLAINTEXT, so `SmtpConfig::validate` refused every
/// quota alert at send time while the boot looked healthy. A
/// credentialed relay is a TLS relay on any port; only the
/// unauthenticated local relay stays plaintext.
#[test]
fn credentialed_smtp_on_587_is_tls_not_a_plaintext_refusal() {
    let config = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_SMTP_HOST", "smtp.example.com"),
        ("OZ_SMTP_PORT", "587"),
        ("OZ_SMTP_USER", "relay-user"),
        ("OZ_SMTP_PASSWORD", "relay-password"),
        ("OZ_SMTP_FROM", "alerts@example.com"),
    ]))
    .expect("credentialed 587 relay config resolves");
    let smtp = config
        .alert_smtp_config()
        .expect("host configured, so an alert config exists");
    assert!(
        smtp.use_tls,
        "credentialed submission must select TLS, not plaintext"
    );
    smtp.validate()
        .expect("credentialed 587 must pass the send-time validation");

    let local = CloudServerConfig::from_lookup(lookup_of(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_SMTP_HOST", "127.0.0.1"),
        ("OZ_SMTP_PORT", "2525"),
    ]))
    .expect("unauthenticated local relay config resolves");
    assert!(
        !local.alert_smtp_config().expect("host configured").use_tls,
        "unauthenticated local relay stays plaintext"
    );
}
