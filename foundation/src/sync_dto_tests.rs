use super::*;

fn pg_args() -> UpdatePgSyncSettingsArgs {
    UpdatePgSyncSettingsArgs {
        enabled: true,
        host: Some("db.example.com".into()),
        port: Some("5432".into()),
        dbname: Some("kasirmu".into()),
        user: Some("sync_user".into()),
        password: Some(" secret ".into()),
        require_tls: Some(true),
    }
}

#[test]
fn sync_settings_dto_filters_empty_rows_and_reduces_key_to_presence() {
    let dto = sync_settings_dto(
        Some(String::default()),
        Some(String::default()),
        false,
        "https://main.example.com".into(),
        "main".into(),
    );
    assert!(dto.server_url.is_none());
    assert!(!dto.has_api_key);
    let dto = sync_settings_dto(
        Some("https://sync.example.com".into()),
        Some("key".into()),
        true,
        "https://main.example.com".into(),
        "pinned".into(),
    );
    assert_eq!(dto.server_url.as_deref(), Some("https://sync.example.com"));
    assert!(dto.has_api_key);
    assert!(dto.enabled);
    assert_eq!(dto.resolved_origin_source, "pinned");
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["serverUrl"], "https://sync.example.com");
    assert_eq!(json["hasApiKey"], true);
    assert_eq!(json["resolvedOrigin"], "https://main.example.com");
}

#[test]
fn validate_sync_target_disabled_saves_anything() {
    assert!(validate_sync_target(None, false, None).is_ok());
    assert!(validate_sync_target(Some("not a url"), false, Some(false)).is_ok());
}

#[test]
fn validate_sync_target_enabled_requires_usable_url() {
    assert!(validate_sync_target(Some("https://host"), true, Some(true)).is_ok());
    for (url, usable) in [
        (None, None),
        (Some(""), None),
        (Some("   "), None),
        (Some("ftp://host"), Some(false)),
        (Some("https://?tenant=1"), Some(false)),
        (Some("https://host"), None),
    ] {
        let err = validate_sync_target(url, true, usable).expect_err("unusable target");
        assert!(matches!(err, SyncSettingsError::Invalid(_)), "{url:?}");
    }
    let err = validate_sync_target(None, true, None).unwrap_err();
    assert!(err.to_string().contains("requires a server URL"), "{err}");
    let err = validate_sync_target(Some("ftp://host"), true, Some(false)).unwrap_err();
    assert!(
        err.to_string().contains("absolute http(s) server URL"),
        "{err}"
    );
}

#[test]
fn plan_sync_settings_write_trims_url_and_preserves_absent_key() {
    let args = UpdateSyncSettingsArgs {
        server_url: Some(" https://host ".into()),
        api_key: None,
        enabled: true,
    };
    let plan = plan_sync_settings_write(&args, Some(true)).unwrap();
    assert_eq!(plan.server_url, "https://host");
    assert_eq!(plan.api_key, None);
    assert!(plan.enabled);

    let clearing = UpdateSyncSettingsArgs {
        server_url: None,
        api_key: Some("key".into()),
        enabled: false,
    };
    let plan = plan_sync_settings_write(&clearing, None).unwrap();
    assert_eq!(plan.server_url, "");
    assert_eq!(plan.api_key, Some("key"));
    assert!(!plan.enabled);
    // Debug redacts the key.
    assert!(!format!("{clearing:?}").contains("\"key\""));
}

#[test]
fn pg_sync_settings_dto_filters_empty_rows() {
    let dto = pg_sync_settings_dto(
        true,
        Some(String::default()),
        Some("5432".into()),
        None,
        Some("sync_user".into()),
        true,
        true,
    );
    assert!(dto.host.is_none());
    assert_eq!(dto.port.as_deref(), Some("5432"));
    assert!(dto.dbname.is_none());
    assert!(dto.has_password);
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["hasPassword"], true);
    assert_eq!(json["requireTls"], true);
}

