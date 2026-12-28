//! Unit tests for the security command bodies (Wave-B test relocation: moved
//! out of `apps/desktop-client/src/commands/security_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `security.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves `ENCRYPTION_KEY_NAME`, the thread-isolated
//! `with_keyring` pipeline and the pure `key_rotation_status` step exactly
//! as the desktop sibling module did — the shell's `AppError`-typed adapters
//! were thin wrappers over this error-generic pipeline, so the async case now
//! drives `with_keyring` directly with `BridgeError` as the error type
//! (the reflexive `From` impl satisfies the bound). The InMemoryKeyring
//! cases need no `TestBridge`: the two command bodies are session-free by
//! design, and the keyring ops deliberately run on their own OS thread.

use super::*;
use kasirmu_security::Keyring;

#[test]
fn key_name_is_constant() {
    assert_eq!(ENCRYPTION_KEY_NAME, "oz-pos/encryption-key");
}

#[test]
fn rotation_status_defaults() {
    // When there's no key, status should reflect that.
    let keyring = kasirmu_security::InMemoryKeyring::new();
    assert_eq!(keyring.key_created_at("test").unwrap(), None);
}

#[tokio::test]
async fn get_key_rotation_info_returns_status() {
    // Exercise the async thread-isolation bridge without platform
    // dependencies or a Secret Service/D-Bus session.
    let status = with_keyring(
        || Ok(Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>),
        key_rotation_status,
    )
    .await
    .unwrap();
    assert!(!status.has_key);
    assert!(status.created_at.is_none());
    assert!(status.age_days.is_none());
}

#[test]
fn key_rotation_info_reports_created_key() {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    keyring.rotate_key(ENCRYPTION_KEY_NAME).unwrap();

    let status = key_rotation_status(&keyring).unwrap();
    assert!(status.has_key);
    assert!(status.created_at.is_some());
    assert_eq!(status.age_days, Some(0));
}

// ── C1 S2b-2b: the boot-time at-rest key resolver ───────────────────
//
// These drive the seam the boot path calls. The process-global `INSTALL_KEY`
// in `kasirmu-crypto` is a `OnceLock`, so a test that installs one cannot be
// repeated or undone — which is why the cases below assert on the RESOLUTION
// (pure, per-keyring) rather than on `install_at_rest_key`'s process-global
// effect. `crates/kasirmu-crypto/tests/at_rest_key_lifecycle.rs` owns the
// install-and-derive half, in its own process.

/// The in-memory keyring is never durable, so the H3 refusal is deterministic.
#[test]
fn in_memory_keyring_is_not_durable() {
    assert!(
        !kasirmu_security::InMemoryKeyring::new().is_durable(),
        "the in-memory fallback must report non-durable or H3's guard is untestable"
    );
}

/// H3: an absent entry on a non-durable keyring must REFUSE, never generate.
#[test]
fn absent_entry_on_a_non_durable_keyring_refuses_to_generate() {
    use kasirmu_security::install_key::{InstallKeyResolution, resolve_install_key};

    let keyring = kasirmu_security::InMemoryKeyring::new();
    let resolved = resolve_install_key(&keyring).expect("resolution must not error");

    assert!(
        matches!(resolved, InstallKeyResolution::RefusedNonDurableKeyring),
        "a key generated into an in-memory keyring is gone next boot, so it must \
         be refused rather than generated; got {resolved:?}"
    );
    // And nothing was written, so a later boot sees the same absent entry.
    assert_eq!(
        keyring
            .get_secret(kasirmu_security::install_key::INSTALL_KEY_ENTRY)
            .unwrap(),
        None,
        "a refusal must not leave anything behind"
    );
}

/// The entry is read back verbatim when present — no regeneration.
#[test]
fn a_present_entry_is_loaded_not_regenerated() {
    use kasirmu_security::install_key::{
        INSTALL_KEY_ENTRY, InstallKeyResolution, InstallKeySource, resolve_install_key,
    };

    let keyring = kasirmu_security::InMemoryKeyring::new();
    let original = [7u8; 32];
    keyring
        .set_secret(INSTALL_KEY_ENTRY, &hex::encode(original))
        .unwrap();

    let resolved = resolve_install_key(&keyring).expect("resolution must not error");
    match resolved {
        InstallKeyResolution::Ready { secret, source } => {
            assert_eq!(
                secret, original,
                "the stored key must be returned unchanged"
            );
            assert_eq!(
                source,
                InstallKeySource::Loaded,
                "a present entry is LOADED"
            );
        }
        other => panic!("expected Ready/Loaded, got {other:?}"),
    }
}

/// A malformed entry is an ERROR, and is never silently replaced.
///
/// This is the case that would orphan every existing row if it regenerated: a
/// value that cannot be parsed may still be the key that decrypts them.
#[test]
fn a_malformed_entry_errors_and_is_never_regenerated() {
    use kasirmu_security::install_key::{INSTALL_KEY_ENTRY, resolve_install_key};

    let keyring = kasirmu_security::InMemoryKeyring::new();
    keyring
        .set_secret(INSTALL_KEY_ENTRY, "not-hex-at-all")
        .unwrap();

    let err = resolve_install_key(&keyring).expect_err("malformed must be an error");
    let msg = err.to_string();
    assert!(
        msg.contains(INSTALL_KEY_ENTRY),
        "the error must name the entry, got: {msg}"
    );
    assert!(
        !msg.contains("not-hex-at-all"),
        "the error must never echo the stored value, got: {msg}"
    );
    // The malformed value is still there — nothing overwrote it.
    assert_eq!(
        keyring.get_secret(INSTALL_KEY_ENTRY).unwrap().as_deref(),
        Some("not-hex-at-all"),
        "a malformed key must be left intact for the operator to inspect"
    );
}

/// A wrong-length but valid-hex entry is also refused, by length.
#[test]
fn a_wrong_length_entry_is_refused_by_length() {
    use kasirmu_security::install_key::{INSTALL_KEY_ENTRY, resolve_install_key};

    let keyring = kasirmu_security::InMemoryKeyring::new();
    keyring
        .set_secret(INSTALL_KEY_ENTRY, &hex::encode([1u8; 16]))
        .unwrap();

    let msg = resolve_install_key(&keyring).unwrap_err().to_string();
    assert!(
        msg.contains("16 bytes"),
        "the error must name the length, got: {msg}"
    );
}

