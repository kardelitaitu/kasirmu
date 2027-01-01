//! Tests for the PG user-create validation arms.
//!
//! Validation runs BEFORE the pool is touched, so a pool that can never
//! connect is the fixture: a refusal that regressed into a database call
//! would answer `Db`, not `Validation`, and a boundary value that
//! wrongly refused would answer `Validation`, not `Db`.

use super::*;

/// A pool pointed at a closed port: any real database call fails fast
/// with a connection-refused `Db` error.
fn dead_pool() -> Pool {
    use std::str::FromStr;
    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .unwrap();
    deadpool_postgres::Pool::builder(deadpool_postgres::Manager::new(
        config,
        tokio_postgres::NoTls,
    ))
    .max_size(1)
    .build()
    .unwrap()
}

/// Blank and over-long usernames/display names refuse as Validation
/// before any database work. The ceilings count CHARACTERS, not bytes:
/// 101 multibyte chars refuse exactly like 101 ASCII ones.
#[tokio::test]
async fn create_user_refuses_invalid_input_before_touching_the_pool() {
    let pool = dead_pool();
    let long_username = "u".repeat(101);
    let long_multibyte_username = "é".repeat(101);
    let long_display = "D".repeat(256);
    let cases: [(&str, &str); 5] = [
        ("   ", "Alice"),
        (long_username.as_str(), "Alice"),
        (long_multibyte_username.as_str(), "Alice"),
        ("alice", "   "),
        ("alice", long_display.as_str()),
    ];
    for (username, display_name) in cases {
        let err = create_user(
            &pool,
            "tenant-a",
            username,
            "pin-hash",
            display_name,
            "role-staff",
        )
        .await
        .expect_err("invalid input must be refused");
        assert!(
            matches!(err, PgError::Validation(_)),
            "username_len={} display_len={}: expected Validation, got {err:?}",
            username.chars().count(),
            display_name.chars().count()
        );
    }
}

/// Exactly AT the ceilings (100-char username, 255-char display name,
/// multibyte included) validation passes and the call proceeds to the
/// pool — proven by the dead pool answering `Db`, not `Validation`.
/// An off-by-one (`>=` for `>`) flips this arm.
#[tokio::test]
async fn create_user_at_the_length_ceilings_passes_validation() {
    let pool = dead_pool();
    let username = "é".repeat(100);
    let display_name = "D".repeat(255);
    let err = create_user(
        &pool,
        "tenant-a",
        &username,
        "pin-hash",
        &display_name,
        "role-staff",
    )
    .await
    .expect_err("the dead pool must fail the call after validation");
    assert!(
        matches!(err, PgError::Db(_)),
        "at-ceiling input must pass validation and reach the pool, got {err:?}"
    );
}

/// Twin of the SQLite door (`Store::create_user_in_tx` runs
/// `validate_identity_exact` on the trimmed/lowercased username): a
/// control character in the stored spelling must refuse as Validation
/// before the pool. The cloud arm used to check only empty/length, so
/// it minted a user the login door refuses and whose row then fails
/// the snapshot import canonical-identity check for the whole tenant.
/// Interior whitespace is part of the spelling on both doors and must
/// still pass validation (proven by the dead pool answering `Db`).
#[tokio::test]
async fn create_user_refuses_control_character_username_before_touching_the_pool() {
    let pool = dead_pool();
    for username in ["al\u{7}ice", "alice\nbob", "alice\tbob", "\u{0}alice"] {
        let err = create_user(
            &pool,
            "tenant-a",
            username,
            "pin-hash",
            "Alice",
            "role-staff",
        )
        .await
        .expect_err("control-character username must be refused");
        assert!(
            matches!(err, PgError::Validation(_)),
            "username {username:?}: expected Validation, got {err:?}"
        );
    }
    let err = create_user(
        &pool,
        "tenant-a",
        "alice bob",
        "pin-hash",
        "Alice",
        "role-staff",
    )
    .await
    .expect_err("the dead pool must fail the call after validation");
    assert!(
        matches!(err, PgError::Db(_)),
        "interior-whitespace username must pass validation and reach the pool, got {err:?}"
    );
}
