use super::*;
use crate::migrations;
use rusqlite::Connection;

fn setup_db() -> Connection {
    // O-T01: snapshot clone (~3 ms) rather than a 68-migration replay (~305 ms).
    migrations::fresh_db()
}

#[test]
fn get_all_returns_empty_for_new_user() {
    let conn = setup_db();
    let prefs = UserPreferences::get_all(&conn, "user-1").unwrap();
    assert!(prefs.is_empty());
}

#[test]
fn set_batch_stores_and_retrieves_preferences() {
    let conn = setup_db();
    let user_id = "user-1";

    UserPreferences::set_batch(
        &conn,
        user_id,
        &[
            ("card_size".into(), "large".into()),
            ("font_size".into(), "14".into()),
        ],
    )
    .unwrap();

    let prefs = UserPreferences::get_all(&conn, user_id).unwrap();
    assert_eq!(prefs.len(), 2);
    assert_eq!(prefs.get("card_size").unwrap(), "large");
    assert_eq!(prefs.get("font_size").unwrap(), "14");
}

#[test]
fn set_batch_upserts_existing_keys() {
    let conn = setup_db();
    let user_id = "user-1";

    // Insert initial preferences.
    UserPreferences::set_batch(&conn, user_id, &[("theme".into(), "dark".into())]).unwrap();

    // Update the same key.
    UserPreferences::set_batch(&conn, user_id, &[("theme".into(), "light".into())]).unwrap();

    let prefs = UserPreferences::get_all(&conn, user_id).unwrap();
    assert_eq!(prefs.len(), 1);
    assert_eq!(prefs.get("theme").unwrap(), "light");
}

#[test]
fn preferences_are_scoped_per_user() {
    let conn = setup_db();

    UserPreferences::set_batch(&conn, "user-a", &[("lang".into(), "en".into())]).unwrap();

    UserPreferences::set_batch(&conn, "user-b", &[("lang".into(), "id".into())]).unwrap();

    let prefs_a = UserPreferences::get_all(&conn, "user-a").unwrap();
    let prefs_b = UserPreferences::get_all(&conn, "user-b").unwrap();
    assert_eq!(prefs_a.get("lang").unwrap(), "en");
    assert_eq!(prefs_b.get("lang").unwrap(), "id");
}

#[test]
fn set_batch_empty_is_noop() {
    let conn = setup_db();
    let result = UserPreferences::set_batch(&conn, "user-1", &[]);
    assert!(result.is_ok(), "empty batch should not error");
    let prefs = UserPreferences::get_all(&conn, "user-1").unwrap();
    assert!(prefs.is_empty());
}

#[test]
fn set_batch_mixes_inserts_and_updates_in_one_call() {
    // The realistic save: a settings screen submits the whole form, so
    // one batch carries keys that already exist alongside brand-new
    // ones. Both arms of the UPSERT run in the same transaction.
    let conn = setup_db();
    UserPreferences::set_batch(
        &conn,
        "user-1",
        &[
            ("card_size".into(), "large".into()),
            ("theme".into(), "dark".into()),
        ],
    )
    .unwrap();

    UserPreferences::set_batch(
        &conn,
        "user-1",
        &[
            ("theme".into(), "light".into()),  // update
            ("locale".into(), "id-ID".into()), // insert
        ],
    )
    .unwrap();

    let prefs = UserPreferences::get_all(&conn, "user-1").unwrap();
    assert_eq!(prefs.len(), 3, "one update, one insert, one untouched");
    assert_eq!(prefs.get("theme").unwrap(), "light");
    assert_eq!(prefs.get("locale").unwrap(), "id-ID");
    assert_eq!(prefs.get("card_size").unwrap(), "large");
}

#[test]
fn set_batch_with_a_duplicate_key_in_one_batch_keeps_the_last_value() {
    // A merged preference map can carry the same key twice. ON CONFLICT
    // DO UPDATE makes this last-write-wins rather than an error, and the
    // row count must stay at one.
    let conn = setup_db();
    UserPreferences::set_batch(
        &conn,
        "user-1",
        &[
            ("font_size".into(), "12".into()),
            ("font_size".into(), "18".into()),
        ],
    )
    .unwrap();

    let prefs = UserPreferences::get_all(&conn, "user-1").unwrap();
    assert_eq!(prefs.len(), 1, "the duplicate must update, not add a row");
    assert_eq!(prefs.get("font_size").unwrap(), "18");
}

