use super::*;
use crate::secret_service::attributes;
use crate::test_helpers::{CredentialGuard, set_and_verify, unique_test_name};
use std::sync::{Arc, Mutex};

fn test_keyring() -> LibSecretKeyring {
    LibSecretKeyring::new().expect("failed to create keyring")
}

// ── Fake backend ─────────────────────────────────────────────────────
//
// The real Secret Service is environment-bound: headless CI has no
// session bus, so the real-service tests below are ignored and this fake
// carries the delegation coverage instead. The orchestration logic
// itself is pinned in `secret_service_tests` on every host; what remains
// to prove here is that `LibSecretKeyring` routes each `Keyring` call to
// that logic and claims durability.

#[derive(Default)]
struct FakeState {
    /// (path, name, secret bytes) per stored item.
    items: Vec<(String, String, Vec<u8>)>,
    next_path: usize,
}

#[derive(Clone, Default)]
struct FakeBackend {
    state: Arc<Mutex<FakeState>>,
}

impl SecretServiceBackend for FakeBackend {
    fn search_items(
        &self,
        attrs: &HashMap<String, String>,
    ) -> Result<(Vec<String>, Vec<String>), SecurityError> {
        let name = attrs.get("oz-pos-name").cloned().unwrap_or_default();
        let unlocked = self
            .state
            .lock()
            .unwrap()
            .items
            .iter()
            .filter(|(_, item_name, ..)| *item_name == name)
            .map(|(path, ..)| path.clone())
            .collect();
        Ok((unlocked, Vec::new()))
    }

    fn open_session(&self) -> Result<String, SecurityError> {
        Ok("/org/freedesktop/secrets/session/s1".to_string())
    }

    fn default_collection(&self) -> Result<String, SecurityError> {
        Ok("/org/freedesktop/secrets/collection/login".to_string())
    }

    fn get_secret_item(&self, item: &str, _session: &str) -> Result<Vec<u8>, SecurityError> {
        self.state
            .lock()
            .unwrap()
            .items
            .iter()
            .find(|(path, ..)| path == item)
            .map(|(.., bytes)| bytes.clone())
            .ok_or_else(|| SecurityError::KeyUnavailable("no such item".into()))
    }

    fn delete_item(&self, item: &str) -> Result<(), SecurityError> {
        self.state
            .lock()
            .unwrap()
            .items
            .retain(|(path, ..)| path != item);
        Ok(())
    }

    fn create_item(
        &self,
        collection: &str,
        _session: &str,
        name: &str,
        value: &str,
    ) -> Result<(), SecurityError> {
        let mut state = self.state.lock().unwrap();
        state.next_path += 1;
        let path = format!("{collection}/{}", state.next_path);
        state
            .items
            .push((path, name.to_string(), value.as_bytes().to_vec()));
        Ok(())
    }
}

#[test]
fn linux_keyring_delegates_to_secret_service_logic() {
    let k = LibSecretKeyring::with_backend(Box::new(FakeBackend::default()));
    assert!(k.is_durable(), "Secret Service survives restart (H3)");
    assert_eq!(k.get_secret("api-key").unwrap(), None);
    k.set_secret("api-key", "first").unwrap();
    assert_eq!(k.get_secret("api-key").unwrap().as_deref(), Some("first"));
    k.set_secret("api-key", "replacement").unwrap();
    assert_eq!(
        k.get_secret("api-key").unwrap().as_deref(),
        Some("replacement")
    );
    assert!(k.delete_secret("api-key").unwrap());
    assert!(!k.delete_secret("api-key").unwrap());
    assert_eq!(k.get_secret("api-key").unwrap(), None);
}

#[test]
#[ignore = "requires org.freedesktop.secrets D-Bus service"]
fn linux_roundtrip() {
    let k = test_keyring();
    let name = unique_test_name("oz-pos-test-linux-roundtrip");
    let _guard = CredentialGuard::new(name.clone(), &k);

    assert_eq!(k.get_secret(&name).unwrap(), None);

    set_and_verify(&k, &name, "linux-secret-42");

    assert!(k.delete_secret(&name).unwrap());
    assert_eq!(k.get_secret(&name).unwrap(), None);
}