/// Blank is unconfigured, not configured: a whitespace-only stored
/// URL/key/target field (legacy row, generic setter) must read as
/// absent, exactly as `gateway_status` settled for gateway keys.
/// A padded real value still counts, reported trimmed.
#[test]
fn sync_settings_dtos_read_whitespace_rows_as_unconfigured() {
    let dto = sync_settings_dto(
        Some("   ".into()),
        Some("\t\n".into()),
        true,
        "https://main.example.com".into(),
        "main".into(),
    );
    assert!(dto.server_url.is_none(), "whitespace URL is unconfigured");
    assert!(!dto.has_api_key, "whitespace key is unconfigured");
    let dto = sync_settings_dto(
        Some(" https://sync.example.com ".into()),
        Some(" key ".into()),
        true,
        "https://main.example.com".into(),
        "main".into(),
    );
    assert_eq!(dto.server_url.as_deref(), Some("https://sync.example.com"));
    assert!(dto.has_api_key);

    let dto = pg_sync_settings_dto(
        true,
        Some("  ".into()),
        Some(" ".into()),
        Some("\t".into()),
        Some(" \n".into()),
        false,
        true,
    );
    assert!(dto.host.is_none() && dto.port.is_none());
    assert!(dto.dbname.is_none() && dto.user.is_none());
}

#[test]
fn validate_pg_target_disabled_saves_anything() {
    let mut args = pg_args();
    args.enabled = false;
    args.host = None;
    assert!(validate_pg_target(&args).is_ok());
}

#[test]
fn validate_pg_target_names_missing_fields() {
    for (host, dbname, user) in [
        (
            Some("  ".to_string()),
            Some("kasirmu".into()),
            Some("u".into()),
        ),
        (Some("db.example.com".into()), None, Some("u".into())),
        (
            Some("db.example.com".into()),
            Some("kasirmu".into()),
            Some(String::default()),
        ),
    ] {
        let mut args = pg_args();
        args.host = host;
        args.dbname = dbname;
        args.user = user;
        let err = validate_pg_target(&args).expect_err("incomplete PG target");
        assert!(err.to_string().contains("requires"), "{err}");
    }
    let mut args = pg_args();
    args.host = None;
    args.dbname = None;
    args.user = None;
    let err = validate_pg_target(&args).unwrap_err();
    assert!(
        err.to_string()
            .contains("requires host, database name, user"),
        "{err}"
    );
}

#[test]
fn validate_pg_target_refuses_whitespace_and_bad_ports() {
    let mut args = pg_args();
    args.host = Some("db example.com".into());
    let err = validate_pg_target(&args).unwrap_err();
    assert!(err.to_string().contains("host must not contain"), "{err}");

    for port in ["0", "65536", "+5432", "54x2", "-1"] {
        let mut args = pg_args();
        args.port = Some(port.into());
        let err = validate_pg_target(&args).expect_err("bad port");
        assert!(err.to_string().contains("1-65535"), "{port}: {err}");
    }
    for port in [
        None,
        Some(String::default()),
        Some("  ".into()),
        Some(" 5432 ".into()),
    ] {
        let mut args = pg_args();
        args.port = port;
        assert!(validate_pg_target(&args).is_ok());
    }
}

#[test]
fn plan_pg_sync_settings_write_trims_targets_not_password() {
    let mut args = pg_args();
    args.host = Some(" db.example.com ".into());
    args.port = Some(" 5432 ".into());
    let plan = plan_pg_sync_settings_write(&args).unwrap();
    assert_eq!(plan.host, "db.example.com");
    assert_eq!(plan.port, "5432");
    assert_eq!(plan.password, Some(" secret "));
    assert_eq!(plan.require_tls, Some(true));
    assert!(!format!("{args:?}").contains("secret"));

    let clearing = UpdatePgSyncSettingsArgs {
        enabled: false,
        host: None,
        port: None,
        dbname: None,
        user: None,
        password: None,
        require_tls: None,
    };
    let plan = plan_pg_sync_settings_write(&clearing).unwrap();
    assert_eq!(plan.host, "");
    assert_eq!(plan.password, None);
    assert_eq!(plan.require_tls, None);
}

