use super::*;
use crate::keychain_status::ERR_SEC_ITEM_NOT_FOUND;
use crate::test_helpers::{CredentialGuard, set_and_verify, unique_test_name};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

fn test_keyring() -> MacOsKeychain {
    MacOsKeychain::new().expect("failed to create keyring")
}

// ── Fake backend ─────────────────────────────────────────────────────
//
// The real keychain is environment-bound: without a GUI session (for
// example over SSH) the login keychain cannot prompt to unlock and
// writes fail with errSecInteractionNotAllowed ("User interaction is
// not allowed"), so the real-keychain tests below are ignored and this
// fake carries the logic coverage instead. It reproduces the one
// behaviour the `Keyring` layer depends on: a missing item is reported
// as an error carrying `errSecItemNotFound`, never as an empty success.

#[derive(Default)]
struct FakeState {
    entries: HashMap<(String, String), Vec<u8>>,
    forced_error: Option<BackendError>,
}

/// In-memory [`GenericPasswordBackend`] with an injectable failure.
#[derive(Clone, Default)]
struct FakeBackend {
    state: Arc<Mutex<FakeState>>,
}

impl FakeBackend {
    /// Make every subsequent operation fail with `code` / `message`
    /// until [`FakeBackend::clear_failure`] is called.
    fn fail_with(&self, code: i32, message: &str) {
        self.state.lock().unwrap().forced_error = Some(BackendError::new(code, message.to_owned()));
    }

    fn clear_failure(&self) {
        self.state.lock().unwrap().forced_error = None;
    }

    /// Plant raw bytes under `(SERVICE, account)`, bypassing the
    /// `Keyring` layer (e.g. bytes that are not valid UTF-8).
    fn seed(&self, account: &str, bytes: Vec<u8>) {
        self.state
            .lock()
            .unwrap()
            .entries
            .insert((SERVICE.to_owned(), account.to_owned()), bytes);
    }

    fn contains(&self, service: &str, account: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .entries
            .contains_key(&(service.to_owned(), account.to_owned()))
    }
}

impl GenericPasswordBackend for FakeBackend {
    fn get_generic_password(&self, service: &str, account: &str) -> Result<Vec<u8>, BackendError> {
        let state = self.state.lock().unwrap();
        if let Some(e) = &state.forced_error {
            return Err(e.clone());
        }
        state
            .entries
            .get(&(service.to_owned(), account.to_owned()))
            .cloned()
            .ok_or_else(|| BackendError::new(ERR_SEC_ITEM_NOT_FOUND, "item not found".into()))
    }

    fn set_generic_password(
        &self,
        service: &str,
        account: &str,
        value: &[u8],
    ) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        if let Some(e) = &state.forced_error {
            return Err(e.clone());
        }
        state
            .entries
            .insert((service.to_owned(), account.to_owned()), value.to_vec());
        Ok(())
    }

    fn delete_generic_password(&self, service: &str, account: &str) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        if let Some(e) = &state.forced_error {
            return Err(e.clone());
        }
        match state
            .entries
            .remove(&(service.to_owned(), account.to_owned()))
        {
            Some(_) => Ok(()),
            None => Err(BackendError::new(
                ERR_SEC_ITEM_NOT_FOUND,
                "item not found".into(),
            )),
        }
    }
}

fn fake_keyring() -> (MacOsKeychain, FakeBackend) {
    let fake = FakeBackend::default();
    let keyring = MacOsKeychain::with_backend(Box::new(fake.clone()));
    (keyring, fake)
}

/// Extract the `KeyUnavailable` message, failing on any other outcome.
fn key_unavailable_message<T: std::fmt::Debug>(result: Result<T, SecurityError>) -> String {
    match result {
        Err(SecurityError::KeyUnavailable(message)) => message,
        other => panic!("expected KeyUnavailable, got {other:?}"),
    }
}

// ── Fake-backed logic tests (run in every environment) ──────────────