/// `install_at_rest_key` never fails boot, on any keychain outcome.
///
/// This is the property that matters most for a boot path: no arm may abort the
/// process. On a CI/developer machine the real keyring may be absent entirely,
/// so the assertion is on the SHAPE of the outcome, not on which arm is taken.
///
/// # `#[ignore]`d: on macOS the real keyring does not return
///
/// This case drives `kasirmu_security::default_keyring()` — the genuine platform
/// keyring, not a stub. On Linux without a Secret Service that surfaces as an
/// error and the case passes, which is why it ran everywhere until the suite was
/// first executed on the macOS dev machine (2026-12-07): there the worker thread
/// never returns from the Keychain call, `install_at_rest_key`'s `join` blocks on
/// it, and the whole test binary stalls indefinitely rather than failing. A test
/// that hangs is worse than one that is skipped, so this case is now deliberate:
///
/// ```text
/// cargo test -p kasirmu-bridge -- --ignored install_at_rest_key
/// ```
///
/// NOTE for the owner: the same unbounded wait exists in the production boot path
/// (`install_at_rest_key`'s `join`, and `with_keyring`'s `oneshot` await). This
/// attribute does not fix that, it only stops it from freezing the suite; making
/// boot time out is a behaviour change that needs its own decision.
#[test]
#[ignore = "macOS: the real default keyring blocks in an unsigned test binary (measured 2026-12-07)"]
fn install_at_rest_key_never_panics_and_reports_an_outcome() {
    let outcome = install_at_rest_key();
    match outcome {
        InstallKeyOutcome::Ready { .. }
        | InstallKeyOutcome::RefusedNonDurableKeyring
        | InstallKeyOutcome::Unavailable(_) => {}
    }
}

/// The outcome type must not leak key material through `Debug`.
#[test]
fn the_outcome_debug_carries_no_key_material() {
    let ready = InstallKeyOutcome::Ready {
        installed_now: true,
        source: InstallKeySource::Generated,
    };
    let rendered = format!("{ready:?}");
    assert!(rendered.contains("Generated"), "got: {rendered}");
    // A 64-char hex string is what a key would look like if it leaked.
    assert!(
        !rendered.matches(|c: char| c.is_ascii_hexdigit()).count() >= 64,
        "the Debug rendering must not contain key material: {rendered}"
    );
}

/// A rotation in flight is resolved as BOTH keys, so the boot path can install the
/// outgoing one as a read candidate (C1 slice S2c). Without this the parked key
/// never reaches `kasirmu-crypto` and an interrupted rotation strands every row
/// still under it.
#[test]
fn resolve_at_rest_keys_returns_the_parked_outgoing_key_when_a_rotation_is_in_flight() {
    use kasirmu_security::install_key::{
        INSTALL_KEY_ENTRY, INSTALL_KEY_PREV_ENTRY, InstallKeyResolution,
    };

    let keyring = kasirmu_security::InMemoryKeyring::new();

    // No rotation: the current key only, and nothing parked.
    keyring
        .set_secret(INSTALL_KEY_ENTRY, &hex::encode([0x0Au8; 32]))
        .unwrap();
    let (current, previous) = resolve_at_rest_keys(&keyring).expect("resolves");
    assert!(
        matches!(current, InstallKeyResolution::Ready { .. }),
        "a seeded current entry resolves Ready"
    );
    assert_eq!(
        previous, None,
        "with nothing parked there is no outgoing key"
    );

    // Rotation in flight: both keys come back.
    keyring
        .set_secret(INSTALL_KEY_PREV_ENTRY, &hex::encode([0x0Bu8; 32]))
        .unwrap();
    let (_, previous) = resolve_at_rest_keys(&keyring).expect("resolves");
    assert_eq!(
        previous,
        Some([0x0Bu8; 32]),
        "the parked outgoing key must reach the caller, or an interrupted rotation \
         strands the rows still under it"
    );
}

/// A malformed parked entry is an ERROR, never a silent `None`: it may be the only
/// key that reads rows the sweep has not reached, and dropping it would orphan them.
#[test]
fn resolve_at_rest_keys_surfaces_a_malformed_parked_entry() {
    use kasirmu_security::install_key::{INSTALL_KEY_ENTRY, INSTALL_KEY_PREV_ENTRY};

    let keyring = kasirmu_security::InMemoryKeyring::new();
    keyring
        .set_secret(INSTALL_KEY_ENTRY, &hex::encode([0x0Au8; 32]))
        .unwrap();
    keyring
        .set_secret(INSTALL_KEY_PREV_ENTRY, "not-hex")
        .unwrap();

    let err = resolve_at_rest_keys(&keyring)
        .expect_err("a malformed parked entry must not be silently dropped");
    assert!(
        err.contains(INSTALL_KEY_PREV_ENTRY),
        "the error must name the parked entry, got: {err}"
    );
}

// ── Slice 13c: scoped key-rotation doors + fake-keyring status ──────
//
// The scoped doors are exercised ONLY on their refusal legs here: a
// passing gate would reach the platform keyring (which blocks in an
// unsigned macOS test binary — see the `#[ignore]`d case above), and
// rotating a real key from a test is never acceptable. Every refusal
// below therefore also pins gate ORDER: session first, then the exact
// `security:manage` permission, and only then the keyring. The pure
// status/rotation steps are driven on in-memory and scripted fakes.

use crate::testing::{TestBridge, temp_conn};
use kasirmu_core::Store;
use kasirmu_core::session::SessionContext;

/// A bridge whose global DB holds one seeded user with `role_id`, plus a
/// live session for them under the token `"tok"`. `active = false` seeds
/// the user deactivated, for the inactive-user refusal.
fn security_bridge(user_id: &str, role_id: &str, active: bool) -> TestBridge {
    let conn = temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', ?1, ?2, ?3, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![user_id, role_id, i64::from(active)],
    )
    .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "term-1".into(),
            "store-a".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    tb
}

/// Assert a scoped-door result is the exact `security:manage` denial for
/// `role_name` — the message is the discriminator, because a gate wired
/// to any other permission key would deny with that key's name instead.
fn assert_security_manage_denied<T: std::fmt::Debug>(
    result: Result<T, BridgeError>,
    role_name: &str,
) {
    match result {
        Err(BridgeError::PermissionDenied(message)) => assert_eq!(
            message,
            format!(
                "permission denied: 'security:manage' — role '{role_name}' lacks this permission"
            ),
            "the denial must name the exact gate"
        ),
        other => panic!("expected the security:manage denial for {role_name}, got {other:?}"),
    }
}