#[test]
fn resolve_sync_probe_url_prefers_candidate_then_saved_then_fallback() {
    assert_eq!(
        resolve_sync_probe_url(
            Some(" https://candidate.example.com ".into()),
            Some("https://saved.example.com".into()),
            Some("https://fallback.example.com"),
        )
        .as_deref(),
        Some("https://candidate.example.com")
    );
    assert_eq!(
        resolve_sync_probe_url(
            Some("   ".into()),
            Some("\thttps://saved.example.com\n".into()),
            Some("https://fallback.example.com"),
        )
        .as_deref(),
        Some("https://saved.example.com")
    );
    assert_eq!(
        resolve_sync_probe_url(
            None,
            Some(String::default()),
            Some("https://fallback.example.com")
        )
        .as_deref(),
        Some("https://fallback.example.com")
    );
    assert_eq!(resolve_sync_probe_url(None, None, None), None);
}

#[test]
fn normalize_sync_server_base_trims_and_strips_slashes() {
    assert_eq!(
        normalize_sync_server_base(Some(" https://host/// ".into())).as_deref(),
        Some("https://host")
    );
    assert_eq!(normalize_sync_server_base(None), None);
    assert_eq!(normalize_sync_server_base(Some("  ".into())), None);
    assert_eq!(normalize_sync_server_base(Some("///".into())), None);
}