#[test]
fn fake_roundtrip() {
    let (k, fake) = fake_keyring();
    let name = unique_test_name("oz-pos-test-macos-roundtrip");

    assert_eq!(k.get_secret(&name).unwrap(), None);

    set_and_verify(&k, &name, "s3kr3t!");

    // The entry must land under the production service name, addressed
    // by the secret name as account — a drifted service would orphan
    // every previously stored secret.
    assert!(fake.contains("OZ-POS", &name), "stored under OZ-POS");
    assert!(!fake.contains("oz-pos", &name), "service is case-exact");

    assert!(k.delete_secret(&name).unwrap());
    assert_eq!(k.get_secret(&name).unwrap(), None);
}

#[test]
fn fake_delete_nonexistent_returns_false() {
    let (k, _fake) = fake_keyring();
    let name = unique_test_name("oz-pos-test-nonexistent-del-mac");
    assert!(!k.delete_secret(&name).unwrap());
}

#[test]
fn fake_overwrite_existing() {
    let (k, _fake) = fake_keyring();
    let name = unique_test_name("oz-pos-test-overwrite-mac");

    set_and_verify(&k, &name, "first");
    set_and_verify(&k, &name, "second");
    assert_eq!(k.get_secret(&name).unwrap().as_deref(), Some("second"));
}

/// A genuine backend failure must surface as an error, never be
/// downgraded to absence. Includes errSecInteractionNotAllowed
/// (-25308, the locked-keychain-over-SSH failure) and -12800 (the
/// SEC-1 prefix trap).
#[test]
fn fake_get_genuine_failure_is_not_absence() {
    for code in [-25308, -12800, -25293] {
        let (k, fake) = fake_keyring();
        fake.fail_with(code, "backend refused");
        let message = key_unavailable_message(k.get_secret("some-key"));
        assert_eq!(message, "get_generic_password failed: backend refused");
    }
}

/// Same refusal discipline on delete: a genuine failure is not
/// "already gone".
#[test]
fn fake_delete_genuine_failure_is_not_already_gone() {
    for code in [-25308, -12800] {
        let (k, fake) = fake_keyring();
        fake.seed("some-key", b"value".to_vec());
        fake.fail_with(code, "backend refused");
        let message = key_unavailable_message(k.delete_secret("some-key"));
        assert_eq!(message, "delete_generic_password failed: backend refused");

        // And the entry must still be there once the failure clears.
        fake.clear_failure();
        assert_eq!(k.get_secret("some-key").unwrap().as_deref(), Some("value"));
    }
}

/// A failed write propagates and stores nothing — a later read must
/// not observe a value the caller was told failed to save.
#[test]
fn fake_set_failure_propagates_and_stores_nothing() {
    let (k, fake) = fake_keyring();
    fake.fail_with(-25308, "User interaction is not allowed.");
    let message = key_unavailable_message(k.set_secret("some-key", "value"));
    assert_eq!(
        message,
        "set_generic_password failed: User interaction is not allowed."
    );

    fake.clear_failure();
    assert_eq!(k.get_secret("some-key").unwrap(), None);
}

/// Bytes in the keychain that are not valid UTF-8 are refused, not
/// lossy-decoded into a different secret.
#[test]
fn fake_get_non_utf8_is_refused() {
    let (k, fake) = fake_keyring();
    fake.seed("corrupt-key", vec![0xff, 0xfe, 0xfd]);
    let message = key_unavailable_message(k.get_secret("corrupt-key"));
    assert!(
        message.starts_with("keychain password not valid UTF-8: "),
        "unexpected message: {message}"
    );
}