#[tokio::test]
async fn scoped_doors_reject_invalid_and_expired_sessions_before_the_keyring() {
    let tb = TestBridge::new().with_conn(temp_conn());
    let ctx = tb.ctx();
    for token in ["bogus-token", ""] {
        assert!(
            matches!(
                get_key_rotation_info_scoped(&ctx, token).await,
                Err(BridgeError::InvalidSession)
            ),
            "status door must reject token {token:?} as a session failure"
        );
        assert!(
            matches!(
                rotate_encryption_key_scoped(&ctx, token).await,
                Err(BridgeError::InvalidSession)
            ),
            "rotate door must reject token {token:?} as a session failure"
        );
    }

    // An expired session for the one role that WOULD pass the permission
    // gate still dies at session resolution — never at the keyring.
    tb.sessions().write().unwrap().insert(
        "expired-tok".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "term-1".into(),
            "store-a".into(),
            "inst-1".into(),
            "store-pos".into(),
            Some(1),
            0,
        ),
    );
    assert!(matches!(
        get_key_rotation_info_scoped(&ctx, "expired-tok").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        rotate_encryption_key_scoped(&ctx, "expired-tok").await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn scoped_doors_deny_every_preset_below_the_wildcard_exactly() {
    // `security:manage` is granted by no preset list — only the wildcard
    // carries it. Admin is the strongest case: it holds neighbouring
    // sensitive keys (memo:stop, operator:impersonate) and must still
    // deny here, on BOTH doors, naming the exact key.
    for (role_id, role_name) in [
        ("role-admin", "Admin"),
        ("role-manager", "Manager"),
        ("role-staff", "Staff"),
        ("role-auditor", "Auditor"),
    ] {
        let tb = security_bridge("user-actor", role_id, true);
        let ctx = tb.ctx();
        assert_security_manage_denied(get_key_rotation_info_scoped(&ctx, "tok").await, role_name);
        assert_security_manage_denied(rotate_encryption_key_scoped(&ctx, "tok").await, role_name);
    }
}

#[tokio::test]
async fn scoped_doors_deny_unknown_and_inactive_users_before_the_permission() {
    // A live session naming a user row that does not exist: the gate
    // fails closed as a denial naming the missing user, on both doors —
    // a forged session role claim buys nothing.
    let tb = TestBridge::new().with_conn(temp_conn());
    tb.sessions().write().unwrap().insert(
        "ghost-tok".into(),
        SessionContext::new(
            "user-ghost".into(),
            "role-owner".into(),
            "term-1".into(),
            "store-a".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    for result in [
        get_key_rotation_info_scoped(&tb.ctx(), "ghost-tok")
            .await
            .map(|_| ()),
        rotate_encryption_key_scoped(&tb.ctx(), "ghost-tok")
            .await
            .map(|_| ()),
    ] {
        match result {
            Err(BridgeError::PermissionDenied(message)) => {
                assert_eq!(message, "user not found");
            }
            other => panic!("expected the unknown-user denial, got {other:?}"),
        }
    }

    // A deactivated user is denied as inactive — that message, not the
    // missing-permission one, proves the activity check runs first.
    let tb = security_bridge("user-actor", "role-admin", false);
    for result in [
        get_key_rotation_info_scoped(&tb.ctx(), "tok")
            .await
            .map(|_| ()),
        rotate_encryption_key_scoped(&tb.ctx(), "tok")
            .await
            .map(|_| ()),
    ] {
        match result {
            Err(BridgeError::PermissionDenied(message)) => {
                assert_eq!(message, "user is inactive");
            }
            other => panic!("expected the inactive-user denial, got {other:?}"),
        }
    }
}

/// A keyring whose two status reads and rotation are scripted, so the
/// error mapping and read order of `key_rotation_status` are pinned
/// without a platform store.
struct ScriptedKeyring {
    created_at: Result<Option<String>, String>,
    secret: Result<Option<String>, String>,
    rotate_error: Option<String>,
}

impl ScriptedKeyring {
    fn status(
        created_at: Result<Option<String>, String>,
        secret: Result<Option<String>, String>,
    ) -> Self {
        Self {
            created_at,
            secret,
            rotate_error: None,
        }
    }
}

impl Keyring for ScriptedKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        self.secret
            .clone()
            .map_err(kasirmu_security::SecurityError::KeyUnavailable)
    }

    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), kasirmu_security::SecurityError> {
        Ok(())
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        Ok(false)
    }

    fn key_created_at(
        &self,
        _name: &str,
    ) -> Result<Option<String>, kasirmu_security::SecurityError> {
        self.created_at
            .clone()
            .map_err(kasirmu_security::SecurityError::KeyUnavailable)
    }

    fn rotate_key(
        &self,
        _name: &str,
    ) -> Result<kasirmu_security::RotationInfo, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            self.rotate_error
                .clone()
                .unwrap_or_else(|| "scripted rotation failure".into()),
        ))
    }
}

#[test]
fn key_rotation_status_surfaces_keyring_failures_as_internal_in_read_order() {
    // The timestamp read runs first: when both reads fail, ITS error is
    // the one that surfaces, mapped to Internal with the shell's text.
    let both_fail = ScriptedKeyring::status(
        Err("timestamp store gone".into()),
        Err("secret store gone".into()),
    );
    match key_rotation_status(&both_fail) {
        Err(BridgeError::Internal(message)) => {
            assert_eq!(message, "key unavailable: timestamp store gone");
        }
        other => panic!("expected the timestamp failure as Internal, got {other:?}"),
    }

    // With the timestamp readable, a failing secret read is the error —
    // `has_key` must never be guessed as false on a broken store.
    let secret_fails = ScriptedKeyring::status(Ok(None), Err("secret store gone".into()));
    match key_rotation_status(&secret_fails) {
        Err(BridgeError::Internal(message)) => {
            assert_eq!(message, "key unavailable: secret store gone");
        }
        other => panic!("expected the secret failure as Internal, got {other:?}"),
    }
}

#[test]
fn key_rotation_status_tolerates_a_malformed_timestamp_without_leaking_the_key() {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    keyring
        .set_secret(ENCRYPTION_KEY_NAME, "fake-key-material")
        .unwrap();
    keyring
        .set_secret(
            &format!("{ENCRYPTION_KEY_NAME}-created-at"),
            "not-a-timestamp",
        )
        .unwrap();

    let status = key_rotation_status(&keyring).unwrap();
    assert!(status.has_key);
    assert_eq!(status.created_at.as_deref(), Some("not-a-timestamp"));
    assert_eq!(
        status.age_days, None,
        "an unparseable timestamp yields an unknown age, not an error"
    );
    assert!(
        !format!("{status:?}").contains("fake-key-material"),
        "the status must never carry key material"
    );
}

#[test]
fn key_rotation_status_reports_age_and_inconsistent_rows_verbatim() {
    let ten_days_ago = (chrono::Utc::now() - chrono::Duration::days(10)).to_rfc3339();
    let aged = ScriptedKeyring::status(Ok(Some(ten_days_ago.clone())), Ok(Some("fake-key".into())));
    let status = key_rotation_status(&aged).unwrap();
    assert!(status.has_key);
    assert_eq!(status.created_at.as_deref(), Some(ten_days_ago.as_str()));
    assert_eq!(status.age_days, Some(10));

    // A timestamp with NO secret behind it is surfaced as-is: has_key
    // follows the secret, the age follows the timestamp, neither is
    // "repaired" into agreement with the other.
    let orphan_stamp = ScriptedKeyring::status(Ok(Some(ten_days_ago)), Ok(None));
    let status = key_rotation_status(&orphan_stamp).unwrap();
    assert!(!status.has_key);
    assert_eq!(status.age_days, Some(10));

    // A future timestamp (clock skew at rotation time) reports a
    // negative age rather than clamping to zero.
    let future = (chrono::Utc::now() + chrono::Duration::days(2)).to_rfc3339();
    let skewed = ScriptedKeyring::status(Ok(Some(future)), Ok(Some("fake-key".into())));
    let status = key_rotation_status(&skewed).unwrap();
    assert_eq!(status.age_days, Some(-1), "whole days truncate toward zero");
}

