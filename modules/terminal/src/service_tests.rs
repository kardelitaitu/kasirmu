use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

#[test]
fn get_terminal_delegates_to_repository() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, is_active) VALUES ('t-1', 'POS-1', 'dev-1', 1)",
        [],
    )
    .unwrap();
    let t = TerminalService::get_terminal(&conn, "t-1")
        .unwrap()
        .unwrap();
    assert_eq!(t.name, "POS-1");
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
