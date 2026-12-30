use super::*;
use crate::InMemoryKeyring;

/// A durable test keyring: an in-process map that claims durability.
///
/// It exists because the only non-durable implementation in the crate is
/// [`InMemoryKeyring`], and the guard under test is precisely the difference
/// between the two. Using a real OS keyring here would make the suite depend on a
/// developer machine's credential store.
#[derive(Default)]
struct DurableStubKeyring {
    secrets: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl DurableStubKeyring {
    fn new() -> Self {
        Self::default()
    }

    /// Read a stored value directly, bypassing the trait, so a test can assert
    /// what the resolution actually wrote.
    fn peek(&self, name: &str) -> Option<String> {
        self.secrets.lock().unwrap().get(name).cloned()
    }

    /// Pre-seed an entry, so a test can drive the "already present" branches.
    fn seed(&self, name: &str, value: &str) {
        self.secrets
            .lock()
            .unwrap()
            .insert(name.to_owned(), value.to_owned());
    }
}

impl Keyring for DurableStubKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        Ok(self.peek(name))
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        self.seed(name, value);
        Ok(())
    }

    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        Ok(self.secrets.lock().unwrap().remove(name).is_some())
    }

    /// The one override that makes this stub the durable half of the pair.
    fn is_durable(&self) -> bool {
        true
    }
}

/// Case 3, the happy half: an absent entry on a durable store generates once,
/// stores the key, and returns it.
#[test]
fn generates_and_stores_once_on_a_durable_keyring() {
    let keyring = DurableStubKeyring::new();
    assert_eq!(keyring.peek(INSTALL_KEY_ENTRY), None);

    let first = resolve_install_key(&keyring).expect("resolve on an empty durable keyring");
    let InstallKeyResolution::Ready { secret, source } = first else {
        panic!("a durable keyring with no entry must generate one");
    };
    assert_eq!(source, InstallKeySource::Generated);

    // The key really was persisted, and as 32 hex-encoded bytes.
    let stored = keyring.peek(INSTALL_KEY_ENTRY).expect("entry written");
    assert_eq!(stored, hex::encode(secret));
    assert_eq!(stored.len(), 64);

    // Second call LOADS the same key rather than minting a new one. This is the
    // property that makes the boot path safe: `rotate_key` would have replaced it.
    let second = resolve_install_key(&keyring).expect("resolve again");
    let InstallKeyResolution::Ready {
        secret: again,
        source: again_source,
    } = second
    else {
        panic!("a populated durable keyring must resolve");
    };
    assert_eq!(again_source, InstallKeySource::Loaded);
    assert_eq!(
        again, secret,
        "a second resolution must return the SAME key, or every row written under \
         the first one would be orphaned on the next boot"
    );
}

/// Case 3, the guard: an absent entry on a NON-durable store generates nothing.
///
/// This is hazard H3. A key minted into the in-memory fallback is gone at the next
/// boot, and two of the six at-rest families have no production setter, so the
/// rows it encrypted could never be re-entered.
#[test]
fn refuses_to_generate_on_a_non_durable_keyring() {
    let keyring = InMemoryKeyring::new();

    let resolution = resolve_install_key(&keyring).expect("refusal is not an error");
    assert!(
        matches!(resolution, InstallKeyResolution::RefusedNonDurableKeyring),
        "a non-durable store must be refused, not silently used"
    );

    // And nothing was written: the store is still empty, so a later boot on a
    // durable store cannot mistake a throwaway key for a real one.
    assert_eq!(
        keyring.get_secret(INSTALL_KEY_ENTRY).unwrap(),
        None,
        "the refusal must not have written an entry"
    );
}

/// Case 1: an entry that is already present is LOADED and left untouched.
#[test]
fn loads_an_existing_key_without_rewriting_it() {
    let keyring = DurableStubKeyring::new();
    let existing = "ab".repeat(32);
    keyring.seed(INSTALL_KEY_ENTRY, &existing);

    let resolution = resolve_install_key(&keyring).expect("resolve a seeded entry");
    let InstallKeyResolution::Ready { secret, source } = resolution else {
        panic!("a seeded entry must resolve");
    };
    assert_eq!(source, InstallKeySource::Loaded);
    assert_eq!(hex::encode(secret), existing);

    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY).as_deref(),
        Some(existing.as_str()),
        "resolution must not rewrite a key it merely read"
    );
}