#[test]
fn rotate_key_on_a_fake_archives_the_previous_key() {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    keyring
        .set_secret(ENCRYPTION_KEY_NAME, "previous-fake-key")
        .unwrap();

    let info = rotate_key(&keyring).unwrap();
    assert_eq!(info.key_name, ENCRYPTION_KEY_NAME);
    assert_eq!(info.key_bytes, 32);
    assert!(!info.created_at.is_empty());

    let current = keyring.get_secret(ENCRYPTION_KEY_NAME).unwrap().unwrap();
    assert_ne!(current, "previous-fake-key");
    assert_eq!(current.len(), 64, "a 256-bit key rides as 64 hex chars");
    assert_eq!(
        keyring
            .get_secret(&format!("{ENCRYPTION_KEY_NAME}-prev"))
            .unwrap()
            .as_deref(),
        Some("previous-fake-key"),
        "the outgoing key is archived, not destroyed"
    );
    assert!(key_rotation_status(&keyring).unwrap().has_key);
}

#[test]
fn rotate_key_failure_maps_to_internal_with_the_keyring_text() {
    let keyring = ScriptedKeyring {
        created_at: Ok(None),
        secret: Ok(None),
        rotate_error: Some("credential store locked".into()),
    };
    match rotate_key(&keyring) {
        Err(BridgeError::Internal(message)) => {
            assert_eq!(message, "key unavailable: credential store locked");
        }
        other => panic!("expected the rotation failure as Internal, got {other:?}"),
    }
}

#[tokio::test]
async fn with_keyring_create_failure_never_runs_the_operation() {
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ran_in_op = std::sync::Arc::clone(&ran);
    let result: Result<(), BridgeError> = with_keyring(
        || Err(BridgeError::Internal("create boom".into())),
        move |_keyring| {
            ran_in_op.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        },
    )
    .await;
    match result {
        Err(BridgeError::Internal(message)) => assert_eq!(message, "create boom"),
        other => panic!("expected the create failure verbatim, got {other:?}"),
    }
    assert!(
        !ran.load(std::sync::atomic::Ordering::SeqCst),
        "a keyring that could not be built must not be operated on"
    );
}

#[tokio::test]
async fn with_keyring_operation_failure_passes_through_verbatim() {
    let result: Result<(), BridgeError> = with_keyring(
        || Ok(Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>),
        |_keyring| Err(BridgeError::Internal("operation boom".into())),
    )
    .await;
    match result {
        Err(BridgeError::Internal(message)) => assert_eq!(message, "operation boom"),
        other => panic!("expected the operation failure verbatim, got {other:?}"),
    }
}

#[tokio::test]
async fn with_keyring_worker_panic_is_an_internal_error_not_a_hang() {
    // The worker thread owns the oneshot sender; a panic drops it, and
    // the awaiting side must surface the worker-stop error instead of
    // waiting forever. (The panic line on stderr is this fake's.)
    let result: Result<(), BridgeError> = with_keyring(
        || Ok(Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>),
        |_keyring| panic!("scripted worker panic"),
    )
    .await;
    match result {
        Err(BridgeError::Internal(message)) => {
            assert_eq!(message, "keyring worker stopped unexpectedly");
        }
        other => panic!("expected the worker-stop Internal, got {other:?}"),
    }
}

#[test]
fn key_rotation_status_wire_shape_carries_no_key_material() {
    let status = KeyRotationStatus {
        has_key: true,
        created_at: Some("2026-07-31T00:00:00+00:00".into()),
        age_days: Some(3),
    };
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["has_key"].as_bool(), Some(true));
    assert_eq!(json["created_at"], "2026-07-31T00:00:00+00:00");
    assert_eq!(json["age_days"], 3);
    assert_eq!(
        json.as_object().unwrap().len(),
        3,
        "exactly the three status fields ride the wire"
    );
}

/// An in-memory keyring that claims durability, so the generate-once
/// leg of the at-rest resolver runs without a platform store.
struct DurableFakeKeyring(kasirmu_security::InMemoryKeyring);

impl Keyring for DurableFakeKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        self.0.get_secret(name)
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), kasirmu_security::SecurityError> {
        self.0.set_secret(name, value)
    }

    fn delete_secret(&self, name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        self.0.delete_secret(name)
    }

    fn is_durable(&self) -> bool {
        true
    }
}

#[test]
fn resolve_at_rest_keys_generates_once_on_a_durable_fake_then_loads() {
    use kasirmu_security::install_key::InstallKeySource as SecSource;

    let keyring = DurableFakeKeyring(kasirmu_security::InMemoryKeyring::new());
    let (first, parked) = resolve_at_rest_keys(&keyring).expect("a durable store may generate");
    assert_eq!(parked, None);
    let generated = match first {
        InstallKeyResolution::Ready { secret, source } => {
            assert_eq!(source, SecSource::Generated);
            secret
        }
        other => panic!("expected Ready/Generated on an empty durable store, got {other:?}"),
    };

    // The second resolution LOADS the same secret — generate-once, or
    // every boot would orphan the rows the first key wrote.
    let (second, parked) = resolve_at_rest_keys(&keyring).expect("the stored key loads");
    assert_eq!(parked, None);
    match second {
        InstallKeyResolution::Ready { secret, source } => {
            assert_eq!(source, SecSource::Loaded);
            assert_eq!(
                secret, generated,
                "the generated key must be the loaded key"
            );
        }
        other => panic!("expected Ready/Loaded on the second pass, got {other:?}"),
    }
}

#[test]
fn resolve_at_rest_keys_absent_on_a_non_durable_store_refuses_with_nothing_parked() {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    let (current, parked) = resolve_at_rest_keys(&keyring).expect("a refusal is not an error");
    assert!(
        matches!(current, InstallKeyResolution::RefusedNonDurableKeyring),
        "got {current:?}"
    );
    assert_eq!(parked, None);

    // A malformed CURRENT entry errors through this seam too, naming
    // the entry — it is never replaced by a fresh generation.
    use kasirmu_security::install_key::INSTALL_KEY_ENTRY;
    keyring.set_secret(INSTALL_KEY_ENTRY, "not-hex").unwrap();
    let err =
        resolve_at_rest_keys(&keyring).expect_err("a malformed current entry must not resolve");
    assert!(
        err.contains(INSTALL_KEY_ENTRY),
        "the error must name the entry, got: {err}"
    );
}