/// The default `rotate_key` staging runs over the seam: the old value
/// is archived, the new value is a 256-bit hex key, and no staging
/// slot is left behind.
#[test]
fn fake_rotate_key_archives_and_cleans_staging() {
    let (k, fake) = fake_keyring();
    k.set_secret("rotate-me", "old-value").unwrap();

    let info = k.rotate_key("rotate-me").unwrap();
    assert_eq!(info.key_name, "rotate-me");
    assert_eq!(info.key_bytes, 32);

    let current = k.get_secret("rotate-me").unwrap().unwrap();
    assert_eq!(current.len(), 64, "256-bit key as hex");
    assert!(current.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(current, "old-value");
    assert_eq!(
        k.get_secret("rotate-me-prev").unwrap().as_deref(),
        Some("old-value")
    );
    assert!(!fake.contains(SERVICE, "rotate-me-staging"));
    assert!(!fake.contains(SERVICE, "rotate-me-staging-created-at"));
    assert_eq!(
        k.key_created_at("rotate-me").unwrap().as_deref(),
        Some(info.created_at.as_str())
    );
}

/// Constructing the production keyring must not touch the keychain,
/// and it must claim durability (C1 hazard H3 opt-in).
#[test]
fn production_default_is_durable() {
    let k = test_keyring();
    assert!(k.is_durable());

    let (fake_backed, _fake) = fake_keyring();
    assert!(fake_backed.is_durable());
}

// ── Real-keychain tests (GUI session with an unlocked keychain) ─────
//
// Ignored by default, mirroring the Linux backend's D-Bus-bound tests:
// without a GUI session the login keychain cannot prompt to unlock, so
// `set_generic_password` fails with errSecInteractionNotAllowed ("User
// interaction is not allowed") — measured over SSH, where the
// roundtrip and overwrite tests fail while delete-of-absent passes.
// The fake-backed tests above pin the same assertions plus the refusal
// paths; run these explicitly (`--ignored`) in a GUI session to verify
// the thin Security-framework forwarding itself.

#[test]
#[ignore = "requires an unlocked login keychain in a GUI session; over SSH writes fail with errSecInteractionNotAllowed"]
fn macos_roundtrip() {
    let k = test_keyring();
    let name = unique_test_name("oz-pos-test-macos-roundtrip");
    let _guard = CredentialGuard::new(name.clone(), &k);

    assert_eq!(k.get_secret(&name).unwrap(), None);

    set_and_verify(&k, &name, "s3kr3t!");

    assert!(k.delete_secret(&name).unwrap());
    assert_eq!(k.get_secret(&name).unwrap(), None);
}

#[test]
#[ignore = "requires an unlocked login keychain in a GUI session; over SSH writes fail with errSecInteractionNotAllowed"]
fn macos_delete_nonexistent_returns_false() {
    let k = test_keyring();
    let name = unique_test_name("oz-pos-test-nonexistent-del-mac");
    let _guard = CredentialGuard::new(name.clone(), &k);
    assert!(!k.delete_secret(&name).unwrap());
}

#[test]
#[ignore = "requires an unlocked login keychain in a GUI session; over SSH writes fail with errSecInteractionNotAllowed"]
fn macos_overwrite_existing() {
    let k = test_keyring();
    let name = unique_test_name("oz-pos-test-overwrite-mac");
    let _guard = CredentialGuard::new(name.clone(), &k);

    // Retry the writes until each value is observed. The macOS
    // keychain can be asynchronous about writes, so polling is more
    // robust than a single write/read.
    set_and_verify(&k, &name, "first");
    set_and_verify(&k, &name, "second");
}

/// The blank-setter refusal reaches the Keychain backend too: a blank
/// write is refused before the backend is touched, so an existing
/// entry survives and an absent one stays absent (never present-but-
/// blank, which presence-keyed readers would treat as configured).
#[test]
fn fake_blank_set_is_refused_and_preserves_existing() {
    let (k, fake) = fake_keyring();
    k.set_secret("acct", "real-secret").unwrap();

    for blank in ["", "   "] {
        let message = key_unavailable_message(k.set_secret("acct", blank));
        assert!(message.contains("blank"), "{message}");
        assert_eq!(
            k.get_secret("acct").unwrap(),
            Some("real-secret".into()),
            "blank {blank:?} clobbered the stored secret"
        );
    }
    assert!(fake.contains("OZ-POS", "acct"));

    assert!(k.set_secret("other", "").is_err());
    assert_eq!(k.get_secret("other").unwrap(), None);
}

/// Read-side twin: a legacy blank Keychain entry reads as absent so
/// presence-keyed HMAC sign/verify never runs on blank key material.
#[test]
fn fake_legacy_blank_entry_reads_as_absent() {
    let (k, fake) = fake_keyring();
    for blank in ["", "   "] {
        fake.seed("acct", blank.as_bytes().to_vec());
        assert_eq!(
            k.get_secret("acct").unwrap(),
            None,
            "legacy blank {blank:?} must read as unconfigured"
        );
    }
    fake.seed("acct", b" pad ".to_vec());
    assert_eq!(k.get_secret("acct").unwrap(), Some(" pad ".into()));
}