/// Case 2: a malformed entry is an ERROR and is NEVER regenerated.
///
/// The failure mode this pins: treating an unreadable key as "absent" and minting
/// a replacement, which orphans every row the original key encrypted — silently,
/// and on a store the operator cannot re-enter for two of the six families.
#[test]
fn refuses_a_malformed_entry_and_never_regenerates_it() {
    for malformed in [
        "not-hex-at-all",
        "",
        "ab",
        &"ab".repeat(31),
        &"ab".repeat(33),
    ] {
        let keyring = DurableStubKeyring::new();
        keyring.seed(INSTALL_KEY_ENTRY, malformed);

        let result = resolve_install_key(&keyring);
        assert!(
            matches!(result, Err(SecurityError::KeyUnavailable(_))),
            "{malformed:?} must be refused as an unusable stored key"
        );

        assert_eq!(
            keyring.peek(INSTALL_KEY_ENTRY).as_deref(),
            Some(malformed),
            "{malformed:?} must still be in the store: regenerating over a key that \
             may still decrypt existing rows is the orphaning this refuses to do"
        );
    }
}

/// The resolved secret is real key material, so a derived `Debug` would leak it.
#[test]
fn debug_redacts_the_secret() {
    let keyring = DurableStubKeyring::new();
    let resolution = resolve_install_key(&keyring).expect("resolve");
    let InstallKeyResolution::Ready { secret, .. } = &resolution else {
        panic!("expected a generated key");
    };

    let rendered = format!("{resolution:?}");
    assert!(
        rendered.contains("<redacted>"),
        "Debug must show that a secret is present without showing it: {rendered}"
    );
    let hexed = hex::encode(secret);
    assert!(
        !rendered.contains(&hexed),
        "Debug printed the full key: {rendered}"
    );
    // A partial leak is still a leak: no 8-byte prefix, and no prefix of the
    // base64-ish rendering either.
    assert!(
        !rendered.contains(&hexed[..16]),
        "Debug printed a key prefix: {rendered}"
    );
}

/// The entry name is a claim about the keychain, and this one must not be the
/// entry the bridge already rotates.
///
/// `oz-pos/encryption-key` archives its previous value on rotation **without
/// re-wrapping any stored row**, so pointing the at-rest key at it would orphan the
/// settings ciphertext on an operator's next rotation.
#[test]
fn the_entry_is_its_own_name_and_not_the_rotated_bridge_entry() {
    assert_eq!(INSTALL_KEY_ENTRY, "oz-pos/at-rest-key.v1");
    assert!(
        INSTALL_KEY_ENTRY.starts_with("oz-pos/"),
        "keychain entries are namespaced"
    );
    assert_ne!(
        INSTALL_KEY_ENTRY, "oz-pos/encryption-key",
        "must not reuse the bridge's rotated entry"
    );
    assert!(
        INSTALL_KEY_ENTRY.ends_with(".v1"),
        "the entry carries a version so a future scheme can be added beside it"
    );
}

// -- S2c: the staged rotation ------------------------------------------------

/// The parked entry is DERIVED from the current one, so a rename of either cannot
/// leave the two halves of a rotation pointing at different keychain entries.
#[test]
fn the_previous_entry_is_the_current_entry_plus_prev() {
    assert_eq!(
        INSTALL_KEY_PREV_ENTRY,
        format!("{INSTALL_KEY_ENTRY}-prev"),
        "the parked entry follows the same {{name}}-prev convention Keyring::rotate_key uses"
    );
    assert_ne!(INSTALL_KEY_PREV_ENTRY, INSTALL_KEY_ENTRY);
}

/// An absent parked entry is `Ok(None)` and writes NOTHING — a boot must never
/// start a rotation.
#[test]
fn resolve_previous_install_key_is_absent_by_default_and_never_generates() {
    let keyring = DurableStubKeyring::new();
    assert_eq!(
        resolve_previous_install_key(&keyring).expect("absent is not an error"),
        None,
        "no rotation in flight means there is nothing extra to read"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        None,
        "a boot must never generate a parked key: a rotation is started by `oz rekey`, not by boot"
    );
}

