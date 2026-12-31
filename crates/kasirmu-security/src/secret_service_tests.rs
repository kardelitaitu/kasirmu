use super::*;
use std::sync::{Arc, Mutex};

/// Which raw operation a fake should fail, to pin that every stage's
/// failure propagates instead of being read as absence or success.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Search,
    Session,
    Collection,
    GetItem,
    DeleteItem,
    CreateItem,
}

#[derive(Default)]
struct FakeState {
    /// (path, attributes, secret bytes) per stored item.
    items: Vec<(String, HashMap<String, String>, Vec<u8>)>,
    next_path: usize,
    fail: Option<Stage>,
    /// Every create the logic attempted, in order: (collection, session, name, value).
    creates: Vec<(String, String, String, String)>,
    /// Paths search reports in the locked partition.
    locked: std::collections::HashSet<String>,
}

/// In-memory [`SecretServiceBackend`] reproducing the service behaviours
/// the logic depends on: search matches on attributes, absence is an
/// empty search result, and create appends a new item (duplicates are
/// possible — preventing them is the caller's delete-first job, SEC-9).
#[derive(Clone, Default)]
struct FakeBackend {
    state: Arc<Mutex<FakeState>>,
}

impl FakeBackend {
    fn fail_at(&self, stage: Stage) {
        self.state.lock().unwrap().fail = Some(stage);
    }

    fn seed(&self, name: &str, bytes: Vec<u8>) -> String {
        let mut state = self.state.lock().unwrap();
        state.next_path += 1;
        let path = format!(
            "/org/freedesktop/secrets/collection/login/{}",
            state.next_path
        );
        state.items.push((path.clone(), attributes(name), bytes));
        path
    }

    fn seed_locked(&self, name: &str, bytes: Vec<u8>) -> String {
        let path = self.seed(name, bytes);
        self.state.lock().unwrap().locked.insert(path.clone());
        path
    }

    fn item_count(&self, name: &str) -> usize {
        self.state
            .lock()
            .unwrap()
            .items
            .iter()
            .filter(|(_, attrs, ..)| attrs == &attributes(name))
            .count()
    }

    fn creates(&self) -> Vec<(String, String, String, String)> {
        self.state.lock().unwrap().creates.clone()
    }

    fn check(&self, stage: Stage) -> Result<(), SecurityError> {
        if self.state.lock().unwrap().fail == Some(stage) {
            return Err(SecurityError::KeyUnavailable(format!("{stage:?} failed")));
        }
        Ok(())
    }
}

impl SecretServiceBackend for FakeBackend {
    fn search_items(
        &self,
        attrs: &HashMap<String, String>,
    ) -> Result<(Vec<String>, Vec<String>), SecurityError> {
        self.check(Stage::Search)?;
        let state = self.state.lock().unwrap();
        let mut unlocked = Vec::new();
        let mut locked = Vec::new();
        for (path, item_attrs, ..) in &state.items {
            if item_attrs == attrs {
                if state.locked.contains(path) {
                    locked.push(path.clone());
                } else {
                    unlocked.push(path.clone());
                }
            }
        }
        Ok((unlocked, locked))
    }

    fn open_session(&self) -> Result<String, SecurityError> {
        self.check(Stage::Session)?;
        Ok("/org/freedesktop/secrets/session/s1".to_string())
    }

    fn default_collection(&self) -> Result<String, SecurityError> {
        self.check(Stage::Collection)?;
        Ok("/org/freedesktop/secrets/collection/login".to_string())
    }

    fn get_secret_item(&self, item: &str, _session: &str) -> Result<Vec<u8>, SecurityError> {
        self.check(Stage::GetItem)?;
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
        self.check(Stage::DeleteItem)?;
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
        session: &str,
        name: &str,
        value: &str,
    ) -> Result<(), SecurityError> {
        self.check(Stage::CreateItem)?;
        let mut state = self.state.lock().unwrap();
        state.creates.push((
            collection.to_string(),
            session.to_string(),
            name.to_string(),
            value.to_string(),
        ));
        state.next_path += 1;
        let path = format!("{collection}/{}", state.next_path);
        state
            .items
            .push((path, attributes(name), value.as_bytes().to_vec()));
        Ok(())
    }
}

fn key_unavailable<T: std::fmt::Debug>(result: Result<T, SecurityError>) -> String {
    match result {
        Err(SecurityError::KeyUnavailable(message)) => message,
        other => panic!("expected KeyUnavailable, got {other:?}"),
    }
}

#[test]
fn attributes_tag_application_and_name() {
    let attrs = attributes("oz-pos/encryption-key");
    assert_eq!(attrs.get("application").map(String::as_str), Some("oz-pos"));
    assert_eq!(
        attrs.get("oz-pos-name").map(String::as_str),
        Some("oz-pos/encryption-key")
    );
    assert_eq!(attrs.len(), 2, "no attribute beyond the pair may creep in");
}

