//! Tests for the audit wire DTOs and pure audit-input rules — sibling
//! test file per AGENTS.md, wired from `audit_dto.rs`.
//!
//! These pin, at the foundation tier, the exact wire shapes and
//! refusal messages the bridge doors returned before the move; the
//! bridge audit tests stay as the door-level wire pins.

use super::*;

fn entry() -> AuditEntry {
    AuditEntry {
        id: "a-1".into(),
        user_id: "user-1".into(),
        action: "sale.void".into(),
        target_type: Some("sale".into()),
        target_id: Some("s-1".into()),
        details: "{\"reason\":\"mistake\"}".into(),
        outcome: "success".into(),
        created_at: "2026-08-01T00:00:00.000Z".into(),
    }
}

#[test]
fn entry_dto_carries_every_field_verbatim() {
    let dto = AuditEntryDto::from(entry());
    assert_eq!(dto.id, "a-1");
    assert_eq!(dto.user_id, "user-1");
    assert_eq!(dto.action, "sale.void");
    assert_eq!(dto.target_type.as_deref(), Some("sale"));
    assert_eq!(dto.target_id.as_deref(), Some("s-1"));
    assert_eq!(dto.details, "{\"reason\":\"mistake\"}");
    assert_eq!(dto.outcome, "success");
    assert_eq!(dto.created_at, "2026-08-01T00:00:00.000Z");
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["target_type"], "sale");
}

#[test]
fn entry_dto_keeps_absent_target_absent() {
    let mut e = entry();
    e.target_type = None;
    e.target_id = None;
    let json = serde_json::to_value(AuditEntryDto::from(e)).unwrap();
    assert!(json["target_type"].is_null(), "{json}");
    assert!(json["target_id"].is_null(), "{json}");
}