/// The core of the ordering: the outgoing key is PARKED and a different key is
/// PROMOTED, so both are durably present after this call returns.
#[test]
fn begin_rotation_parks_the_outgoing_key_and_promotes_a_new_one() {
    let keyring = DurableStubKeyring::new();
    let old = hex::encode([0x11u8; 32]);
    keyring.seed(INSTALL_KEY_ENTRY, &old);

    let rotation = begin_install_key_rotation(&keyring).expect("rotation begins");

    assert_eq!(
        rotation.outgoing.map(hex::encode),
        Some(old.clone()),
        "the outgoing key handed back to the caller is the one that was current"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        Some(old.clone()),
        "the outgoing key is parked, so rows still under it keep decrypting"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY),
        Some(hex::encode(rotation.new_secret)),
        "the current entry now holds the freshly generated key"
    );
    assert_ne!(
        hex::encode(rotation.new_secret),
        old,
        "a rotation must actually change the key"
    );
}

/// The state a crash between promote and sweep leaves: BOTH keys resolvable, so
/// every row reads — old or already re-encrypted. This is the slice's gate.
#[test]
fn an_interrupted_rotation_leaves_both_keys_resolvable() {
    let keyring = DurableStubKeyring::new();
    let old = [0x22u8; 32];
    keyring.seed(INSTALL_KEY_ENTRY, &hex::encode(old));

    let rotation = begin_install_key_rotation(&keyring).expect("rotation begins");

    // Deliberately NO retire: this is the interrupted state.
    let InstallKeyResolution::Ready {
        secret: current, ..
    } = resolve_install_key(&keyring).expect("current resolves")
    else {
        panic!("a key is present, so resolution must be Ready");
    };
    assert_eq!(
        current, rotation.new_secret,
        "the boot installs the new key"
    );
    assert_eq!(
        resolve_previous_install_key(&keyring).expect("previous resolves"),
        Some(old),
        "and the outgoing key too, so a row the sweep has not reached still reads"
    );
    assert_ne!(
        current, old,
        "the two slots must hold different keys, or 'both resolvable' proves nothing"
    );
}

/// A half-finished rotation must not be silently restarted: the parked key may be
/// the only way to read rows the sweep has not reached.
#[test]
fn begin_rotation_refuses_when_a_previous_key_is_already_parked() {
    let keyring = DurableStubKeyring::new();
    let current = hex::encode([0x33u8; 32]);
    let parked = hex::encode([0x44u8; 32]);
    keyring.seed(INSTALL_KEY_ENTRY, &current);
    keyring.seed(INSTALL_KEY_PREV_ENTRY, &parked);

    let err = begin_install_key_rotation(&keyring)
        .expect_err("a half-finished rotation must not be silently restarted");
    let msg = err.to_string();
    assert!(
        msg.contains(INSTALL_KEY_PREV_ENTRY),
        "the refusal names the entry, got: {msg}"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        Some(parked),
        "the parked key is untouched — overwriting it would orphan the rows under it"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY),
        Some(current),
        "and the current key is untouched too"
    );
}

/// Retiring removes ONLY the parked entry; the promoted key survives, and a second
/// retire reports that there was nothing left to remove.
#[test]
fn retire_previous_install_key_deletes_only_the_parked_entry() {
    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_ENTRY, &hex::encode([0x55u8; 32]));
    let rotation = begin_install_key_rotation(&keyring).expect("rotation begins");
    let promoted = hex::encode(rotation.new_secret);

    assert!(
        retire_previous_install_key(&keyring).expect("retire"),
        "an entry was parked, so retiring removes one"
    );
    assert_eq!(keyring.peek(INSTALL_KEY_PREV_ENTRY), None);
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY),
        Some(promoted),
        "retiring the outgoing key must not disturb the current one"
    );
    assert!(
        !retire_previous_install_key(&keyring).expect("retire again"),
        "a second retire finds nothing and says so"
    );
}

/// `Debug` must not print either half of a rotation.
#[test]
fn rotation_debug_redacts_both_secrets() {
    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_ENTRY, &hex::encode([0x66u8; 32]));
    let rotation = begin_install_key_rotation(&keyring).expect("rotation begins");
    let outgoing = hex::encode(rotation.outgoing.expect("a key was parked"));

    let rendered = format!("{rotation:?}");
    assert!(rendered.contains("<redacted>"), "{rendered}");
    assert!(
        !rendered.contains(&hex::encode(rotation.new_secret)),
        "Debug printed the new key: {rendered}"
    );
    assert!(
        !rendered.contains(&outgoing),
        "Debug printed the outgoing key: {rendered}"
    );
}

// -- S2c: resuming an interrupted rotation -----------------------------------