#[test]
fn validate_pull_consent_requires_true() {
    assert!(
        validate_pull_consent(&SyncPullArgs {
            confirm_destructive: true
        })
        .is_ok()
    );
    let err = validate_pull_consent(&SyncPullArgs {
        confirm_destructive: false,
    })
    .unwrap_err();
    assert!(err.to_string().contains("confirm_destructive"), "{err}");
    let args: SyncPullArgs = serde_json::from_str(r#"{"confirmDestructive":true}"#).unwrap();
    assert!(args.confirm_destructive);
}

#[test]
fn conflict_outcomes_classify_statuses() {
    assert_eq!(
        conflict_list_outcome(200, "{}"),
        ConflictListOutcome::Proceed
    );
    assert_eq!(conflict_list_outcome(204, ""), ConflictListOutcome::Proceed);
    assert_eq!(
        conflict_list_outcome(403, r#"{"error":"plan_required"}"#),
        ConflictListOutcome::PlanRequired
    );
    assert_eq!(
        conflict_list_outcome(403, r#"{"error":"forbidden"}"#),
        ConflictListOutcome::Refused(403)
    );
    assert_eq!(
        conflict_list_outcome(500, "plan_required"),
        ConflictListOutcome::Refused(500)
    );
    // Prose mentioning plan_required cannot flip a structured refusal
    // into the terminal subscription outcome.
    assert_eq!(
        conflict_list_outcome(
            403,
            r#"{"error":"forbidden","message":"plan_required for other tenants"}"#
        ),
        ConflictListOutcome::Refused(403)
    );
    assert_eq!(
        conflict_resolve_outcome(200),
        ConflictResolveOutcome::Recorded
    );
    assert_eq!(
        conflict_resolve_outcome(404),
        ConflictResolveOutcome::NotOpen
    );
    assert_eq!(
        conflict_resolve_outcome(403),
        ConflictResolveOutcome::Refused(403)
    );
}

#[test]
fn encode_path_segment_escapes_non_unreserved() {
    assert_eq!(encode_path_segment("abc-._~09AZ"), "abc-._~09AZ");
    assert_eq!(encode_path_segment("a/b?c#d e"), "a%2Fb%3Fc%23d%20e");
    assert_eq!(encode_path_segment(""), "");
}

#[test]
fn conflict_dtos_keep_wire_shape() {
    let args: ListSyncConflictsArgs = serde_json::from_str("{}").unwrap();
    assert!(args.status.is_none() && args.severity.is_none());
    let dto: SyncConflictDto = serde_json::from_str(
        r#"{"id":"1","entity_type":"stock.adjusted","entity_id":"e","local_terminal_id":"t","local_vector":"{}","remote_vector":"{}","local_payload":"{}","remote_payload":"{}","severity":"high","status":"open","resolution":null,"resolved_by":null,"resolved_at":null,"created_at":"2026-01-01"}"#,
    )
    .unwrap();
    assert_eq!(dto.entity_type, "stock.adjusted");
    let resolve: ResolveSyncConflictArgs =
        serde_json::from_str(r#"{"id":"1","resolution":"local"}"#).unwrap();
    assert_eq!(resolve.resolution, "local");
}

#[test]
fn judge_linked_terminal_classifies_halves() {
    assert_eq!(
        judge_linked_terminal(false, Some("t"), Some("s")),
        LinkedTerminalCredential::NotIssued
    );
    for (id, secret) in [
        (None, Some("s")),
        (Some("t"), None),
        (Some("  "), Some("s")),
        (Some("t"), Some("")),
    ] {
        assert_eq!(
            judge_linked_terminal(true, id, secret),
            LinkedTerminalCredential::MissingHalves
        );
    }
    assert_eq!(
        judge_linked_terminal(true, Some("t"), Some(" s ")),
        LinkedTerminalCredential::Present {
            terminal_id: "t",
            device_secret: " s "
        }
    );
}

#[test]
fn terminal_credentials_require_both_halves() {
    let paired = terminal_credentials(Some("id".into()), Some("secret".into()));
    assert_eq!(
        terminal_credential_refs(paired.as_ref()),
        Some(("id", "secret"))
    );
    assert_eq!(terminal_credentials(Some("id".into()), None), None);
    assert_eq!(terminal_credentials(None, Some("secret".into())), None);
    assert_eq!(terminal_credential_refs(None), None);
}

#[test]
fn conflict_query_urls_and_decode() {
    let args = ListSyncConflictsArgs {
        status: Some("open".into()),
        severity: None,
    };
    assert_eq!(sync_conflict_query(&args), vec![("status", "open")]);
    assert_eq!(
        sync_conflict_query(&ListSyncConflictsArgs::default()),
        [] as [(&str, &str); 0]
    );
    assert_eq!(
        sync_conflicts_url("https://host"),
        "https://host/api/sync/conflicts"
    );
    assert_eq!(
        sync_conflict_resolve_url("https://host", "a/b"),
        "https://host/api/sync/conflicts/a%2Fb/resolve"
    );
    let rows = decode_sync_conflict_list(r#"{"conflicts":[]}"#).unwrap();
    assert!(rows.is_empty());
    assert!(decode_sync_conflict_list("{}").is_err());
    assert!(decode_sync_conflict_list("not json").is_err());
}

#[test]
fn sync_attempt_totals_shape_outcomes() {
    let not_configured = SyncAttemptOutcome::not_configured();
    assert_eq!(not_configured.synced, 0);
    assert_eq!(
        not_configured.error.as_deref(),
        Some("Sync is not configured or disabled")
    );
    assert!(!not_configured.plan_required);

    let mut totals = SyncAttemptTotals::default();
    totals.add_batch(3, 1);
    totals.add_batch(2, 0);
    assert_eq!(totals.synced, 5);
    assert_eq!(totals.failed, 1);
    let plan = totals.plan_required_outcome();
    assert_eq!((plan.synced, plan.failed), (5, 1));
    assert!(plan.plan_required);
    assert!(plan.error.unwrap().contains("paid plan"));
    let done = totals.outcome(None, false);
    assert_eq!(done.error, None);
    assert!(!done.plan_required);
}