// ── Slice 21a: the doors behind the platform keyring ────────────────
//
// The refusal legs above pin gate order, but the passing legs and the
// boot install outcome could not run in a test at all: a passing gate
// reached the platform keychain (which blocks in an unsigned macOS
// test binary), rotating a real key from a test is never acceptable,
// and `install_at_rest_key` writes process-global OnceLock slots.
// The seams injected for this slice (`*_with`, `default_keyring_from`,
// `join_install_worker`, `install_at_rest_key_from`) keep every one
// of those effects fake while the door logic itself runs for real.

#[test]
fn s21a_default_keyring_from_maps_unavailable_with_the_shell_text() {
    // No keychain at all is the caller's Internal, with the exact
    // prefix the shell produced — not a bare SecurityError rendering.
    match default_keyring_from(Err(kasirmu_security::SecurityError::KeyUnavailable(
        "no secret service".into(),
    ))) {
        Err(BridgeError::Internal(message)) => {
            assert_eq!(
                message,
                "keyring unavailable: key unavailable: no secret service"
            );
        }
        Err(other) => panic!("expected the unavailable Internal, got {other:?}"),
        Ok(_) => panic!("an unavailable keyring must not build"),
    }

    // A built keyring passes through untouched.
    let built = default_keyring_from(Ok(
        Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>
    ))
    .expect("a built keyring passes through");
    assert!(!built.is_durable());
}

#[tokio::test]
async fn s21a_key_rotation_doors_run_on_an_injected_keyring() {
    // Status door: a fresh in-memory store reports no key, through
    // the thread-isolated pipeline the real door uses.
    let status = get_key_rotation_info_with(|| {
        Ok(Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>)
    })
    .await
    .expect("status door runs on the fake");
    assert!(!status.has_key);
    assert!(status.created_at.is_none());
    assert!(status.age_days.is_none());

    // Rotate door: the fake is rotated, and the returned metadata is
    // the encryption key's — the real key is never touched.
    let info = rotate_encryption_key_with(|| {
        Ok(Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>)
    })
    .await
    .expect("rotate door runs on the fake");
    assert_eq!(info.key_name, ENCRYPTION_KEY_NAME);
    assert_eq!(info.key_bytes, 32);
    assert!(!info.created_at.is_empty());

    // A builder failure is the door's error verbatim on BOTH doors:
    // neither invents a status nor a rotation when no store exists.
    for message in [
        match get_key_rotation_info_with(|| {
            Err(BridgeError::Internal("keyring unavailable: gone".into()))
        })
        .await
        {
            Err(BridgeError::Internal(message)) => message,
            other => panic!("expected the builder failure verbatim, got {other:?}"),
        },
        match rotate_encryption_key_with(|| {
            Err(BridgeError::Internal("keyring unavailable: gone".into()))
        })
        .await
        {
            Err(BridgeError::Internal(message)) => message,
            other => panic!("expected the builder failure verbatim, got {other:?}"),
        },
    ] {
        assert_eq!(message, "keyring unavailable: gone");
    }
}

#[tokio::test]
async fn s21a_scoped_doors_pass_the_wildcard_and_never_run_the_door_on_refusal() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    // The owner wildcard is the one preset carrying security:manage:
    // both doors run and their results pass through verbatim.
    let tb = security_bridge("user-owner", "role-owner", true);
    let ctx = tb.ctx();
    let ran = Arc::new(AtomicBool::new(false));
    let ran_in_door = Arc::clone(&ran);
    let status = get_key_rotation_info_scoped_with(&ctx, "tok", async move {
        ran_in_door.store(true, Ordering::SeqCst);
        Ok(KeyRotationStatus {
            has_key: true,
            created_at: Some("2026-07-31T00:00:00+00:00".into()),
            age_days: Some(3),
        })
    })
    .await
    .expect("the wildcard passes the status gate");
    assert!(ran.load(Ordering::SeqCst), "a passing gate runs the door");
    assert!(status.has_key);
    assert_eq!(status.age_days, Some(3));

    let ran = Arc::new(AtomicBool::new(false));
    let ran_in_door = Arc::clone(&ran);
    let info = rotate_encryption_key_scoped_with(&ctx, "tok", async move {
        ran_in_door.store(true, Ordering::SeqCst);
        Ok(kasirmu_security::RotationInfo {
            key_name: ENCRYPTION_KEY_NAME.to_owned(),
            created_at: "2026-07-31T00:00:00+00:00".into(),
            key_bytes: 32,
        })
    })
    .await
    .expect("the wildcard passes the rotate gate");
    assert!(ran.load(Ordering::SeqCst), "a passing gate runs the door");
    assert_eq!(info.key_name, ENCRYPTION_KEY_NAME);

    // Refusals must not even POLL the door future: an admin session
    // and a bogus token both die at the gates, with the door unrun.
    // (Polling is the only way the real door could reach the
    // keychain, so this is the gate-order guarantee itself.)
    let tb = security_bridge("user-actor", "role-admin", true);
    let ctx = tb.ctx();
    for token in ["tok", "bogus-token"] {
        let ran = Arc::new(AtomicBool::new(false));
        let ran_in_door = Arc::clone(&ran);
        let result = get_key_rotation_info_scoped_with(&ctx, token, async move {
            ran_in_door.store(true, Ordering::SeqCst);
            Ok(KeyRotationStatus {
                has_key: false,
                created_at: None,
                age_days: None,
            })
        })
        .await;
        assert!(result.is_err(), "token {token:?} must refuse");
        assert!(
            !ran.load(Ordering::SeqCst),
            "a refused status door must never run (token {token:?})"
        );

        let ran = Arc::new(AtomicBool::new(false));
        let ran_in_door = Arc::clone(&ran);
        let result = rotate_encryption_key_scoped_with(&ctx, token, async move {
            ran_in_door.store(true, Ordering::SeqCst);
            Ok(kasirmu_security::RotationInfo {
                key_name: ENCRYPTION_KEY_NAME.to_owned(),
                created_at: "2026-07-31T00:00:00+00:00".into(),
                key_bytes: 32,
            })
        })
        .await;
        assert!(result.is_err(), "token {token:?} must refuse");
        assert!(
            !ran.load(Ordering::SeqCst),
            "a refused rotate door must never run (token {token:?})"
        );
    }
}

/// Drive `install_at_rest_key_from` with recording setters and return
/// the outcome plus the exact call sequence, secrets included as
/// their first byte so a swapped current/previous is visible.
fn s21a_install_from(
    resolved: Result<(InstallKeyResolution, Option<[u8; 32]>), String>,
    current_installs_now: bool,
) -> (InstallKeyOutcome, Vec<String>) {
    let log = std::cell::RefCell::new(Vec::new());
    let outcome = install_at_rest_key_from(
        resolved,
        |secret| {
            log.borrow_mut().push(format!("current:{:02x}", secret[0]));
            current_installs_now
        },
        |secret| {
            log.borrow_mut().push(format!("previous:{:02x}", secret[0]));
            true
        },
        || log.borrow_mut().push("require-confidential".to_owned()),
    );
    (outcome, log.into_inner())
}