/// A resume hands back the two keys the keychain ALREADY holds, and writes
/// nothing.
///
/// This is the half that `begin_rotation_refuses_when_a_previous_key_is_already_parked`
/// leaves open: refusing to restart is correct, but without a resume the operator
/// is stuck with two keys on disk, an unfinished sweep, and no way to finish it —
/// the only remaining operation being the retirement that must not happen yet.
#[test]
fn resume_adopts_the_two_keys_already_on_disk_without_writing() {
    let keyring = DurableStubKeyring::new();
    let incoming = hex::encode([0x77u8; 32]);
    let outgoing = hex::encode([0x88u8; 32]);
    // The exact state an interruption leaves: both entries populated.
    keyring.seed(INSTALL_KEY_ENTRY, &incoming);
    keyring.seed(INSTALL_KEY_PREV_ENTRY, &outgoing);

    let resumed = resume_install_key_rotation(&keyring).expect("a parked key is resumable");

    assert_eq!(
        hex::encode(resumed.new_secret),
        incoming,
        "the incoming key is the one currently in INSTALL_KEY_ENTRY"
    );
    assert_eq!(
        resumed.outgoing.map(hex::encode),
        Some(outgoing.clone()),
        "the outgoing key is the parked one"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY).as_deref(),
        Some(incoming.as_str()),
        "a resume must not mint a third key"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY).as_deref(),
        Some(outgoing.as_str()),
        "and must not disturb the parked key the un-swept rows still need"
    );
}

/// A resume with nothing parked is an ERROR, never a fresh rotation.
///
/// The failure this pins: a caller that meant to resume silently minting a new
/// key instead, which would re-encrypt rows under a key the operator never saw
/// while the parked-key guard reported everything as fine.
#[test]
fn resume_refuses_when_nothing_is_parked_and_never_generates() {
    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_ENTRY, &hex::encode([0x99u8; 32]));

    let err = resume_install_key_rotation(&keyring)
        .expect_err("there is no interrupted rotation to resume");
    assert!(
        err.to_string().contains(INSTALL_KEY_PREV_ENTRY),
        "the refusal names the entry it looked for, got: {err}"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        None,
        "a refused resume must not park anything"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY).as_deref(),
        Some(hex::encode([0x99u8; 32]).as_str()),
        "and must not replace the current key"
    );
}

/// A parked key with no promoted key is the interruption *between* park and
/// promote. It is an error rather than a resume, because the parked key is still
/// the install key and the caller must begin a fresh rotation instead.
#[test]
fn resume_refuses_when_the_parked_key_has_no_promoted_partner() {
    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_PREV_ENTRY, &hex::encode([0xaau8; 32]));

    let err =
        resume_install_key_rotation(&keyring).expect_err("there is no promoted key to sweep under");
    let msg = err.to_string();
    assert!(
        msg.contains(INSTALL_KEY_ENTRY),
        "the refusal names the missing entry, got: {msg}"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY).as_deref(),
        Some(hex::encode([0xaau8; 32]).as_str()),
        "the parked key survives a refused resume"
    );
}

/// A malformed parked key is refused by the resume too, and never regenerated.
#[test]
fn resume_refuses_a_malformed_parked_key() {
    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_ENTRY, &hex::encode([0xbbu8; 32]));
    keyring.seed(INSTALL_KEY_PREV_ENTRY, "not-hex");

    assert!(
        matches!(
            resume_install_key_rotation(&keyring),
            Err(SecurityError::KeyUnavailable(_))
        ),
        "an unparseable parked key may still decrypt rows and must never be replaced"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY).as_deref(),
        Some("not-hex"),
        "the malformed value is left exactly as it was"
    );
}