#[test]
fn set_batch_refuses_more_than_64_entries_and_writes_nothing() {
    // The largest legitimate UI batch is the restaurant receipt save
    // (14 keys); 64 leaves generous headroom while bounding the write.
    let conn = setup_db();
    let prefs: Vec<(String, String)> = (0..65).map(|i| (format!("key_{i}"), "v".into())).collect();
    let err = UserPreferences::set_batch(&conn, "user-1", &prefs)
        .expect_err("a 65-entry batch must be refused");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "user_preferences"),
        "refusal must be a validation error, got {err:?}"
    );
    assert!(
        UserPreferences::get_all(&conn, "user-1")
            .unwrap()
            .is_empty(),
        "a refused batch must write nothing"
    );
}

#[test]
fn set_batch_refuses_empty_and_overlong_keys_and_writes_nothing() {
    // Legitimate keys are short identifiers (longest today:
    // `resto_rcpt_thousands_sep`, 24 bytes); 128 bytes is the cap.
    let conn = setup_db();
    for key in [String::default(), "k".repeat(129)] {
        let err = UserPreferences::set_batch(&conn, "user-1", &[(key, "v".into())])
            .expect_err("an empty or overlong key must be refused");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "user_preferences"),
            "refusal must be a validation error, got {err:?}"
        );
    }
    assert!(
        UserPreferences::get_all(&conn, "user-1")
            .unwrap()
            .is_empty(),
        "refused batches must write nothing"
    );
}

#[test]
fn set_batch_refuses_an_oversize_value_and_writes_nothing() {
    // The largest legitimate value is the restaurant receipt logo: a
    // data URL for an image the UI caps at 2 MiB, ~2.8 MB encoded.
    // 4 MiB per value covers it with headroom.
    let conn = setup_db();
    let err = UserPreferences::set_batch(
        &conn,
        "user-1",
        &[("resto_rcpt_logo".into(), "x".repeat(4 * 1024 * 1024 + 1))],
    )
    .expect_err("a value over 4 MiB must be refused");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "user_preferences"),
        "refusal must be a validation error, got {err:?}"
    );
    assert!(
        UserPreferences::get_all(&conn, "user-1")
            .unwrap()
            .is_empty(),
        "a refused batch must write nothing"
    );
}

#[test]
fn set_batch_refuses_a_batch_over_the_total_size_cap_and_writes_nothing() {
    // Count and per-value caps alone still allow 64 x 4 MiB in one
    // call; the 8 MiB total bounds the whole write.
    let conn = setup_db();
    let prefs: Vec<(String, String)> = (0..3)
        .map(|i| (format!("blob_{i}"), "x".repeat(3 * 1024 * 1024)))
        .collect();
    let err = UserPreferences::set_batch(&conn, "user-1", &prefs)
        .expect_err("a 9 MiB batch must be refused");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "user_preferences"),
        "refusal must be a validation error, got {err:?}"
    );
    assert!(
        UserPreferences::get_all(&conn, "user-1")
            .unwrap()
            .is_empty(),
        "a refused batch must write nothing"
    );
}

#[test]
fn set_batch_accepts_the_largest_legitimate_ui_batch() {
    // The restaurant receipt save: 14 keys, one carrying a logo data
    // URL for a 2 MiB image (~2.8 MB encoded). Caps must not break it.
    let conn = setup_db();
    let mut prefs: Vec<(String, String)> = [
        "resto_rcpt_header_title",
        "resto_rcpt_header_line1",
        "resto_rcpt_header_line2",
        "resto_rcpt_font_size",
        "resto_rcpt_show_code",
        "resto_rcpt_show_dt",
        "resto_rcpt_show_staff",
        "resto_rcpt_show_footer",
        "resto_rcpt_show_item_notes",
        "resto_rcpt_thousands_sep",
        "resto_rcpt_show_decimals",
        "resto_rcpt_tax_rate",
        "resto_rcpt_logo_pos",
    ]
    .iter()
    .map(|k| ((*k).into(), "v".into()))
    .collect();
    prefs.push(("resto_rcpt_logo".into(), "x".repeat(2_800_000)));
    UserPreferences::set_batch(&conn, "user-1", &prefs).unwrap();
    let got = UserPreferences::get_all(&conn, "user-1").unwrap();
    assert_eq!(got.len(), 14);
    assert_eq!(got["resto_rcpt_logo"].len(), 2_800_000);
}

#[test]
fn set_batch_accepts_entries_exactly_at_the_caps() {
    let conn = setup_db();
    let mut prefs: Vec<(String, String)> =
        (0..63).map(|i| (format!("key_{i}"), "v".into())).collect();
    prefs.push(("k".repeat(128), "x".repeat(4 * 1024 * 1024)));
    UserPreferences::set_batch(&conn, "user-1", &prefs).unwrap();
    assert_eq!(UserPreferences::get_all(&conn, "user-1").unwrap().len(), 64);
}