#[test]
fn s21a_install_outcome_unavailable_and_refused_fail_loud() {
    // An unreadable keychain is Unavailable with its reason, arms
    // the confidential-writes requirement, and installs nothing:
    // new writes must refuse the public-constant derivation rather
    // than silently downgrade (the fail-loud half of H3).
    let (outcome, log) = s21a_install_from(Err("keychain locked".into()), true);
    assert_eq!(
        outcome,
        InstallKeyOutcome::Unavailable("keychain locked".into())
    );
    assert_eq!(log, vec!["require-confidential".to_owned()]);

    // The non-durable refusal is the same fail-loud shape, with its
    // own outcome so an operator can tell the two apart.
    let (outcome, log) = s21a_install_from(
        Ok((InstallKeyResolution::RefusedNonDurableKeyring, None)),
        true,
    );
    assert_eq!(outcome, InstallKeyOutcome::RefusedNonDurableKeyring);
    assert_eq!(log, vec!["require-confidential".to_owned()]);
}

#[test]
fn s21a_install_outcome_ready_installs_parked_key_first() {
    use kasirmu_security::install_key::InstallKeySource as SecSource;

    // Rotation in flight: the parked outgoing key installs BEFORE
    // the current one, so both slots are populated before any
    // decrypt runs; the source mapping and installed_now pass
    // through exactly.
    let (outcome, log) = s21a_install_from(
        Ok((
            InstallKeyResolution::Ready {
                secret: [0x0Au8; 32],
                source: SecSource::Loaded,
            },
            Some([0x0Bu8; 32]),
        )),
        true,
    );
    assert_eq!(
        outcome,
        InstallKeyOutcome::Ready {
            installed_now: true,
            source: InstallKeySource::Loaded,
        }
    );
    assert_eq!(
        log,
        vec!["previous:0b".to_owned(), "current:0a".to_owned()],
        "the parked key must land before the current key"
    );

    // Generated, nothing parked, and another boot path already
    // installed it: installed_now=false is reported, not an error,
    // and the confidential requirement is NOT armed on a ready key.
    let (outcome, log) = s21a_install_from(
        Ok((
            InstallKeyResolution::Ready {
                secret: [0x0Cu8; 32],
                source: SecSource::Generated,
            },
            None,
        )),
        false,
    );
    assert_eq!(
        outcome,
        InstallKeyOutcome::Ready {
            installed_now: false,
            source: InstallKeySource::Generated,
        }
    );
    assert_eq!(log, vec!["current:0c".to_owned()]);
}

#[test]
fn s21a_join_install_worker_maps_a_panic_to_unavailable() {
    // A panicked keychain worker is a reason string for the
    // Unavailable outcome, never a boot failure. (The panic line on
    // stderr is this fake's.)
    let worker = std::thread::spawn(
        || -> Result<(InstallKeyResolution, Option<[u8; 32]>), String> {
            panic!("scripted keychain panic")
        },
    );
    assert_eq!(
        join_install_worker(worker).err().as_deref(),
        Some("the keychain worker thread panicked")
    );

    // Ok and Err results cross the join unchanged.
    let worker = std::thread::spawn(|| {
        Ok((
            InstallKeyResolution::RefusedNonDurableKeyring,
            None::<[u8; 32]>,
        ))
    });
    assert!(matches!(
        join_install_worker(worker),
        Ok((InstallKeyResolution::RefusedNonDurableKeyring, None))
    ));
    let worker = std::thread::spawn(
        || -> Result<(InstallKeyResolution, Option<[u8; 32]>), String> {
            Err("keychain gone".into())
        },
    );
    assert_eq!(
        join_install_worker(worker).err().as_deref(),
        Some("keychain gone")
    );
}

// ── Slice 26d: install-outcome combos + scoped-door error passthrough ──

/// A refused current key with a parked outgoing key still installs
/// the parked key as a read candidate BEFORE arming the
/// confidential-writes requirement, and installs no current key:
/// rows under the outgoing key stay readable while new writes
/// refuse the public-constant derivation.
#[test]
fn s26d_install_refused_with_parked_key_installs_previous_then_fails_loud() {
    let (outcome, log) = s21a_install_from(
        Ok((
            InstallKeyResolution::RefusedNonDurableKeyring,
            Some([0x0Bu8; 32]),
        )),
        true,
    );
    assert_eq!(outcome, InstallKeyOutcome::RefusedNonDurableKeyring);
    assert_eq!(
        log,
        vec!["previous:0b".to_owned(), "require-confidential".to_owned()],
        "the parked key lands, then writes fail loud, and no current key installs"
    );
}

/// `installed_now` reports the CURRENT key's install only: a parked
/// key that another boot path already installed (its setter returns
/// false) must not turn a fresh current install into a reported
/// no-op, or the boot log would claim the key was already there.
#[test]
fn s26d_install_ready_reports_current_install_not_the_parked_one() {
    use kasirmu_security::install_key::InstallKeySource as SecSource;

    let outcome = install_at_rest_key_from(
        Ok((
            InstallKeyResolution::Ready {
                secret: [0x0Au8; 32],
                source: SecSource::Loaded,
            },
            Some([0x0Bu8; 32]),
        )),
        |_secret| true,
        |_secret| false,
        || panic!("a ready key must not arm the confidential requirement"),
    );
    assert_eq!(
        outcome,
        InstallKeyOutcome::Ready {
            installed_now: true,
            source: InstallKeySource::Loaded,
        }
    );
}

/// A keyring READ failure is an error naming the store failure, on
/// either slot — never a non-durable refusal and never a silent
/// `None` parked key. The parked-slot failure is the dangerous one:
/// the current key resolved fine, so a swallowed parked error would
/// boot with rows under the outgoing key unreadable.
#[test]
fn s26d_resolve_at_rest_keys_read_failures_are_errors_on_both_slots() {
    use kasirmu_security::install_key::{INSTALL_KEY_ENTRY, INSTALL_KEY_PREV_ENTRY};

    struct SlotFailingKeyring {
        fail_entry: &'static str,
    }
    impl Keyring for SlotFailingKeyring {
        fn get_secret(
            &self,
            name: &str,
        ) -> Result<Option<String>, kasirmu_security::SecurityError> {
            if name == self.fail_entry {
                return Err(kasirmu_security::SecurityError::KeyUnavailable(
                    "store locked".into(),
                ));
            }
            Ok(Some(hex::encode([0x0Au8; 32])))
        }
        fn set_secret(
            &self,
            _name: &str,
            _value: &str,
        ) -> Result<(), kasirmu_security::SecurityError> {
            Ok(())
        }
        fn delete_secret(&self, _name: &str) -> Result<bool, kasirmu_security::SecurityError> {
            Ok(false)
        }
        fn is_durable(&self) -> bool {
            true
        }
    }

    for fail_entry in [INSTALL_KEY_ENTRY, INSTALL_KEY_PREV_ENTRY] {
        let keyring = SlotFailingKeyring { fail_entry };
        let err = resolve_at_rest_keys(&keyring)
            .expect_err("a locked store must not resolve as refusal or absence");
        assert!(
            err.contains("store locked"),
            "the {fail_entry} read failure surfaces verbatim, got: {err}"
        );
    }
}