/// A stored key carrying surrounding WHITESPACE is still usable.
///
/// WHY THIS EXISTS. `decode_stored_key` decodes `stored.trim()`, and that trim is
/// load-bearing rather than cosmetic: `hex::decode` rejects ANY non-hex character, so a
/// value written with a trailing newline -- which keychain CLIs routinely add -- would
/// otherwise be refused. The refusal is a hard stop by design (a key that cannot be
/// parsed may still decrypt existing rows, so it is never regenerated), so losing the
/// trim would turn a one-character formatting difference into an unbootable store with
/// rows the operator cannot re-enter. MEASURED: deleting `.trim()` from the decode left
/// all 17 tests in this file GREEN at the time, so nothing was watching it.
///
/// This is the TOLERANT direction of the same function that refuses malformed input --
/// both halves matter, which is why the refusal test above and this one sit together.
#[test]
fn accepts_a_stored_key_with_surrounding_whitespace() {
    let hex_key = "ab".repeat(32);

    for padded in [
        format!("{hex_key}\n"),
        format!(" {hex_key} "),
        format!("\t{hex_key}\r\n"),
    ] {
        let keyring = DurableStubKeyring::new();
        keyring.seed(INSTALL_KEY_ENTRY, &padded);

        let resolved = resolve_install_key(&keyring)
            .unwrap_or_else(|e| panic!("a whitespace-padded key must still resolve: {e:?}"));
        match resolved {
            InstallKeyResolution::Ready { secret, source } => {
                assert_eq!(
                    secret, [0xabu8; 32],
                    "the decoded key must be the padded one"
                );
                assert!(
                    matches!(source, InstallKeySource::Loaded),
                    "a present entry is Loaded, never Generated"
                );
            }
            other => panic!("expected Ready, got {other:?}"),
        }

        // And the stored value is left exactly as it was found -- resolving must not
        // rewrite the entry (the same no-rewrite rule as loads_an_existing_key).
        assert_eq!(
            keyring.peek(INSTALL_KEY_ENTRY).as_deref(),
            Some(padded.as_str())
        );
    }
}

// -- Backend failure propagation + adoption/refusal corners -----------

/// A durable keyring with injectable read/write/delete failures, so the
/// refusal paths can be driven without a real credential store. The
/// property under test throughout: a backend failure is surfaced as an
/// error and NEVER reinterpreted as absence, success, or permission to
/// generate — each of those reinterpretations orphans rows.
struct FailingKeyring {
    inner: DurableStubKeyring,
    fail_get: bool,
    fail_get_on: Option<&'static str>,
    fail_set_on: Option<&'static str>,
    fail_delete: bool,
}

impl FailingKeyring {
    fn new() -> Self {
        Self {
            inner: DurableStubKeyring::new(),
            fail_get: false,
            fail_get_on: None,
            fail_set_on: None,
            fail_delete: false,
        }
    }

    fn seed(&self, name: &str, value: &str) {
        self.inner.seed(name, value);
    }

    fn peek(&self, name: &str) -> Option<String> {
        self.inner.peek(name)
    }
}

impl Keyring for FailingKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        if self.fail_get || self.fail_get_on == Some(name) {
            return Err(SecurityError::KeyUnavailable(
                "simulated read failure".into(),
            ));
        }
        self.inner.get_secret(name)
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        if self.fail_set_on == Some(name) {
            return Err(SecurityError::KeyUnavailable(
                "simulated write failure".into(),
            ));
        }
        self.inner.set_secret(name, value)
    }

    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        if self.fail_delete {
            return Err(SecurityError::KeyUnavailable(
                "simulated delete failure".into(),
            ));
        }
        self.inner.delete_secret(name)
    }

    fn is_durable(&self) -> bool {
        true
    }
}

/// A read failure is not absence. Treating it as "no entry" would mint
/// and store a fresh key over one that may still decrypt every row.
#[test]
fn resolve_read_failure_is_not_absence_and_generates_nothing() {
    let mut keyring = FailingKeyring::new();
    keyring.fail_get = true;

    let err = resolve_install_key(&keyring).expect_err("a read failure must surface");
    assert!(err.to_string().contains("simulated read failure"), "{err}");
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY),
        None,
        "nothing may be generated or stored on the back of a failed read"
    );
}

/// A generated key that could not be stored must not be handed back:
/// the caller would encrypt rows under a key that is gone at next boot,
/// which is hazard H3 arriving through the write path instead of the
/// durability guard.
#[test]
fn resolve_write_failure_returns_no_unpersisted_key() {
    let mut keyring = FailingKeyring::new();
    keyring.fail_set_on = Some(INSTALL_KEY_ENTRY);

    let err = resolve_install_key(&keyring).expect_err("an unpersisted key must not resolve");
    assert!(err.to_string().contains("simulated write failure"), "{err}");
    assert_eq!(keyring.peek(INSTALL_KEY_ENTRY), None);
}

/// Parking is the first write of a rotation; if it fails, nothing has
/// changed yet and the current key must still be the only key.
#[test]
fn begin_rotation_park_failure_leaves_current_untouched() {
    let mut keyring = FailingKeyring::new();
    let old = hex::encode([0x11u8; 32]);
    keyring.seed(INSTALL_KEY_ENTRY, &old);
    keyring.fail_set_on = Some(INSTALL_KEY_PREV_ENTRY);

    let err = begin_install_key_rotation(&keyring).expect_err("parking is wired to fail");
    assert!(err.to_string().contains("simulated write failure"), "{err}");
    assert_eq!(keyring.peek(INSTALL_KEY_ENTRY), Some(old));
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        None,
        "a failed park leaves no parked entry behind"
    );
}