#[test]
fn list_args_default_and_full() {
    let args: ListAuditLogArgs = serde_json::from_str("{}").unwrap();
    assert_eq!(args.limit, 100);
    assert_eq!(args.offset, 0);
    let args: ListAuditLogArgs = serde_json::from_str(r#"{"limit":50,"offset":10}"#).unwrap();
    assert_eq!((args.limit, args.offset), (50, 10));
    assert!(format!("{args:?}").contains("50"));
    assert_eq!(default_limit(), 100);
    assert_eq!(default_limit_u64(), 100);
}

#[test]
fn scoped_args_default_limit_and_camel_case_cursor() {
    let args: ListAuditLogScopedArgs = serde_json::from_str("{}").unwrap();
    assert_eq!(args.limit, 100);
    assert!(args.outcome.is_none() && args.query.is_none());
    assert!(args.before_created_at.is_none() && args.before_id.is_none());
    let args: ListAuditLogScopedArgs = serde_json::from_str(
        r#"{"limit":5,"outcome":"failure","query":"void","beforeCreatedAt":"2026-08-01T00:00:00.000Z","beforeId":"a-9"}"#,
    )
    .unwrap();
    assert_eq!(args.limit, 5);
    assert_eq!(args.outcome.as_deref(), Some("failure"));
    assert_eq!(args.query.as_deref(), Some("void"));
    assert_eq!(
        args.before_created_at.as_deref(),
        Some("2026-08-01T00:00:00.000Z")
    );
    assert_eq!(args.before_id.as_deref(), Some("a-9"));
    assert!(serde_json::from_str::<ListAuditLogScopedArgs>(r#"{"limit":-1}"#).is_err());
}

#[test]
fn security_args_default_limit_and_camel_case_cursor() {
    let args: ListSecurityEventsScopedArgs = serde_json::from_str("{}").unwrap();
    assert_eq!(args.limit, 100);
    let args: ListSecurityEventsScopedArgs = serde_json::from_str(
        r#"{"limit":7,"outcome":"success","beforeCreatedAt":"2026-08-01T00:00:00.000Z","beforeId":"a-2"}"#,
    )
    .unwrap();
    assert_eq!(args.limit, 7);
    assert_eq!(args.before_id.as_deref(), Some("a-2"));
    assert!(serde_json::from_str::<ListSecurityEventsScopedArgs>(r#"{"limit":"x"}"#).is_err());
}

#[test]
fn page_dto_serializes_items_total_and_has_more() {
    let page = AuditLogPageDto {
        items: vec![AuditEntryDto::from(entry())],
        total: 41,
        has_more: true,
    };
    let json = serde_json::to_value(&page).unwrap();
    assert_eq!(json["total"], 41);
    assert_eq!(json["has_more"], true);
    assert_eq!(json["items"][0]["id"], "a-1");
}

#[test]
fn cursor_pair_accepts_none_or_a_full_pair_only() {
    assert_eq!(validate_cursor_pair(None, None), Ok(()));
    assert_eq!(
        validate_cursor_pair(Some("2026-08-01T00:00:00.000Z"), Some("a-9")),
        Ok(())
    );
    for (created, id) in [
        (Some("2026-08-01T00:00:00.000Z"), None),
        (None, Some("a-9")),
        (Some(""), Some("a-9")),
        (Some("2026-08-01T00:00:00.000Z"), Some("")),
        (Some(""), Some("")),
    ] {
        assert_eq!(
            validate_cursor_pair(created, id),
            Err(AuditInputError::Invalid(
                "audit cursor requires both beforeCreatedAt and beforeId".to_string()
            )),
            "{created:?}/{id:?} must refuse"
        );
    }
}

#[test]
fn checkpoint_dto_and_review_status_carry_the_high_water_mark() {
    let cp = AuditReviewCheckpoint {
        id: "cp-1".into(),
        store_id: "store-1".into(),
        reviewer_user_id: "user-1".into(),
        reviewed_at: "2026-08-02T00:00:00.000Z".into(),
        reviewed_through_created_at: "2026-08-01T00:00:00.000Z".into(),
        reviewed_through_id: "a-9".into(),
    };
    let dto = ReviewCheckpointDto::from(cp);
    assert_eq!(dto.store_id, "store-1");
    assert_eq!(dto.reviewed_through_id, "a-9");
    let status = AuditReviewStatusDto {
        checkpoint: Some(dto),
        unreviewed_count: 3,
    };
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["unreviewed_count"], 3);
    assert_eq!(json["checkpoint"]["reviewer_user_id"], "user-1");
    let empty = AuditReviewStatusDto {
        checkpoint: None,
        unreviewed_count: 0,
    };
    assert!(serde_json::to_value(&empty).unwrap()["checkpoint"].is_null());
}

#[test]
fn mark_args_are_camel_case_and_required() {
    let args: MarkAuditReviewedArgs = serde_json::from_str(
        r#"{"reviewedThroughCreatedAt":"2026-08-01T00:00:00.000Z","reviewedThroughId":"a-9"}"#,
    )
    .unwrap();
    assert_eq!(args.reviewed_through_id, "a-9");
    assert!(serde_json::from_str::<MarkAuditReviewedArgs>("{}").is_err());
}

#[test]
fn review_mark_normalizes_an_offset_instant_to_utc_millis() {
    let args = MarkAuditReviewedArgs {
        reviewed_through_created_at: "2026-08-01T07:00:00+07:00".into(),
        reviewed_through_id: "a-9".into(),
    };
    assert_eq!(
        normalize_review_mark(&args).unwrap(),
        ("2026-08-01T00:00:00.000Z".to_string(), "a-9".to_string())
    );
    // A future mark is allowed (clock-rollback entries stay reviewable).
    let future = MarkAuditReviewedArgs {
        reviewed_through_created_at: "2999-01-01T00:00:00Z".into(),
        reviewed_through_id: "a-10".into(),
    };
    assert_eq!(
        normalize_review_mark(&future).unwrap().0,
        "2999-01-01T00:00:00.000Z"
    );
}

#[test]
fn review_mark_refuses_an_empty_id_or_garbage_timestamp() {
    for id in ["", "   "] {
        let args = MarkAuditReviewedArgs {
            reviewed_through_created_at: "2026-08-01T00:00:00.000Z".into(),
            reviewed_through_id: id.into(),
        };
        assert_eq!(
            normalize_review_mark(&args),
            Err(AuditInputError::Invalid(
                "reviewedThroughId must not be empty".to_string()
            ))
        );
    }
    let args = MarkAuditReviewedArgs {
        reviewed_through_created_at: "yesterday".into(),
        reviewed_through_id: "a-9".into(),
    };
    assert_eq!(
        normalize_review_mark(&args),
        Err(AuditInputError::Invalid(
            "invalid reviewedThroughCreatedAt \"yesterday\": expected an RFC-3339 timestamp"
                .to_string()
        ))
    );
}

#[test]
fn export_args_and_dto_wire_shapes() {
    let args: ExportAuditLogArgs =
        serde_json::from_str(r#"{"outcome":"failure","query":"sale"}"#).unwrap();
    assert_eq!(args.outcome.as_deref(), Some("failure"));
    assert_eq!(args.query.as_deref(), Some("sale"));
    let args: ExportAuditLogArgs = serde_json::from_str("{}").unwrap();
    assert!(args.outcome.is_none() && args.query.is_none());
    let dto = AuditExportDto {
        csv: "\u{FEFF}id\n".into(),
        row_count: 1,
        generated_at: "2026-08-01T00:00:00.000Z".into(),
        requested_by: "user-1".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["row_count"], 1);
    assert_eq!(json["requested_by"], "user-1");
    assert!(json["csv"].as_str().unwrap().starts_with('\u{FEFF}'));
}

#[test]
fn csv_row_quotes_and_neutralises_formula_cells() {
    assert_eq!(
        csv_row(&["a\"b", "c,d", "plain"]),
        "\"a\"\"b\",\"c,d\",\"plain\""
    );
    assert_eq!(
        csv_row(&[
            "=2+5",
            " =2+5",
            "\t@SUM(A1)",
            "\u{1}+2",
            "-2",
            "|calc",
            "%calc",
            " plain",
            "",
        ]),
        "\"'=2+5\",\"' =2+5\",\"'\t@SUM(A1)\",\"'\u{1}+2\",\"'-2\",\"'|calc\",\"'%calc\",\" plain\",\"\""
    );
    assert_eq!(
        csv_row(&["+2", "@SUM(A1)", "   ", "\u{1}"]),
        "\"'+2\",\"'@SUM(A1)\",\"   \",\"'\u{1}\""
    );
    assert_eq!(csv_row(&["\u{a0}=2+5"]), "\"'\u{a0}=2+5\"");
    assert_eq!(csv_row(&["id-1", "", "user-1"]), "\"id-1\",\"\",\"user-1\"");
    assert_eq!(csv_row(&[]), "");
}

#[test]
fn audit_csv_is_bom_header_and_newest_first_rows() {
    assert_eq!(
        audit_csv(&[]),
        "\u{FEFF}id,created_at,user_id,action,target_type,target_id,outcome,details\n"
    );
    let mut absent = entry();
    absent.id = "a-2".into();
    absent.target_type = None;
    absent.target_id = None;
    absent.details = "=2+5".into();
    let csv = audit_csv(&[entry(), absent]);
    let mut lines = csv.lines();
    assert_eq!(
        lines.next().unwrap(),
        "\u{FEFF}id,created_at,user_id,action,target_type,target_id,outcome,details"
    );
    assert_eq!(
        lines.next().unwrap(),
        "\"a-1\",\"2026-08-01T00:00:00.000Z\",\"user-1\",\"sale.void\",\"sale\",\"s-1\",\"success\",\"{\"\"reason\"\":\"\"mistake\"\"}\""
    );
    assert_eq!(
        lines.next().unwrap(),
        "\"a-2\",\"2026-08-01T00:00:00.000Z\",\"user-1\",\"sale.void\",\"\",\"\",\"success\",\"'=2+5\""
    );
    assert!(lines.next().is_none());
    assert!(csv.ends_with('\n'));
}

#[test]
fn security_export_args_are_camel_case() {
    let args: ExportSecurityEventsArgs =
        serde_json::from_str(r#"{"actor":"system","dateFrom":"2026-08-01","dateTo":"2026-08-31"}"#)
            .unwrap();
    assert_eq!(args.actor.as_deref(), Some("system"));
    assert_eq!(args.date_from.as_deref(), Some("2026-08-01"));
    assert_eq!(args.date_to.as_deref(), Some("2026-08-31"));
    assert!(serde_json::from_str::<ExportSecurityEventsArgs>(r#"{"actor":42}"#).is_err());
}

#[test]
fn day_bound_inclusive_start_and_exclusive_end() {
    assert_eq!(
        normalize_day_bound("2026-01-31", false).unwrap(),
        "2026-01-31T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound("2026-01-31", true).unwrap(),
        "2026-02-01T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound(" 2026-12-31 ", true).unwrap(),
        "2027-01-01T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound("2024-02-29", true).unwrap(),
        "2024-03-01T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound("0000-01-01", false).unwrap(),
        "0000-01-01T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound("9999-12-31", false).unwrap(),
        "9999-12-31T00:00:00.000Z"
    );
}

#[test]
fn day_bound_refuses_garbage_and_out_of_range_years() {
    for bad in [
        "",
        "31-01-2026",
        "2026-13-01",
        "2026-02-30",
        "2026-02-29",
        "yesterday",
    ] {
        assert_eq!(
            normalize_day_bound(bad, false),
            Err(AuditInputError::Invalid(format!(
                "invalid date filter {bad:?}: expected YYYY-MM-DD"
            ))),
            "{bad:?} must refuse"
        );
    }
    for (day, end) in [
        ("9999-12-31", true),
        ("+10000-01-01", false),
        ("+10000-01-01", true),
        ("-0001-01-01", false),
        ("-0001-12-31", true),
    ] {
        assert_eq!(
            normalize_day_bound(day, end),
            Err(AuditInputError::Invalid(format!(
                "date out of range: {day:?}"
            ))),
            "{day} end={end} must refuse rather than invert the range"
        );
    }
    // The last representable day has no successor; pinned at the
    // parsed-day seam because no spelling of it survives the parser.
    for end in [true, false] {
        assert_eq!(
            normalize_parsed_day_bound("last-day", chrono::NaiveDate::MAX, end),
            Err(AuditInputError::Invalid(
                "date out of range: \"last-day\"".to_string()
            ))
        );
    }
}

#[test]
fn input_error_display_matches_the_bridge_invalid_arm() {
    let e = AuditInputError::Invalid("audit cursor requires both".to_string());
    assert_eq!(e.to_string(), "invalid request: audit cursor requires both");
    assert_eq!(e.clone(), e);
    assert!(format!("{e:?}").contains("Invalid"));
}

fn checkpoint() -> AuditReviewCheckpoint {
    AuditReviewCheckpoint {
        id: "cp-1".into(),
        store_id: "store-1".into(),
        reviewer_user_id: "user-1".into(),
        reviewed_at: "2026-08-02T00:00:00.000Z".into(),
        reviewed_through_created_at: "2026-08-01T12:00:00.000Z".into(),
        reviewed_through_id: "a-9".into(),
    }
}

#[test]
fn page_from_entries_maps_items_and_carries_total_and_has_more() {
    let page = AuditLogPageDto::from_entries(vec![entry()], 7, true);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, "a-1");
    assert_eq!(page.total, 7);
    assert!(page.has_more);
    let empty = AuditLogPageDto::from_entries(Vec::new(), 0, false);
    assert!(empty.items.is_empty());
    assert_eq!(empty.total, 0);
    assert!(!empty.has_more);
}

#[test]
fn review_cursor_is_checkpoint_mark_or_epoch() {
    let cp = checkpoint();
    assert_eq!(
        review_cursor(Some(&cp)),
        ("2026-08-01T12:00:00.000Z", "a-9")
    );
    assert_eq!(review_cursor(None), ("1970-01-01T00:00:00.000Z", ""));
}

#[test]
fn review_status_new_maps_checkpoint_and_count() {
    let status = AuditReviewStatusDto::new(Some(checkpoint()), 3);
    assert_eq!(status.unreviewed_count, 3);
    let dto = status.checkpoint.expect("checkpoint dto");
    assert_eq!(dto.id, "cp-1");
    assert_eq!(dto.reviewed_through_id, "a-9");
    let none = AuditReviewStatusDto::new(None, 5);
    assert!(none.checkpoint.is_none());
    assert_eq!(none.unreviewed_count, 5);
}

#[test]
fn build_review_checkpoint_normalizes_mark_and_stamps_identity() {
    let args = MarkAuditReviewedArgs {
        reviewed_through_created_at: "2026-08-01T14:00:00+02:00".into(),
        reviewed_through_id: "a-9".into(),
    };
    let cp = build_review_checkpoint(&args, "store-1", "user-1").unwrap();
    assert_eq!(cp.store_id, "store-1");
    assert_eq!(cp.reviewer_user_id, "user-1");
    assert_eq!(cp.reviewed_through_created_at, "2026-08-01T12:00:00.000Z");
    assert_eq!(cp.reviewed_through_id, "a-9");
    assert!(uuid::Uuid::parse_str(&cp.id).is_ok(), "{}", cp.id);
    assert!(
        chrono::DateTime::parse_from_rfc3339(&cp.reviewed_at).is_ok(),
        "{}",
        cp.reviewed_at
    );
    assert!(cp.reviewed_at.ends_with('Z'), "{}", cp.reviewed_at);
}

#[test]
fn build_review_checkpoint_refuses_the_same_marks_as_normalize() {
    for args in [
        MarkAuditReviewedArgs {
            reviewed_through_created_at: "2026-08-01T12:00:00.000Z".into(),
            reviewed_through_id: "  ".into(),
        },
        MarkAuditReviewedArgs {
            reviewed_through_created_at: "garbage".into(),
            reviewed_through_id: "a-9".into(),
        },
    ] {
        assert_eq!(
            build_review_checkpoint(&args, "store-1", "user-1"),
            Err(normalize_review_mark(&args).unwrap_err())
        );
    }
}

#[test]
fn export_details_and_handoff_entry_match_the_door_shapes() {
    assert_eq!(
        audit_export_details(&Some("success".to_string()), &Some("sale".to_string()), 1),
        r#"{"outcome":"success","query":"sale","row_count":1}"#
    );
    assert_eq!(
        audit_export_details(&None, &None, 0),
        r#"{"outcome":null,"query":null,"row_count":0}"#
    );
    assert_eq!(
        security_export_details(
            &Some("system".to_string()),
            &Some("2026-08-01".to_string()),
            &None,
            2
        ),
        r#"{"actions":"security","actor":"system","date_from":"2026-08-01","date_to":null,"row_count":2}"#
    );
    let handoff = system_export_entry("user-1".to_string(), "{\"row_count\":1}".to_string());
    assert_eq!(handoff.user_id, "user-1");
    assert_eq!(handoff.action, "system.export");
    assert_eq!(handoff.target_type.as_deref(), Some("audit"));
    assert_eq!(handoff.target_id, None);
    assert_eq!(handoff.details, "{\"row_count\":1}");
    assert_eq!(handoff.outcome, "success");
}

#[test]
fn export_dto_new_stamps_generation_time_and_count() {
    let dto = AuditExportDto::new("csv-body".to_string(), 4, "user-1".to_string());
    assert_eq!(dto.csv, "csv-body");
    assert_eq!(dto.row_count, 4);
    assert_eq!(dto.requested_by, "user-1");
    assert!(
        chrono::DateTime::parse_from_rfc3339(&dto.generated_at).is_ok(),
        "{}",
        dto.generated_at
    );
    assert!(dto.generated_at.ends_with('Z'), "{}", dto.generated_at);
}

#[test]
fn security_export_filters_normalize_days_and_exact_actor() {
    let args = ExportSecurityEventsArgs {
        actor: Some("system".into()),
        date_from: Some("2026-08-01".into()),
        date_to: Some("2026-08-05".into()),
    };
    let filters = normalize_security_export_filters(&args).unwrap();
    assert_eq!(filters.actor.as_deref(), Some("system"));
    assert_eq!(
        filters.created_after.as_deref(),
        Some("2026-08-01T00:00:00.000Z")
    );
    assert_eq!(
        filters.created_before.as_deref(),
        Some("2026-08-06T00:00:00.000Z")
    );
    let open = ExportSecurityEventsArgs {
        actor: Some("user-9".into()),
        date_from: None,
        date_to: None,
    };
    let filters = normalize_security_export_filters(&open).unwrap();
    assert_eq!(filters.actor.as_deref(), Some("user-9"));
    assert_eq!(filters.created_after, None);
    assert_eq!(filters.created_before, None);
    let none = ExportSecurityEventsArgs {
        actor: None,
        date_from: None,
        date_to: None,
    };
    assert_eq!(
        normalize_security_export_filters(&none).unwrap().actor,
        None
    );
}

#[test]
fn security_export_filters_refuse_bad_days_from_first() {
    let both_bad = ExportSecurityEventsArgs {
        actor: None,
        date_from: Some("garbage-from".into()),
        date_to: Some("garbage-to".into()),
    };
    assert_eq!(
        normalize_security_export_filters(&both_bad).unwrap_err(),
        AuditInputError::Invalid(
            "invalid date filter \"garbage-from\": expected YYYY-MM-DD".to_string()
        )
    );
    let bad_to = ExportSecurityEventsArgs {
        actor: None,
        date_from: Some("2026-08-01".into()),
        date_to: Some("garbage-to".into()),
    };
    assert_eq!(
        normalize_security_export_filters(&bad_to).unwrap_err(),
        AuditInputError::Invalid(
            "invalid date filter \"garbage-to\": expected YYYY-MM-DD".to_string()
        )
    );
}

#[test]
fn audit_tier_denial_names_the_current_tier() {
    assert_eq!(
        audit_tier_denial("Free"),
        "audit log requires the Premium plan or above (current tier: Free)"
    );
    assert_eq!(
        audit_tier_denial("1-Time Perpetual"),
        "audit log requires the Premium plan or above (current tier: 1-Time Perpetual)"
    );
}