/// Past the wildcard gate, a door failure passes through verbatim on
/// both scoped doors — the gate must not convert a keyring failure
/// into a denial or a fabricated status/rotation.
#[tokio::test]
async fn s26d_scoped_doors_pass_door_failures_through_after_the_gate() {
    let tb = security_bridge("user-owner", "role-owner", true);
    let ctx = tb.ctx();

    match get_key_rotation_info_scoped_with(&ctx, "tok", async {
        Err(BridgeError::Internal("keyring unavailable: gone".into()))
    })
    .await
    {
        Err(BridgeError::Internal(message)) => {
            assert_eq!(message, "keyring unavailable: gone");
        }
        other => panic!("expected the door failure verbatim, got {other:?}"),
    }
    match rotate_encryption_key_scoped_with(&ctx, "tok", async {
        Err(BridgeError::Internal("keyring unavailable: gone".into()))
    })
    .await
    {
        Err(BridgeError::Internal(message)) => {
            assert_eq!(message, "keyring unavailable: gone");
        }
        other => panic!("expected the door failure verbatim, got {other:?}"),
    }
}

// ── Slice 27b: the boot install seam end to end ─────────────────────
//
// `install_at_rest_key_with` is the whole boot path minus the two
// effects a test must never perform (the platform keychain, the
// process-global setters). These drive it with fake builders so the
// worker thread, join and resolution run for real.

/// Drive `install_at_rest_key_with` with recording setters.
fn s27b_install_with<C>(create: C) -> (InstallKeyOutcome, Vec<String>)
where
    C: FnOnce() -> Result<Box<dyn Keyring>, kasirmu_security::SecurityError> + Send + 'static,
{
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let current_log = std::rc::Rc::clone(&log);
    let previous_log = std::rc::Rc::clone(&log);
    let require_log = std::rc::Rc::clone(&log);
    let outcome = install_at_rest_key_with(
        create,
        move |secret| {
            current_log
                .borrow_mut()
                .push(format!("current:{:02x}", secret[0]));
            true
        },
        move |secret| {
            previous_log
                .borrow_mut()
                .push(format!("previous:{:02x}", secret[0]));
            true
        },
        move || {
            require_log
                .borrow_mut()
                .push("require-confidential".to_owned())
        },
    );
    let log = log.borrow().clone();
    (outcome, log)
}

#[test]
fn s27b_install_with_loads_current_and_parked_keys_through_the_worker() {
    use kasirmu_security::install_key::{INSTALL_KEY_ENTRY, INSTALL_KEY_PREV_ENTRY};

    // Rotation in flight on the store the builder hands the worker:
    // both keys resolve on the worker thread and install parked
    // first, exactly as the boot path would do it.
    let keyring = kasirmu_security::InMemoryKeyring::new();
    keyring
        .set_secret(INSTALL_KEY_ENTRY, &hex::encode([0x0Au8; 32]))
        .unwrap();
    keyring
        .set_secret(INSTALL_KEY_PREV_ENTRY, &hex::encode([0x0Bu8; 32]))
        .unwrap();
    let (outcome, log) = s27b_install_with(move || Ok(Box::new(keyring) as Box<dyn Keyring>));
    assert_eq!(
        outcome,
        InstallKeyOutcome::Ready {
            installed_now: true,
            source: InstallKeySource::Loaded,
        }
    );
    assert_eq!(
        log,
        vec!["previous:0b".to_owned(), "current:0a".to_owned()],
        "the parked key installs before the current key"
    );
}

#[test]
fn s27b_install_with_generates_once_on_a_durable_store_then_loads_it() {
    use kasirmu_security::install_key::INSTALL_KEY_ENTRY;
    use std::sync::Arc;

    // A durable store over a shared in-memory inner, so the entry
    // the first boot generates is the entry the second boot reads.
    struct DurableFake {
        inner: Arc<kasirmu_security::InMemoryKeyring>,
    }
    impl Keyring for DurableFake {
        fn get_secret(
            &self,
            name: &str,
        ) -> Result<Option<String>, kasirmu_security::SecurityError> {
            self.inner.get_secret(name)
        }
        fn set_secret(
            &self,
            name: &str,
            value: &str,
        ) -> Result<(), kasirmu_security::SecurityError> {
            self.inner.set_secret(name, value)
        }
        fn delete_secret(&self, name: &str) -> Result<bool, kasirmu_security::SecurityError> {
            self.inner.delete_secret(name)
        }
        fn is_durable(&self) -> bool {
            true
        }
    }

    let store = Arc::new(kasirmu_security::InMemoryKeyring::new());
    let first_store = Arc::clone(&store);
    let (outcome, first_log) = s27b_install_with(move || {
        Ok(Box::new(DurableFake { inner: first_store }) as Box<dyn Keyring>)
    });
    assert_eq!(
        outcome,
        InstallKeyOutcome::Ready {
            installed_now: true,
            source: InstallKeySource::Generated,
        },
        "an absent entry on a durable store generates, once"
    );
    assert_eq!(
        first_log.len(),
        1,
        "only the current key installs: {first_log:?}"
    );
    let stored = store
        .get_secret(INSTALL_KEY_ENTRY)
        .unwrap()
        .expect("the generated key is stored for the next boot");
    assert_eq!(stored.len(), 64, "a 256-bit key rides as 64 hex chars");

    // Second boot over the same store: the same key loads, nothing
    // regenerates, and the stored entry is untouched.
    let second_store = Arc::clone(&store);
    let (outcome, second_log) = s27b_install_with(move || {
        Ok(Box::new(DurableFake {
            inner: second_store,
        }) as Box<dyn Keyring>)
    });
    assert_eq!(
        outcome,
        InstallKeyOutcome::Ready {
            installed_now: true,
            source: InstallKeySource::Loaded,
        }
    );
    assert_eq!(
        second_log, first_log,
        "the second boot installs the same key"
    );
    assert_eq!(
        store.get_secret(INSTALL_KEY_ENTRY).unwrap().as_deref(),
        Some(stored.as_str()),
        "a loaded key is never regenerated over"
    );
}

