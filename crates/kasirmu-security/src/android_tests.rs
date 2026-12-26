use super::*;
use crate::install_key::{InstallKeyResolution, InstallKeySource, resolve_install_key};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct FakeBackend {
    map: Mutex<HashMap<String, String>>,
    fail: bool,
}

impl AndroidSecretBackend for FakeBackend {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        if self.fail {
            return Err(SecurityError::KeyUnavailable("keystore down".into()));
        }
        Ok(self.map.lock().unwrap().get(name).cloned())
    }
    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        if self.fail {
            return Err(SecurityError::KeyUnavailable("keystore down".into()));
        }
        self.map
            .lock()
            .unwrap()
            .insert(name.to_owned(), value.to_owned());
        Ok(())
    }
    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        Ok(self.map.lock().unwrap().remove(name).is_some())
    }
}

#[test]
fn android_keyring_is_durable_so_install_key_generates_once() {
    let keyring = AndroidKeyring::with_backend(Box::new(FakeBackend::default()));
    assert!(keyring.is_durable());
    let first = resolve_install_key(&keyring).expect("generate on durable android store");
    assert!(matches!(
        first,
        InstallKeyResolution::Ready {
            source: InstallKeySource::Generated,
            ..
        }
    ));
    let second = resolve_install_key(&keyring).expect("reload");
    assert!(matches!(
        second,
        InstallKeyResolution::Ready {
            source: InstallKeySource::Loaded,
            ..
        }
    ));
}

#[test]
fn android_backend_failure_is_error_not_absence() {
    let keyring = AndroidKeyring::with_backend(Box::new(FakeBackend {
        fail: true,
        ..Default::default()
    }));
    assert!(resolve_install_key(&keyring).is_err());
}

#[test]
fn android_keyring_roundtrip_and_delete() {
    let keyring = AndroidKeyring::with_backend(Box::new(FakeBackend::default()));
    assert_eq!(keyring.get_secret("oz-pos/at-rest-key.v1").unwrap(), None);
    keyring.set_secret("oz-pos/at-rest-key.v1", "abc").unwrap();
    assert_eq!(
        keyring.get_secret("oz-pos/at-rest-key.v1").unwrap(),
        Some("abc".to_owned())
    );
    assert!(keyring.delete_secret("oz-pos/at-rest-key.v1").unwrap());
    assert!(!keyring.delete_secret("oz-pos/at-rest-key.v1").unwrap());
}

/// Off Android the production constructor must REFUSE, never hand back a
/// keyring over some other store: a silent fallback is the defect this
/// backend exists to close, and a caller that asked for the Keystore
/// backend specifically must learn it cannot have one. On Android the
/// constructor is infallible and per-operation failures surface instead,
/// so this pin only exists where the refusal does.
#[cfg(not(target_os = "android"))]
#[test]
fn android_keyring_new_refuses_off_android() {
    match AndroidKeyring::new() {
        Err(SecurityError::KeyUnavailable(message)) => {
            assert!(message.contains("only available on Android"), "{message}");
        }
        Err(other) => panic!("expected KeyUnavailable refusal, got {other:?}"),
        Ok(_) => panic!("AndroidKeyring::new must refuse off Android, not fall back"),
    }
}