#[test]
fn get_absent_is_none_not_an_error() {
    let fake = FakeBackend::default();
    assert_eq!(get_secret(&fake, "missing").unwrap(), None);
}

#[test]
fn get_present_returns_the_secret() {
    let fake = FakeBackend::default();
    fake.seed("api-key", b"sk_live_abc".to_vec());
    assert_eq!(
        get_secret(&fake, "api-key").unwrap().as_deref(),
        Some("sk_live_abc")
    );
}

#[test]
fn get_refuses_non_utf8_secret_bytes() {
    let fake = FakeBackend::default();
    fake.seed("api-key", vec![0xff, 0xfe, 0x00]);
    let message = key_unavailable(get_secret(&fake, "api-key"));
    assert!(message.contains("not valid UTF-8"), "got: {message}");
}

#[test]
fn get_propagates_each_stage_failure() {
    for stage in [Stage::Search, Stage::Session, Stage::GetItem] {
        let fake = FakeBackend::default();
        fake.seed("api-key", b"value".to_vec());
        fake.fail_at(stage);
        let message = key_unavailable(get_secret(&fake, "api-key"));
        assert!(
            message.contains(&format!("{stage:?}")),
            "stage {stage:?} failure must surface, got: {message}"
        );
    }
}

#[test]
fn set_creates_then_get_reads_back() {
    let fake = FakeBackend::default();
    set_secret(&fake, "api-key", "first").unwrap();
    assert_eq!(
        get_secret(&fake, "api-key").unwrap().as_deref(),
        Some("first")
    );
    // The create went to the default collection over the opened session.
    assert_eq!(
        fake.creates(),
        vec![(
            "/org/freedesktop/secrets/collection/login".to_string(),
            "/org/freedesktop/secrets/session/s1".to_string(),
            "api-key".to_string(),
            "first".to_string(),
        )]
    );
}

#[test]
fn set_overwrite_leaves_exactly_one_item() {
    let fake = FakeBackend::default();
    set_secret(&fake, "api-key", "original").unwrap();
    set_secret(&fake, "api-key", "replacement").unwrap();
    assert_eq!(fake.item_count("api-key"), 1, "SEC-9: no shadow duplicate");
    assert_eq!(
        get_secret(&fake, "api-key").unwrap().as_deref(),
        Some("replacement")
    );
}

/// SEC-9 regression pin, behavioural rather than source-scanning: when
/// the pre-create delete fails, the write aborts, no replacement is
/// created, and the previous value is still the one a read returns.
#[test]
fn set_aborts_when_the_supersede_delete_fails() {
    let fake = FakeBackend::default();
    fake.seed("api-key", b"original".to_vec());
    fake.fail_at(Stage::DeleteItem);

    let message = key_unavailable(set_secret(&fake, "api-key", "replacement"));
    assert!(message.contains("DeleteItem"), "got: {message}");
    assert!(
        fake.creates().is_empty(),
        "no create may follow a failed delete"
    );
    assert_eq!(fake.item_count("api-key"), 1);
}

#[test]
fn set_propagates_each_stage_failure() {
    for stage in [
        Stage::Search,
        Stage::Session,
        Stage::Collection,
        Stage::CreateItem,
    ] {
        let fake = FakeBackend::default();
        fake.fail_at(stage);
        let message = key_unavailable(set_secret(&fake, "api-key", "value"));
        assert!(
            message.contains(&format!("{stage:?}")),
            "stage {stage:?} failure must surface, got: {message}"
        );
        assert_eq!(
            fake.item_count("api-key"),
            0,
            "stage {stage:?} wrote anyway"
        );
    }
}

#[test]
fn delete_absent_is_false_not_an_error() {
    let fake = FakeBackend::default();
    assert!(!delete_secret(&fake, "missing").unwrap());
}

#[test]
fn delete_present_removes_every_matching_item() {
    let fake = FakeBackend::default();
    fake.seed("api-key", b"one".to_vec());
    fake.seed("api-key", b"two".to_vec());
    fake.seed("other", b"keep".to_vec());
    assert!(delete_secret(&fake, "api-key").unwrap());
    assert_eq!(fake.item_count("api-key"), 0);
    assert_eq!(get_secret(&fake, "other").unwrap().as_deref(), Some("keep"));
}

#[test]
fn delete_propagates_each_stage_failure() {
    for stage in [Stage::Search, Stage::DeleteItem] {
        let fake = FakeBackend::default();
        fake.seed("api-key", b"value".to_vec());
        fake.fail_at(stage);
        let message = key_unavailable(delete_secret(&fake, "api-key"));
        assert!(
            message.contains(&format!("{stage:?}")),
            "stage {stage:?} failure must surface, got: {message}"
        );
    }
}