#[test]
#[ignore = "requires org.freedesktop.secrets D-Bus service"]
fn linux_delete_nonexistent_returns_false() {
    let k = test_keyring();
    let name = unique_test_name("oz-pos-test-nonexistent-del-linux");
    let _guard = CredentialGuard::new(name.clone(), &k);
    assert!(!k.delete_secret(&name).unwrap());
}

#[test]
#[ignore = "requires org.freedesktop.secrets D-Bus service"]
fn linux_overwrite_existing() {
    let k = test_keyring();
    let name = unique_test_name("oz-pos-test-overwrite-linux");
    let _guard = CredentialGuard::new(name.clone(), &k);

    // Retry the writes until each value is observed. The Linux
    // Secret Service can be asynchronous about writes, so polling is
    // more robust than a single write/read.
    set_and_verify(&k, &name, "original");
    set_and_verify(&k, &name, "replacement");
}

#[test]
#[ignore = "requires org.freedesktop.secrets D-Bus service"]
fn linux_overwrite_leaves_exactly_one_item() {
    let k = test_keyring();
    let name = unique_test_name("oz-pos-test-overwrite-single-linux");
    let _guard = CredentialGuard::new(name.clone(), &k);

    set_and_verify(&k, &name, "original");
    set_and_verify(&k, &name, "replacement");

    // SEC-9: a superseded item must be gone, not shadowed by a duplicate.
    assert_eq!(
        k.backend.search_items(&attributes(&name)).unwrap().0.len(),
        1,
        "an overwrite must leave exactly one item for the name"
    );
    assert_eq!(k.get_secret(&name).unwrap().as_deref(), Some("replacement"));
}

// ── Peer-to-peer fake Secret Service ─────────────────────────────────
//
// The adapter above the seam (method names, argument tuples, reply
// shapes, error mapping) only runs against a real service in the
// ignored tests. A zbus peer-to-peer connection serving a fake
// `org.freedesktop.secrets` exercises that wire code in ordinary CI:
// same paths, interfaces, and signatures the real service speaks, no
// session bus or daemon required. Item objects are pre-served at a
// fixed set of paths; CreateItem assigns the next free slot.

mod fake_service {
    use super::*;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    #[derive(Default)]
    pub struct ServiceState {
        /// (path, attributes, secret bytes) per stored item.
        pub items: Vec<(String, HashMap<String, String>, Vec<u8>)>,
        pub next_slot: usize,
    }

    pub type Shared = Arc<Mutex<ServiceState>>;

    pub const COLLECTION_PATH: &str = "/org/freedesktop/secrets/collection/login";
    pub const SESSION_PATH: &str = "/org/freedesktop/secrets/session/s1";
    pub const ITEM_SLOTS: usize = 8;

    pub fn item_path(slot: usize) -> String {
        format!("{COLLECTION_PATH}/{slot}")
    }

    pub struct ServiceIface(pub Shared);

    #[zbus::interface(name = "org.freedesktop.Secret.Service")]
    impl ServiceIface {
        async fn open_session(
            &self,
            _algorithm: &str,
            _input: Value<'_>,
        ) -> (OwnedValue, OwnedObjectPath) {
            (
                OwnedValue::try_from(Value::new("")).unwrap(),
                OwnedObjectPath::try_from(SESSION_PATH).unwrap(),
            )
        }

        async fn read_alias(&self, _name: &str) -> OwnedObjectPath {
            OwnedObjectPath::try_from(COLLECTION_PATH).unwrap()
        }