/// If the promote fails after parking, the store holds the outgoing key
/// in BOTH slots. That duplicate is the safe interruption state the
/// ordering exists to produce: every row still decrypts, and a later
/// resume or retire can proceed from a known state.
#[test]
fn begin_rotation_promote_failure_leaves_both_slots_on_the_old_key() {
    let mut keyring = FailingKeyring::new();
    let old = [0x22u8; 32];
    keyring.seed(INSTALL_KEY_ENTRY, &hex::encode(old));
    keyring.fail_set_on = Some(INSTALL_KEY_ENTRY);

    let err = begin_install_key_rotation(&keyring).expect_err("promoting is wired to fail");
    assert!(err.to_string().contains("simulated write failure"), "{err}");
    assert_eq!(keyring.peek(INSTALL_KEY_ENTRY), Some(hex::encode(old)));
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        Some(hex::encode(old)),
        "the parked duplicate is what makes the interruption survivable"
    );
    assert_eq!(
        resolve_previous_install_key(&keyring).expect("parked key resolves"),
        Some(old)
    );
}

/// Retiring is the one destructive step of a rotation, so a delete
/// failure must surface and leave the parked key in place — reporting
/// success would tell the caller the outgoing key is gone while rows
/// may still need it, or vice versa.
#[test]
fn retire_delete_failure_keeps_the_parked_key() {
    let mut keyring = FailingKeyring::new();
    let parked = hex::encode([0x33u8; 32]);
    keyring.seed(INSTALL_KEY_ENTRY, &hex::encode([0x44u8; 32]));
    keyring.seed(INSTALL_KEY_PREV_ENTRY, &parked);
    keyring.fail_delete = true;

    let err = retire_previous_install_key(&keyring).expect_err("deleting is wired to fail");
    assert!(
        err.to_string().contains("simulated delete failure"),
        "{err}"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        Some(parked),
        "the parked key survives a failed retire"
    );
}

/// A malformed CURRENT entry refuses both rotation entry points and is
/// never overwritten or parked over: it may still be the key every row
/// decrypts under.
#[test]
fn malformed_current_entry_refuses_begin_and_resume_without_writes() {
    // Begin: nothing may be parked and the malformed value stays.
    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_ENTRY, "not-hex");
    assert!(matches!(
        begin_install_key_rotation(&keyring),
        Err(SecurityError::KeyUnavailable(_))
    ));
    assert_eq!(keyring.peek(INSTALL_KEY_ENTRY).as_deref(), Some("not-hex"));
    assert_eq!(keyring.peek(INSTALL_KEY_PREV_ENTRY), None);

    // Resume: the parked key is fine but the promoted partner is not.
    let keyring = DurableStubKeyring::new();
    let parked = hex::encode([0x55u8; 32]);
    keyring.seed(INSTALL_KEY_ENTRY, "not-hex");
    keyring.seed(INSTALL_KEY_PREV_ENTRY, &parked);
    assert!(matches!(
        resume_install_key_rotation(&keyring),
        Err(SecurityError::KeyUnavailable(_))
    ));
    assert_eq!(keyring.peek(INSTALL_KEY_ENTRY).as_deref(), Some("not-hex"));
    assert_eq!(keyring.peek(INSTALL_KEY_PREV_ENTRY), Some(parked));
}

/// A legacy-only install has no current key to park: beginning a
/// rotation adopts its first key, parks nothing, and reports
/// `outgoing: None` — whose `Debug` rendering must say so without
/// printing the new secret.
#[test]
fn begin_rotation_without_current_adopts_first_key_and_parks_nothing() {
    let keyring = DurableStubKeyring::new();

    let rotation = begin_install_key_rotation(&keyring).expect("first adoption begins");
    assert_eq!(rotation.outgoing, None, "there was nothing to park");
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        None,
        "adoption must not fabricate a parked key"
    );
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY),
        Some(hex::encode(rotation.new_secret)),
        "the adopted key is the one handed back"
    );
    assert_eq!(
        resolve_previous_install_key(&keyring).expect("no parked key"),
        None
    );

    let rendered = format!("{rotation:?}");
    assert!(rendered.contains("<none>"), "{rendered}");
    assert!(
        !rendered.contains(&hex::encode(rotation.new_secret)),
        "Debug printed the adopted key: {rendered}"
    );
}