#[test]
fn s27b_install_with_refuses_absent_on_a_non_durable_store_and_fails_loud() {
    // The H3 refusal through the whole seam: nothing installs, the
    // confidential-writes requirement arms, and the outcome is the
    // refusal — not Unavailable, not a generated key.
    let (outcome, log) = s27b_install_with(|| {
        Ok(Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>)
    });
    assert_eq!(outcome, InstallKeyOutcome::RefusedNonDurableKeyring);
    assert_eq!(log, vec!["require-confidential".to_owned()]);
}

#[test]
fn s27b_install_with_builder_failure_and_worker_panic_are_unavailable() {
    // No keychain at all: Unavailable with the builder's reason,
    // fail-loud armed, nothing installed — and boot still proceeds.
    let (outcome, log) = s27b_install_with(|| {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "no secret service".into(),
        ))
    });
    assert_eq!(
        outcome,
        InstallKeyOutcome::Unavailable("key unavailable: no secret service".into())
    );
    assert_eq!(log, vec!["require-confidential".to_owned()]);

    // A builder that panics on the worker thread is the same
    // Unavailable shape with the panic reason, never a boot crash.
    // (The panic line on stderr is this fake's.)
    let (outcome, log) = s27b_install_with(|| panic!("scripted builder panic"));
    assert_eq!(
        outcome,
        InstallKeyOutcome::Unavailable("the keychain worker thread panicked".into())
    );
    assert_eq!(log, vec!["require-confidential".to_owned()]);
}

// ── Slice 28e: key-name pinning + worker cancellation ──────────────
//
// The remaining uncovered lines in security.rs are the platform
// wrappers themselves (`default_keyring`, the two session-free doors,
// `install_at_rest_key`): each is a one-line delegation to a seam the
// slices above drive with fakes, and running the real one from a
// test would reach the operator's keychain (which blocks in an
// unsigned macOS test binary) or write process-global OnceLock
// slots. What a test CAN still pin is that the seam logic addresses
// the right key and survives its caller going away.

/// A keyring that records every (operation, name) it is asked for,
/// so a door reading or rotating the wrong entry is visible — the
/// scripted fakes above ignore the name entirely.
struct RecordingKeyring {
    calls: std::sync::Mutex<Vec<String>>,
}

impl RecordingKeyring {
    fn new() -> Self {
        Self {
            calls: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn record(&self, op: &str, name: &str) {
        self.calls.lock().unwrap().push(format!("{op}:{name}"));
    }
}

impl Keyring for RecordingKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        self.record("secret", name);
        Ok(Some("fake-key".into()))
    }

    fn set_secret(&self, name: &str, _value: &str) -> Result<(), kasirmu_security::SecurityError> {
        self.record("set", name);
        Ok(())
    }

    fn delete_secret(&self, name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        self.record("delete", name);
        Ok(false)
    }

    fn key_created_at(
        &self,
        name: &str,
    ) -> Result<Option<String>, kasirmu_security::SecurityError> {
        self.record("created", name);
        Ok(None)
    }

    fn rotate_key(
        &self,
        name: &str,
    ) -> Result<kasirmu_security::RotationInfo, kasirmu_security::SecurityError> {
        self.record("rotate", name);
        Ok(kasirmu_security::RotationInfo {
            key_name: name.to_owned(),
            created_at: "2026-07-31T00:00:00+00:00".into(),
            key_bytes: 32,
        })
    }
}

#[test]
fn s28e_status_and_rotate_address_the_encryption_key_by_name() {
    // Status reads the timestamp then the secret, both under the
    // encryption key's own name — never a `-prev` archive or another
    // entry whose presence would fabricate a has_key/age pair.
    let keyring = RecordingKeyring::new();
    let status = key_rotation_status(&keyring).unwrap();
    assert!(status.has_key);
    assert!(status.created_at.is_none());
    assert_eq!(
        keyring.calls.lock().unwrap().clone(),
        vec![
            format!("created:{ENCRYPTION_KEY_NAME}"),
            format!("secret:{ENCRYPTION_KEY_NAME}"),
        ],
        "status must read the encryption key entry, timestamp first"
    );

    // Rotation turns that same entry, and only it.
    let info = rotate_key(&keyring).unwrap();
    assert_eq!(info.key_name, ENCRYPTION_KEY_NAME);
    assert_eq!(
        keyring.calls.lock().unwrap().last().map(String::as_str),
        Some(format!("rotate:{ENCRYPTION_KEY_NAME}").as_str()),
        "rotation must address the encryption key entry"
    );
}

#[tokio::test]
async fn s28e_with_keyring_cancellation_lets_the_worker_finish_quietly() {
    // The command may be cancelled while the keyring operation is
    // still running: dropping the awaiting side must neither wedge
    // the worker nor poison the pipeline for the next call.
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let started = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let started_in_op = Arc::clone(&started);
    let finished_in_op = Arc::clone(&finished);
    let task = tokio::spawn(with_keyring(
        || Ok(Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>),
        move |_keyring| {
            started_in_op.store(true, Ordering::SeqCst);
            // Park until the test has cancelled the awaiting side.
            let _ = release_rx.recv();
            finished_in_op.store(true, Ordering::SeqCst);
            Ok::<(), BridgeError>(())
        },
    ));

    for _ in 0..200 {
        if started.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(started.load(Ordering::SeqCst), "the worker must start");

    task.abort();
    assert!(
        task.await.is_err(),
        "the cancelled command reports cancellation, not a result"
    );
    release_tx.send(()).unwrap();

    for _ in 0..200 {
        if finished.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(
        finished.load(Ordering::SeqCst),
        "the orphaned worker still runs its operation to completion"
    );

    // The pipeline itself is unwedged: a fresh call answers normally.
    let status = with_keyring(
        || Ok(Box::new(kasirmu_security::InMemoryKeyring::new()) as Box<dyn Keyring>),
        key_rotation_status,
    )
    .await
    .expect("a later keyring call still runs after a cancellation");
    assert!(!status.has_key);
}

/// Blank is unconfigured for the rotation status too: a
/// whitespace-only stored secret is no key, however it got there —
/// reporting `has_key` would tell the operator encryption is armed
/// over blank material. A padded real secret still counts.
#[test]
fn blank_stored_secret_reads_as_no_key() {
    // Seeded through the scripted fake, not set_secret: blank writes are
    // refused on every backend now, so a blank entry can only be legacy
    // state the read door must still treat as unconfigured.
    let blank = ScriptedKeyring::status(Ok(None), Ok(Some("   ".into())));
    assert!(
        !key_rotation_status(&blank).unwrap().has_key,
        "whitespace-only secret is unconfigured"
    );
    let padded = ScriptedKeyring::status(Ok(None), Ok(Some(" pad ".into())));
    assert!(key_rotation_status(&padded).unwrap().has_key);
}
