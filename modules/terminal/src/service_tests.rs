use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

#[test]
fn get_terminal_delegates_to_repository() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, last_seen_at, metadata, created_at, updated_at)
         VALUES ('t-1', 'POS-1', 'dev-1', 's3cret', 1, '2026-01-02T03:04:05Z', '{\"version\":2}', '2025-06-07T08:09:10Z', '2026-03-04T05:06:07Z')",
        [],
    )
    .unwrap();
    let t = TerminalService::get_terminal(&conn, "t-1")
        .unwrap()
        .unwrap();
    // The facade is a passthrough: every projected field reaches the
    // caller exactly as the repository read it, secret included — a
    // facade that dropped or rewrote a field would present a
    // different terminal than the one stored.
    assert_eq!(t.id, "t-1");
    assert_eq!(t.name, "POS-1");
    assert_eq!(t.device_id, "dev-1");
    assert_eq!(t.terminal_secret.as_deref(), Some("s3cret"));
    assert!(t.is_active);
    assert_eq!(t.last_seen_at.as_deref(), Some("2026-01-02T03:04:05Z"));
    assert_eq!(t.metadata.as_deref(), Some("{\"version\":2}"));
    assert_eq!(t.created_at, "2025-06-07T08:09:10Z");
    assert_eq!(t.updated_at, "2026-03-04T05:06:07Z");
}

#[test]
fn get_terminal_missing_returns_none() {
    let conn = fresh();
    assert!(
        TerminalService::get_terminal(&conn, "nope")
            .unwrap()
            .is_none()
    );
}

/// The service facade must propagate repository refusals, never
/// soften them to `Ok(None)`: a blank id or a stored blank device
/// identity resolving as "no such terminal" would hide the shared
/// blank-identity row from every caller checking for a refusal,
/// and a future caller treating `None` as "safe to provision"
/// would mint over it.
#[test]
fn get_terminal_propagates_identity_refusals() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES ('t-blank-device', 'POS', '', 'shared-secret', 1)",
        [],
    )
    .unwrap();

    let err = TerminalService::get_terminal(&conn, "").unwrap_err();
    assert!(
        matches!(err, TerminalError::Validation { field, .. } if field == "id"),
        "blank id: expected Validation on id, got {err:?}"
    );
    let err = TerminalService::get_terminal(&conn, "t-blank-device").unwrap_err();
    assert!(
        matches!(err, TerminalError::Validation { field, .. } if field == "device_id"),
        "stored blank device_id: expected Validation on device_id, got {err:?}"
    );
}