/// The refusal arm's `Debug` names the variant and nothing else, so a
/// log line can carry the reason without any key material beside it.
#[test]
fn refused_resolution_debug_names_the_variant_only() {
    let resolution = resolve_install_key(&InMemoryKeyring::new()).expect("refusal is not an error");
    assert_eq!(
        format!("{resolution:?}"),
        "InstallKeyResolution::RefusedNonDurableKeyring"
    );
}

/// Durability gates GENERATION, not loading: an entry that already
/// exists on a non-durable store is loaded (and a malformed one still
/// errors), because refusing to read a present key would strand rows
/// the operator can still decrypt in this process.
#[test]
fn existing_entry_on_non_durable_store_loads_and_malformed_still_errors() {
    let keyring = InMemoryKeyring::new();
    keyring
        .set_secret(INSTALL_KEY_ENTRY, &"cd".repeat(32))
        .unwrap();
    match resolve_install_key(&keyring).expect("a present entry resolves") {
        InstallKeyResolution::Ready { secret, source } => {
            assert_eq!(secret, [0xcdu8; 32]);
            assert_eq!(source, InstallKeySource::Loaded);
        }
        other => panic!("expected Ready, got {other:?}"),
    }

    let keyring = InMemoryKeyring::new();
    keyring.set_secret(INSTALL_KEY_ENTRY, "not-hex").unwrap();
    assert!(matches!(
        resolve_install_key(&keyring),
        Err(SecurityError::KeyUnavailable(_))
    ));
    assert_eq!(
        keyring.get_secret(INSTALL_KEY_ENTRY).unwrap().as_deref(),
        Some("not-hex"),
        "the malformed entry is never regenerated, durable or not"
    );
}

/// A read failure on the PARKED entry is not "nothing parked".
/// `resolve_previous_install_key` returning `Ok(None)` here would tell a
/// boot the outgoing key does not exist, and rows still under it would
/// read as undecryptable instead of prompting a retry.
#[test]
fn resolve_previous_read_failure_is_not_absence() {
    let mut keyring = FailingKeyring::new();
    keyring.seed(INSTALL_KEY_PREV_ENTRY, &hex::encode([0x66u8; 32]));
    keyring.fail_get_on = Some(INSTALL_KEY_PREV_ENTRY);

    let err = resolve_previous_install_key(&keyring)
        .expect_err("a failed parked-key read must surface, not read as absence");
    assert!(err.to_string().contains("simulated read failure"), "{err}");
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY),
        Some(hex::encode([0x66u8; 32])),
        "the parked key is untouched by a failed read"
    );
}

/// Beginning a rotation reads BOTH slots before writing either. A read
/// failure on the parked slot must refuse before anything is parked or
/// promoted — treating it as "nothing parked" would overwrite a parked
/// key whose sweep may not have finished. A read failure on the current
/// slot must likewise refuse: promoting without knowing the outgoing
/// key orphans every row under it.
#[test]
fn begin_rotation_read_failures_write_nothing() {
    for fail_on in [INSTALL_KEY_PREV_ENTRY, INSTALL_KEY_ENTRY] {
        let mut keyring = FailingKeyring::new();
        let old = hex::encode([0x77u8; 32]);
        keyring.seed(INSTALL_KEY_ENTRY, &old);
        keyring.fail_get_on = Some(fail_on);

        let err = begin_install_key_rotation(&keyring)
            .expect_err("a rotation read failure must refuse the rotation");
        assert!(
            err.to_string().contains("simulated read failure"),
            "fail_on {fail_on}: {err}"
        );
        assert_eq!(
            keyring.peek(INSTALL_KEY_ENTRY),
            Some(old),
            "fail_on {fail_on}: the current key must not be promoted over"
        );
        assert_eq!(
            keyring.peek(INSTALL_KEY_PREV_ENTRY),
            None,
            "fail_on {fail_on}: nothing may be parked on a failed read"
        );
    }
}