/// Blank refusal must land BEFORE the delete-then-create overwrite:
/// otherwise a blank write first deletes the real item (SEC-9
/// ordering) and then creates a present-but-blank replacement.
#[test]
fn blank_set_is_refused_before_delete_then_create() {
    let fake = FakeBackend::default();
    fake.seed("acct", b"real-secret".to_vec());

    for blank in ["", "   "] {
        let message = key_unavailable(set_secret(&fake, "acct", blank));
        assert!(message.contains("blank"), "{message}");
        assert_eq!(
            fake.item_count("acct"),
            1,
            "blank {blank:?} deleted the item"
        );
        assert_eq!(
            get_secret(&fake, "acct").unwrap(),
            Some("real-secret".into())
        );
    }
    assert!(fake.creates().is_empty(), "no blank item was created");

    assert!(set_secret(&fake, "other", "").is_err());
    assert_eq!(fake.item_count("other"), 0);
}

/// Read-side twin: a legacy blank item reads as absent so
/// presence-keyed HMAC sign/verify never runs on blank key material.
#[test]
fn legacy_blank_item_reads_as_absent() {
    let fake = FakeBackend::default();
    for blank in ["", "   "] {
        fake.seed("acct", blank.as_bytes().to_vec());
        assert_eq!(
            get_secret(&fake, "acct").unwrap(),
            None,
            "legacy blank {blank:?} must read as unconfigured"
        );
        // Reset to a single item for the next case.
        fake.state.lock().unwrap().items.clear();
    }
    fake.seed("acct", b" pad ".to_vec());
    assert_eq!(get_secret(&fake, "acct").unwrap(), Some(" pad ".into()));
}

/// A locked matching item is present-but-unreadable, never absent.
/// Reading it as absence lets `resolve_install_key` mint and store a
/// fresh install key over rows the locked key decrypts; writing past
/// it creates a shadow duplicate; deleting past it reports "already
/// gone" while the secret remains. All three doors refuse, mutate
/// nothing, and a locked item under another name changes nothing.
#[test]
fn locked_item_refuses_get_set_and_delete_without_mutation() {
    let fake = FakeBackend::default();
    fake.seed_locked("api-key", b"real-secret".to_vec());
    fake.seed_locked("other", b"keep".to_vec());

    let message = key_unavailable(get_secret(&fake, "api-key"));
    assert!(message.contains("locked"), "got: {message}");

    let message = key_unavailable(set_secret(&fake, "api-key", "replacement"));
    assert!(message.contains("locked"), "got: {message}");
    assert!(fake.creates().is_empty(), "no create past a locked item");
    assert_eq!(fake.item_count("api-key"), 1);

    let message = key_unavailable(delete_secret(&fake, "api-key"));
    assert!(message.contains("locked"), "got: {message}");
    assert_eq!(fake.item_count("api-key"), 1, "locked item survives");

    // A locked item under a different name is not this name's problem.
    assert_eq!(get_secret(&fake, "missing").unwrap(), None);

    // Locked + unlocked duplicates are ambiguous: refuse rather than
    // return whichever unlocked value search happened to list first.
    let fake = FakeBackend::default();
    fake.seed("api-key", b"stale".to_vec());
    fake.seed_locked("api-key", b"real-secret".to_vec());
    let message = key_unavailable(get_secret(&fake, "api-key"));
    assert!(message.contains("locked"), "got: {message}");
    assert_eq!(fake.item_count("api-key"), 2);
}

/// Duplicate UNLOCKED items are the unlocked twin of the locked case
/// above: search order is the service's, not a version order, so picking
/// `items.first()` returns whichever value happens to be listed first.
/// For the install key that is a coin flip between the key that
/// decrypts existing rows and a stale shadow. Differing duplicates
/// must refuse (mutating nothing, so set/delete can still heal by
/// removing every match); identical duplicates carry no ambiguity in
/// value and read normally.
#[test]
fn duplicate_unlocked_items_refuse_get_only_when_values_differ() {
    let fake = FakeBackend::default();
    fake.seed("api-key", b"stale-shadow".to_vec());
    fake.seed("api-key", b"real-secret".to_vec());

    let message = key_unavailable(get_secret(&fake, "api-key"));
    assert!(message.contains("duplicate"), "got: {message}");
    assert!(
        !message.contains("stale-shadow") && !message.contains("real-secret"),
        "refusal must not leak either value: {message}"
    );
    assert_eq!(fake.item_count("api-key"), 2, "refusal mutates nothing");
    assert!(fake.creates().is_empty());

    // A blank duplicate beside a real one is still differing: reading
    // the blank as absent would mint over the real secret.
    let fake = FakeBackend::default();
    fake.seed("api-key", b"   ".to_vec());
    fake.seed("api-key", b"real-secret".to_vec());
    let message = key_unavailable(get_secret(&fake, "api-key"));
    assert!(message.contains("duplicate"), "got: {message}");

    // Identical duplicates are unambiguous in value.
    let fake = FakeBackend::default();
    fake.seed("api-key", b"same-secret".to_vec());
    fake.seed("api-key", b"same-secret".to_vec());
    assert_eq!(
        get_secret(&fake, "api-key").unwrap().as_deref(),
        Some("same-secret")
    );
}
