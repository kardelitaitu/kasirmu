use super::*;
use crate::InMemoryKeyring;
use crate::error::SecurityError;

/// A keyring whose writes always fail, to pin `set_and_verify`'s refusal
/// to report success it never observed.
struct FailingKeyring;

impl Keyring for FailingKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, SecurityError> {
        Ok(None)
    }

    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), SecurityError> {
        Err(SecurityError::KeyUnavailable("store is down".into()))
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, SecurityError> {
        Ok(false)
    }
}

/// A keyring that accepts writes but never reads them back — the
/// asynchronous-store failure `set_and_verify` polling exists to catch.
struct AmnesiacKeyring;

impl Keyring for AmnesiacKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, SecurityError> {
        Ok(None)
    }

    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), SecurityError> {
        Ok(())
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, SecurityError> {
        Ok(false)
    }
}

#[test]
fn unique_test_name_is_prefixed_and_never_repeats() {
    let first = unique_test_name("oz-pos-test");
    let second = unique_test_name("oz-pos-test");
    assert!(first.starts_with("oz-pos-test-"), "got: {first}");
    assert_ne!(first, second, "parallel tests must not share a credential");
}

#[test]
fn set_and_verify_accepts_a_roundtripping_store() {
    let keyring = InMemoryKeyring::new();
    set_and_verify(&keyring, "api-key", "value");
    assert_eq!(
        keyring.get_secret("api-key").unwrap().as_deref(),
        Some("value")
    );
}

#[test]
#[should_panic(expected = "set_secret failed for 'api-key'")]
fn set_and_verify_panics_when_the_write_fails() {
    set_and_verify(&FailingKeyring, "api-key", "value");
}

#[test]
#[should_panic(expected = "failed to set credential 'api-key'")]
fn set_and_verify_panics_when_the_value_is_never_observed() {
    set_and_verify(&AmnesiacKeyring, "api-key", "value");
}

#[test]
fn credential_guard_deletes_on_drop() {
    let keyring = InMemoryKeyring::new();
    keyring.set_secret("api-key", "value").unwrap();
    {
        let _guard = CredentialGuard::new("api-key".to_string(), &keyring);
    }
    assert_eq!(
        keyring.get_secret("api-key").unwrap(),
        None,
        "guard drop must clean the credential up"
    );
}

#[test]
fn credential_guard_debug_names_the_credential() {
    let keyring = InMemoryKeyring::new();
    let guard = CredentialGuard::new("api-key".to_string(), &keyring);
    let rendered = format!("{guard:?}");
    assert!(rendered.contains("api-key"), "got: {rendered}");
}