/// Resuming reads the promoted partner after the parked key. A read
/// failure there is not the "interrupted before promotion" state and
/// must not be reported as it: the operator guidance differs (retry
/// the read vs begin a fresh rotation), and neither slot may change.
#[test]
fn resume_read_failure_on_current_slot_changes_nothing() {
    let mut keyring = FailingKeyring::new();
    let current = hex::encode([0x88u8; 32]);
    let parked = hex::encode([0x99u8; 32]);
    keyring.seed(INSTALL_KEY_ENTRY, &current);
    keyring.seed(INSTALL_KEY_PREV_ENTRY, &parked);
    keyring.fail_get_on = Some(INSTALL_KEY_ENTRY);

    let err = resume_install_key_rotation(&keyring)
        .expect_err("a failed current-key read must refuse the resume");
    assert!(err.to_string().contains("simulated read failure"), "{err}");
    assert_eq!(keyring.peek(INSTALL_KEY_ENTRY), Some(current));
    assert_eq!(keyring.peek(INSTALL_KEY_PREV_ENTRY), Some(parked));
}

/// An all-zero stored key is publicly known key material, the hex twin
/// of a blank entry: no honest generation produces it (2^-256), so its
/// presence means a placeholder, a zeroed buffer persisted by another
/// writer, or tampering. Loading it would derive at-rest encryption
/// from a key anyone can guess. It must refuse like a malformed entry
/// — never regenerate, never overwrite — on the current slot, the
/// parked slot, and as a rotation's outgoing key. A near-zero key is
/// a real key and loads.
#[test]
fn all_zero_stored_install_key_is_refused_never_loaded_or_regenerated() {
    let zero = "00".repeat(32);

    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_ENTRY, &zero);
    let err = resolve_install_key(&keyring).expect_err("all-zero key must refuse");
    assert!(matches!(err, SecurityError::KeyUnavailable(_)), "{err}");
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY).as_deref(),
        Some(zero.as_str()),
        "the refused entry is never regenerated or overwritten"
    );

    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_PREV_ENTRY, &zero);
    assert!(matches!(
        resolve_previous_install_key(&keyring),
        Err(SecurityError::KeyUnavailable(_))
    ));
    assert_eq!(
        keyring.peek(INSTALL_KEY_PREV_ENTRY).as_deref(),
        Some(zero.as_str())
    );

    // Rotation must not park/promote past a zero outgoing key either.
    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_ENTRY, &zero);
    assert!(matches!(
        begin_install_key_rotation(&keyring),
        Err(SecurityError::KeyUnavailable(_))
    ));
    assert_eq!(
        keyring.peek(INSTALL_KEY_ENTRY).as_deref(),
        Some(zero.as_str())
    );
    assert_eq!(keyring.peek(INSTALL_KEY_PREV_ENTRY), None);

    // Near-zero is not zero.
    let mut near = [0u8; 32];
    near[31] = 1;
    let keyring = DurableStubKeyring::new();
    keyring.seed(INSTALL_KEY_ENTRY, &hex::encode(near));
    match resolve_install_key(&keyring).expect("near-zero key loads") {
        InstallKeyResolution::Ready { secret, source } => {
            assert_eq!(secret, near);
            assert_eq!(source, InstallKeySource::Loaded);
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

/// `begin_install_key_rotation` mints a fresh key and the caller then
/// re-encrypts every at-rest row under it. On a non-durable store that
/// key is gone at the next boot and every swept row is orphaned — the
/// same C1 hazard H3 `resolve_install_key` refuses generation for.
/// The sole production caller checks durability first, but the guard
/// belongs in the minting function itself so no future caller can
/// rotate into a volatile store by omission. Refusal must precede
/// every write, whether or not a current key exists.
#[test]
fn begin_rotation_refuses_non_durable_keyring_before_any_write() {
    // No current key: first adoption must not mint into volatile store.
    let keyring = InMemoryKeyring::new();
    let err = begin_install_key_rotation(&keyring)
        .expect_err("rotation into a non-durable store must refuse");
    assert!(matches!(err, SecurityError::KeyUnavailable(_)), "{err}");
    assert_eq!(keyring.get_secret(INSTALL_KEY_ENTRY).unwrap(), None);
    assert_eq!(keyring.get_secret(INSTALL_KEY_PREV_ENTRY).unwrap(), None);

    // Existing current key: neither slot may change.
    let keyring = InMemoryKeyring::new();
    let old = hex::encode([0xabu8; 32]);
    keyring.set_secret(INSTALL_KEY_ENTRY, &old).unwrap();
    assert!(matches!(
        begin_install_key_rotation(&keyring),
        Err(SecurityError::KeyUnavailable(_))
    ));
    assert_eq!(
        keyring.get_secret(INSTALL_KEY_ENTRY).unwrap().as_deref(),
        Some(old.as_str())
    );
    assert_eq!(keyring.get_secret(INSTALL_KEY_PREV_ENTRY).unwrap(), None);
}