        async fn search_items(
            &self,
            attrs: HashMap<String, String>,
        ) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
            let unlocked = self
                .0
                .lock()
                .unwrap()
                .items
                .iter()
                .filter(|(_, item_attrs, ..)| *item_attrs == attrs)
                .map(|(path, ..)| OwnedObjectPath::try_from(path.as_str()).unwrap())
                .collect();
            (unlocked, Vec::new())
        }
    }

    pub struct CollectionIface(pub Shared);

    #[zbus::interface(name = "org.freedesktop.Secret.Collection")]
    impl CollectionIface {
        async fn create_item(
            &self,
            properties: HashMap<String, OwnedValue>,
            secret: (OwnedObjectPath, Vec<u8>, String),
            _replace: bool,
        ) -> (OwnedObjectPath, bool) {
            let attrs: HashMap<String, String> = properties
                .get("org.freedesktop.Secret.Item.Attributes")
                .cloned()
                .and_then(|value| HashMap::try_from(value).ok())
                .unwrap_or_default();
            let mut state = self.0.lock().unwrap();
            state.next_slot += 1;
            let path = item_path(state.next_slot);
            state.items.push((path.clone(), attrs, secret.1));
            (OwnedObjectPath::try_from(path.as_str()).unwrap(), true)
        }
    }

    pub struct ItemIface {
        pub state: Shared,
        pub path: String,
    }

    #[zbus::interface(name = "org.freedesktop.Secret.Item")]
    impl ItemIface {
        async fn get_secret(&self, session: OwnedObjectPath) -> (OwnedObjectPath, Vec<u8>, String) {
            let bytes = self
                .state
                .lock()
                .unwrap()
                .items
                .iter()
                .find(|(path, ..)| *path == self.path)
                .map(|(.., bytes)| bytes.clone())
                .unwrap_or_default();
            (session, bytes, "text/plain".to_string())
        }

        async fn delete(&self) {
            self.state
                .lock()
                .unwrap()
                .items
                .retain(|(path, ..)| *path != self.path);
        }
    }
}

/// A `LibSecretKeyring` whose D-Bus backend talks to the fake service
/// over a socket pair. The server thread owns its runtime for the life
/// of the test process; the client runtime travels with the backend, as
/// in production.
fn fake_service_keyring() -> LibSecretKeyring {
    use fake_service::*;
    use zbus::connection::Builder;

    let state: Shared = Arc::default();
    // std streams first: a tokio stream must be created inside the
    // runtime that will drive it, and each end has its own.
    let (server_stream, client_stream) = std::os::unix::net::UnixStream::pair().unwrap();
    server_stream.set_nonblocking(true).unwrap();
    client_stream.set_nonblocking(true).unwrap();

    let server_state = state.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let server_stream = tokio::net::UnixStream::from_std(server_stream).unwrap();
            let mut builder = Builder::unix_stream(server_stream)
                .server(zbus::Guid::generate())
                .unwrap()
                .p2p()
                .serve_at(SECRET_PATH, ServiceIface(server_state.clone()))
                .unwrap()
                .serve_at(COLLECTION_PATH, CollectionIface(server_state.clone()))
                .unwrap();
            for slot in 1..=ITEM_SLOTS {
                builder = builder
                    .serve_at(
                        item_path(slot),
                        ItemIface {
                            state: server_state.clone(),
                            path: item_path(slot),
                        },
                    )
                    .unwrap();
            }
            let _conn = builder.build().await.unwrap();
            std::future::pending::<()>().await;
        });
    });

    let rt = tokio::runtime::Runtime::new().unwrap();
    let conn = rt
        .block_on(async {
            let client_stream = tokio::net::UnixStream::from_std(client_stream).unwrap();
            Builder::unix_stream(client_stream).p2p().build().await
        })
        .unwrap();
    LibSecretKeyring::with_backend(Box::new(DbusBackend::with_connection(rt, conn)))
}

#[test]
fn dbus_adapter_roundtrips_against_a_fake_secret_service() {
    let k = fake_service_keyring();
    let name = unique_test_name("oz-pos-test-fake-service");

    assert_eq!(k.get_secret(&name).unwrap(), None);
    set_and_verify(&k, &name, "linux-secret-42");
    // Overwrite through the wire: delete-then-create leaves one item.
    set_and_verify(&k, &name, "replacement");
    assert_eq!(
        k.backend.search_items(&attributes(&name)).unwrap().0.len(),
        1,
        "SEC-9 over the wire: no shadow duplicate"
    );
    assert!(k.delete_secret(&name).unwrap());
    assert_eq!(k.get_secret(&name).unwrap(), None);
    assert!(!k.delete_secret(&name).unwrap());
}

#[test]
fn dbus_adapter_refuses_an_invalid_session_path() {
    let k = fake_service_keyring();
    for result in [
        k.backend
            .get_secret_item("/org/freedesktop/secrets/collection/login/1", "not a path")
            .map(|_| ()),
        k.backend.create_item(
            "/org/freedesktop/secrets/collection/login",
            "not a path",
            "api-key",
            "value",
        ),
    ] {
        match result {
            Err(SecurityError::KeyUnavailable(message)) => {
                assert!(message.contains("invalid session path"), "got: {message}");
            }
            other => panic!("expected KeyUnavailable, got {other:?}"),
        }
    }
}
