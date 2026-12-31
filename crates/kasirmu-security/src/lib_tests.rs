use super::*;

#[test]
fn in_memory_roundtrip() {
    let k = InMemoryKeyring::new();
    assert_eq!(k.get_secret("foo").unwrap(), None);

    k.set_secret("foo", "bar").unwrap();
    assert_eq!(k.get_secret("foo").unwrap(), Some("bar".into()));

    assert!(k.delete_secret("foo").unwrap());
    assert_eq!(k.get_secret("foo").unwrap(), None);
}

#[test]
fn in_memory_delete_nonexistent_returns_false() {
    let k = InMemoryKeyring::new();
    assert!(!k.delete_secret("nope").unwrap());
}

#[test]
fn in_memory_overwrite_existing() {
    let k = InMemoryKeyring::new();
    k.set_secret("key", "v1").unwrap();
    k.set_secret("key", "v2").unwrap();
    assert_eq!(k.get_secret("key").unwrap(), Some("v2".into()));
}

#[test]
fn in_memory_multiple_secrets() {
    let k = InMemoryKeyring::new();
    k.set_secret("a", "1").unwrap();
    k.set_secret("b", "2").unwrap();
    k.set_secret("c", "3").unwrap();
    assert_eq!(k.get_secret("a").unwrap(), Some("1".into()));
    assert_eq!(k.get_secret("b").unwrap(), Some("2".into()));
    assert_eq!(k.get_secret("c").unwrap(), Some("3".into()));
}

#[test]
fn in_memory_rotate_key_roundtrip() {
    let k = InMemoryKeyring::new();

    // First rotation — no existing key, no prev
    let info = k.rotate_key("test-key").unwrap();
    assert_eq!(info.key_name, "test-key");
    assert_eq!(info.key_bytes, 32);
    assert!(!info.created_at.is_empty());

    // Key should be set
    let secret = k.get_secret("test-key").unwrap().unwrap();
    assert_eq!(secret.len(), 64); // 32 bytes = 64 hex chars

    // Timestamp should be set
    let created = k.key_created_at("test-key").unwrap().unwrap();
    assert_eq!(created, info.created_at);

    // Second rotation — previous key should be archived
    let _info2 = k.rotate_key("test-key").unwrap();
    let prev = k.get_secret("test-key-prev").unwrap().unwrap();
    assert_eq!(prev, secret);
}

#[test]
fn in_memory_key_created_at_missing() {
    let k = InMemoryKeyring::new();
    assert_eq!(k.key_created_at("nonexistent").unwrap(), None);
}

#[test]
fn in_memory_rotate_key_returns_distinct_keys() {
    let k = InMemoryKeyring::new();

    k.rotate_key("k1").unwrap();
    k.rotate_key("k2").unwrap();

    let s1 = k.get_secret("k1").unwrap().unwrap();
    let s2 = k.get_secret("k2").unwrap().unwrap();
    assert_ne!(s1, s2, "two rotations should produce different keys");
}

#[test]
fn default_keyring_returns_something() {
    // "Should not panic" is the whole assertion — but headless Linux (CI
    // containers: no session D-Bus) makes the native connector fail with
    // KeyUnavailable BEFORE any InMemoryKeyring fallback, so .unwrap()
    // panicked there. Accept environment unavailability explicitly; every
    // other error still fails, and hosts WITH a keychain still prove the
    // call returns a handle.
    match default_keyring() {
        Ok(k) => {
            let _ = k; // presence is the point (original intent)
        }
        Err(crate::SecurityError::KeyUnavailable(_)) => {
            eprintln!("skipped: no native keyring reachable on this host");
        }
        Err(other) => panic!("default_keyring failed unexpectedly: {other:?}"),
    }
}

// ── Boundary / invariant tests for InMemoryKeyring ───────────────

/// Secret names are treated as opaque strings — the empty string
/// is a valid name (though semantically dubious). Pins the
/// behavior so a future change adding "name validation" is
/// deliberate, not accidental.
#[test]
fn in_memory_empty_name_roundtrip() {
    let k = InMemoryKeyring::new();
    k.set_secret("", "empty-name-secret").unwrap();
    assert_eq!(k.get_secret("").unwrap(), Some("empty-name-secret".into()));
    assert!(k.delete_secret("").unwrap());
    assert_eq!(k.get_secret("").unwrap(), None);
}

/// Blank is unconfigured, so the setter must refuse it rather than
/// store a present-but-blank secret: readers that key off presence
/// (device-binding HMAC signing takes `Some(s)` at face value) would
/// otherwise run on empty, publicly-known key material, and a blank
/// write over a real secret would silently destroy it. Clearing is
/// `delete_secret`'s job. A padded real secret is stored verbatim —
/// refusal is about blankness, not trimming.
#[test]
fn in_memory_blank_value_is_refused_and_never_clobbers() {
    let k = InMemoryKeyring::new();
    for blank in ["", "   ", "\t\n "] {
        let err = k.set_secret("flag", blank).expect_err("blank must refuse");
        assert!(matches!(err, SecurityError::KeyUnavailable(_)), "{err:?}");
        assert_eq!(
            k.get_secret("flag").unwrap(),
            None,
            "blank {blank:?} was stored as present"
        );
    }

    k.set_secret("flag", "real-secret").unwrap();
    assert!(k.set_secret("flag", "  ").is_err());
    assert_eq!(
        k.get_secret("flag").unwrap(),
        Some("real-secret".into()),
        "a refused blank write must not clobber the stored secret"
    );

    k.set_secret("flag", " pad ").unwrap();
    assert_eq!(k.get_secret("flag").unwrap(), Some(" pad ".into()));
}

/// Read-side twin of the blank-setter refusal: a legacy blank entry
/// (planted before the setter refused, or by another writer) must
/// read as absent, never `Some(blank)` — presence-keyed readers
/// (device-binding HMAC sign/verify) would otherwise run on empty,
/// publicly-known key material anyone can forge with. Absent is the
/// repair shape: sign mints a fresh secret, verify refuses, the
/// install key regenerates. A padded real secret reads verbatim.
#[test]
fn in_memory_legacy_blank_entry_reads_as_absent() {
    let k = InMemoryKeyring::new();
    for blank in ["", "   ", "\t\n "] {
        k.secrets
            .lock()
            .unwrap()
            .insert("flag".into(), blank.into());
        assert_eq!(
            k.get_secret("flag").unwrap(),
            None,
            "legacy blank {blank:?} must read as unconfigured"
        );
    }
    k.secrets
        .lock()
        .unwrap()
        .insert("flag".into(), " pad ".into());
    assert_eq!(k.get_secret("flag").unwrap(), Some(" pad ".into()));
}

/// Secret names containing path separators, slashes, dots, and
/// Unicode are stored verbatim — the keyring does not interpret
/// or sanitize names. Pins the API contract.
#[test]
fn in_memory_special_char_names_are_opaque() {
    let k = InMemoryKeyring::new();
    let weird_names = [
        "with/slash",
        "with\\backslash",
        "with.dot",
        "\u{4E2D}\u{6587}", // Chinese
        "with-trailing-space ",
        " leading-space",
        "name\twith\ttab",
    ];
    for (i, name) in weird_names.iter().enumerate() {
        let value = format!("v{i}");
        k.set_secret(name, &value).unwrap();
        assert_eq!(
            k.get_secret(name).unwrap(),
            Some(value.clone()),
            "name {name:?} should round-trip"
        );
    }
    // Names are case-sensitive: "Foo" != "foo".
    k.set_secret("Foo", "upper").unwrap();
    k.set_secret("foo", "lower").unwrap();
    assert_eq!(k.get_secret("Foo").unwrap(), Some("upper".into()));
    assert_eq!(k.get_secret("foo").unwrap(), Some("lower".into()));
}

/// Large name (1 KiB) and large value (100 KiB) roundtrip.
/// Pins behavior at non-trivial sizes; the in-memory store has
/// no implicit size limits.
#[test]
fn in_memory_large_name_and_value() {
    let k = InMemoryKeyring::new();
    let long_name: String = "a".repeat(1024);
    let long_value: String = "v".repeat(100 * 1024);
    k.set_secret(&long_name, &long_value).unwrap();
    let got = k.get_secret(&long_name).unwrap().unwrap();
    assert_eq!(got.len(), long_value.len());
    assert_eq!(got, long_value);
}

/// Repeated `set_secret` calls with the same name must overwrite
/// atomically — the final `get_secret` returns the last value.
/// Pins that there's no "append" semantic.
#[test]
fn in_memory_repeated_set_keeps_last_value() {
    let k = InMemoryKeyring::new();
    k.set_secret("k", "v1").unwrap();
    k.set_secret("k", "v2").unwrap();
    k.set_secret("k", "v3").unwrap();
    k.set_secret("k", "v4").unwrap();
    assert_eq!(k.get_secret("k").unwrap(), Some("v4".into()));
}

/// Deleting a key twice returns true then false — unlike the
/// "delete is idempotent" semantics some KV stores adopt.
/// Pins the current behavior so any future change is intentional.
#[test]
fn in_memory_double_delete_distinguishes_presence() {
    let k = InMemoryKeyring::new();
    k.set_secret("k", "v").unwrap();
    assert!(k.delete_secret("k").unwrap()); // first delete: was present
    assert!(!k.delete_secret("k").unwrap()); // second delete: was absent
}

/// Three consecutive rotations must produce three distinct
/// 64-char hex keys, and the `prev` slot must hold the
/// SECOND-most-recent value (not the first or the latest).
#[test]
fn in_memory_three_rotations_chain_prev_correctly() {
    let k = InMemoryKeyring::new();
    _ = k.rotate_key("chain").unwrap();
    let k1 = k.get_secret("chain").unwrap().unwrap();

    _ = k.rotate_key("chain").unwrap();
    let k2 = k.get_secret("chain").unwrap().unwrap();

    _ = k.rotate_key("chain").unwrap();
    let k3 = k.get_secret("chain").unwrap().unwrap();

    // All three keys are distinct (256-bit random — collision ~ 2^-128).
    assert_ne!(k1, k2);
    assert_ne!(k2, k3);
    assert_ne!(k1, k3);

    // All three keys are 64 hex chars (32 bytes).
    assert_eq!(k1.len(), 64);
    assert_eq!(k2.len(), 64);
    assert_eq!(k3.len(), 64);

    // All three keys parse as valid lowercase hex.
    for key in [&k1, &k2, &k3] {
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
    }

    // After three rotations: `chain` = k3, `chain-prev` = k2.
    // k1 was clobbered when rotation #2 archived k1 into "prev",
    // then rotation #3 archived k2 into "prev" — so k1 is gone.
    assert_eq!(k.get_secret("chain").unwrap().unwrap(), k3);
    assert_eq!(k.get_secret("chain-prev").unwrap().unwrap(), k2);
}

/// Successive rotation timestamps must be distinct. Pins the
/// invariant that `chrono::Utc::now()` has sub-millisecond
/// resolution — failures here would indicate a clock-source
/// regression on the platform. Polls with a 1 ms sleep until the
/// clock actually advances (all platforms' clock resolution is
/// sub-ms: Linux clock_gettime, Windows GetSystemTimeAsFileTime at
/// 100ns, macOS walltime_ns); the bounded deadline converts a broken
/// clock into a fast failed assertion instead of a hang.
#[test]
fn in_memory_rotation_timestamps_advance() {
    let k = InMemoryKeyring::new();
    let t1 = k.rotate_key("clk").unwrap().created_at;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let t2 = loop {
        let t = k.rotate_key("clk").unwrap().created_at;
        if t != t1 {
            break t;
        }
        if std::time::Instant::now() >= deadline {
            break t; // assert below reports the clock never advanced
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    assert_ne!(t1, t2, "two rotations should have distinct timestamps");
    // ISO 8601 round-trips through `chrono::DateTime::parse_from_rfc3339`.
    assert!(chrono::DateTime::parse_from_rfc3339(&t1).is_ok());
    assert!(chrono::DateTime::parse_from_rfc3339(&t2).is_ok());
}

/// `key_created_at` only returns a timestamp for keys that went
/// through `rotate_key`. A key inserted via `set_secret` has no
/// associated `-created-at` companion, so `key_created_at` returns
/// `None`. Pins that the default impl's suffix-append behavior is
/// the SOLE producer of timestamps.
#[test]
fn in_memory_key_created_at_requires_rotate() {
    let k = InMemoryKeyring::new();
    // Manual set_secret does NOT populate `-created-at`.
    k.set_secret("manually-set", "x").unwrap();
    assert_eq!(k.key_created_at("manually-set").unwrap(), None);

    // rotate_key DOES populate `-created-at`.
    let info = k.rotate_key("rotated-key").unwrap();
    assert_eq!(
        k.key_created_at("rotated-key").unwrap(),
        Some(info.created_at.clone())
    );

    // The raw key still has the 64-hex-char secret value, not a timestamp.
    let raw = k.get_secret("rotated-key").unwrap().unwrap();
    assert_eq!(raw.len(), 64);
}

/// 8 threads × 100 ops on disjoint keys → no panic, no race.
/// Pins the `InMemoryKeyring` Mutex-safety: 800 ops in parallel
/// must NOT race, lose writes, or panic.
#[test]
fn in_memory_concurrent_disjoint_keys_no_panic() {
    use std::sync::Arc;
    use std::thread;

    let k = Arc::new(InMemoryKeyring::new());
    let mut handles = Vec::new();

    for thread_idx in 0..8 {
        let k = Arc::clone(&k);
        handles.push(thread::spawn(move || {
            for op_idx in 0..100 {
                let name = format!("t{thread_idx}-k{op_idx}");
                let value = format!("v{thread_idx}-{op_idx}");
                k.set_secret(&name, &value).unwrap();
                let got = k.get_secret(&name).unwrap().unwrap();
                assert_eq!(got, value);
                if op_idx % 2 == 0 {
                    assert!(k.delete_secret(&name).unwrap());
                }
            }
        }));
    }

    for h in handles {
        h.join().expect("thread must not panic");
    }

    // After 800 ops: 50 even indices per thread were deleted
    // (8 threads × 50 = 400 deletions); 50 odd indices per
    // thread remain (8 × 50 = 400 secrets).
    for thread_idx in 0..8 {
        for op_idx in (0..100).filter(|i| i % 2 != 0) {
            let name = format!("t{thread_idx}-k{op_idx}");
            let value = format!("v{thread_idx}-{op_idx}");
            assert_eq!(
                k.get_secret(&name).unwrap(),
                Some(value),
                "missing key {name} after concurrent storm"
            );
        }
    }
}

// ── SEC-4: staged rotation ordering ──────────────────────────────
//
// A keyring whose `set_secret` fails only at the final promote step.
// The rotation must fail WITHOUT destroying the current key or the
// previous archive (the old ordering archived first, so a failure
// between archive and swap clobbered `{name}-prev`).
struct PromoteFailsKeyring {
    inner: InMemoryKeyring,
    target: &'static str,
}

impl Keyring for PromoteFailsKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        self.inner.get_secret(name)
    }
    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        if name == self.target {
            return Err(SecurityError::KeyUnavailable(
                "simulated promote failure".into(),
            ));
        }
        self.inner.set_secret(name, value)
    }
    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        self.inner.delete_secret(name)
    }
}

#[test]
fn rotate_failure_preserves_current_and_archive() {
    let k = PromoteFailsKeyring {
        inner: InMemoryKeyring::new(),
        target: "enc-key",
    };

    // Establish a current key and rotate once so `{enc-key}-prev`
    // exists too. The setup runs on the inner keyring — only the
    // rotation under test goes through the failing wrapper.
    k.inner.set_secret("enc-key", "original-current").unwrap();
    k.inner.rotate_key("enc-key").unwrap();
    let archived_prev = k.get_secret("enc-key-prev").unwrap().unwrap();
    assert_eq!(archived_prev, "original-current");

    // Second rotation fails at the final promote (name == "enc-key").
    let before = k.get_secret("enc-key").unwrap().unwrap();
    let err = k
        .rotate_key("enc-key")
        .expect_err("promote is wired to fail");
    assert!(err.to_string().contains("simulated promote failure"));

    // Current key unchanged. The archive step ran BEFORE the failed
    // swap, so `{enc-key}-prev` now holds the pre-rotation current —
    // exactly what a successful rotation would have archived. The old
    // ordering archived first without staging, so the same failure
    // would have left prev == current while reporting a new key.
    assert_eq!(
        k.get_secret("enc-key").unwrap().unwrap(),
        before,
        "current key must survive a failed promotion"
    );
    assert_eq!(
        k.get_secret("enc-key-prev").unwrap().unwrap(),
        before,
        "prev must hold the pre-rotation current (archive ran before the failed promote)"
    );

    // The fresh key is parked in staging for a later retry.
    assert!(k.get_secret("enc-key-staging").unwrap().is_some());
}

// ── Trait defaults, staged-rotation success, poisoned lock ──────────

/// The trait defaults are the production behaviour for every platform
/// backend that does not override them (macOS included): `is_durable`
/// must fail CLOSED so a future backend cannot claim durability by
/// omission (C1 hazard H3 — a generated key in a non-durable store is
/// gone at the next boot), and `key_created_at` must read the
/// `{name}-created-at` companion entry, not the key itself.
#[test]
fn trait_defaults_are_fail_closed_and_created_at_delegates() {
    let k = PromoteFailsKeyring {
        inner: InMemoryKeyring::new(),
        target: "never-written",
    };

    assert!(
        !k.is_durable(),
        "a backend that does not opt in must not be trusted with a generated key"
    );
    assert_eq!(k.key_created_at("enc-key").unwrap(), None);

    // The key alone is not a timestamp: only the companion entry counts.
    k.inner.set_secret("enc-key", "some-key").unwrap();
    assert_eq!(k.key_created_at("enc-key").unwrap(), None);

    k.inner
        .set_secret("enc-key-created-at", "2026-01-01T00:00:00Z")
        .unwrap();
    assert_eq!(
        k.key_created_at("enc-key").unwrap(),
        Some("2026-01-01T00:00:00Z".into())
    );
}

/// The SEC-4 staged rotation's SUCCESS path through the trait default
/// (the only rotation the platform backends have): the fresh key is
/// promoted, the outgoing key replaces the older archive, the
/// timestamp is recorded, and both staging slots are cleaned up. The
/// macOS fake-backend test pins the same path over that seam; this
/// pins the generic contract plus the two branches it does not reach —
/// replacing an existing archive, and a first rotation with nothing
/// to archive.
#[test]
fn trait_rotate_key_success_archives_promotes_and_cleans_staging() {
    let k = PromoteFailsKeyring {
        inner: InMemoryKeyring::new(),
        target: "never-written",
    };
    k.inner.set_secret("enc-key", "original-current").unwrap();
    k.inner.set_secret("enc-key-prev", "older-archive").unwrap();

    let info = k.rotate_key("enc-key").unwrap();
    assert_eq!(info.key_name, "enc-key");
    assert_eq!(info.key_bytes, 32);

    let current = k.get_secret("enc-key").unwrap().unwrap();
    assert_eq!(current.len(), 64, "32 bytes as hex");
    assert!(current.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(current, "original-current");
    assert_eq!(
        k.get_secret("enc-key-prev").unwrap(),
        Some("original-current".into()),
        "the outgoing key replaces the older archive"
    );
    assert_eq!(
        k.get_secret("enc-key-staging").unwrap(),
        None,
        "staging must not linger after a successful promote"
    );
    assert_eq!(
        k.get_secret("enc-key-staging-created-at").unwrap(),
        None,
        "the staging timestamp must not linger either"
    );
    assert_eq!(
        k.key_created_at("enc-key").unwrap(),
        Some(info.created_at.clone()),
        "the recorded timestamp is the one reported to the caller"
    );

    // A first rotation with nothing to archive fabricates no prev entry.
    let fresh = k.rotate_key("fresh-key").unwrap();
    assert_eq!(fresh.key_name, "fresh-key");
    assert_eq!(k.get_secret("fresh-key-prev").unwrap(), None);
    assert!(k.get_secret("fresh-key").unwrap().is_some());
}

/// A keyring whose deletes always fail, to drive the rotation cleanup
/// step's best-effort contract.
struct DeleteFailsKeyring {
    inner: InMemoryKeyring,
}

impl Keyring for DeleteFailsKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        self.inner.get_secret(name)
    }
    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        self.inner.set_secret(name, value)
    }
    fn delete_secret(&self, _name: &str) -> Result<bool, SecurityError> {
        Err(SecurityError::KeyUnavailable(
            "simulated delete failure".into(),
        ))
    }
}

/// Cleanup runs AFTER the promote, so a cleanup failure must not report
/// the rotation as failed: the new key is already current, and a caller
/// told "rotation failed" would retry against a state it misreads. The
/// leftover staging slot is harmless — the next rotation overwrites it.
#[test]
fn trait_rotate_key_cleanup_failure_does_not_unrotate() {
    let k = DeleteFailsKeyring {
        inner: InMemoryKeyring::new(),
    };
    k.inner.set_secret("enc-key", "original-current").unwrap();

    let info = k
        .rotate_key("enc-key")
        .expect("a cleanup failure after promote is not a rotation failure");
    assert_eq!(info.key_name, "enc-key");
    let current = k.get_secret("enc-key").unwrap().unwrap();
    assert_ne!(current, "original-current", "the promote really happened");
    assert_eq!(
        k.get_secret("enc-key-prev").unwrap(),
        Some("original-current".into())
    );
    assert!(
        k.get_secret("enc-key-staging").unwrap().is_some(),
        "the staging slot is left behind, to be overwritten by the next rotation"
    );
}

/// Failures BEFORE the promote (parking the fresh key, archiving the
/// current one) must leave both the current key and the previous
/// archive exactly as they were — that is the whole point of staging.
#[test]
fn trait_rotate_key_early_write_failure_preserves_current_and_archive() {
    for target in [
        "enc-key-staging",
        "enc-key-staging-created-at",
        "enc-key-prev",
    ] {
        let k = PromoteFailsKeyring {
            inner: InMemoryKeyring::new(),
            target,
        };
        k.inner.set_secret("enc-key", "original-current").unwrap();
        k.inner.set_secret("enc-key-prev", "older-archive").unwrap();

        let err = k
            .rotate_key("enc-key")
            .expect_err("the targeted write is wired to fail");
        assert!(
            err.to_string().contains("simulated promote failure"),
            "target {target}: {err}"
        );
        assert_eq!(
            k.get_secret("enc-key").unwrap(),
            Some("original-current".into()),
            "target {target}: the current key must survive"
        );
        assert_eq!(
            k.get_secret("enc-key-prev").unwrap(),
            Some("older-archive".into()),
            "target {target}: the archive must not be clobbered before the promote"
        );
    }
}

/// A poisoned in-memory lock means a thread panicked mid-mutation, so
/// the map's state is unknown. Every operation must REFUSE with
/// `KeyUnavailable` rather than panic (crashing a boot path) or recover
/// the guard and serve possibly half-written secrets.
#[test]
fn poisoned_in_memory_lock_refuses_every_operation() {
    let k = std::sync::Arc::new(InMemoryKeyring::new());
    k.set_secret("enc-key", "value").unwrap();

    let poisoner = std::sync::Arc::clone(&k);
    let joined = std::thread::spawn(move || {
        let _guard = poisoner.secrets.lock().unwrap();
        panic!("poison the lock");
    })
    .join();
    assert!(joined.is_err(), "the poisoning thread must have panicked");

    let results: [Result<(), SecurityError>; 5] = [
        k.get_secret("enc-key").map(|_| ()),
        k.set_secret("enc-key", "other"),
        k.delete_secret("enc-key").map(|_| ()),
        k.rotate_key("enc-key").map(|_| ()),
        k.key_created_at("enc-key").map(|_| ()),
    ];
    for result in results {
        assert!(
            matches!(
                result,
                Err(SecurityError::KeyUnavailable(ref message))
                    if message.contains("lock poisoned")
            ),
            "a poisoned lock must refuse, got {result:?}"
        );
    }
}

/// A keyring whose read of the CURRENT key fails, to drive the archive
/// step's read. Other reads (assertions included) go through.
struct ArchiveReadFailsKeyring {
    inner: InMemoryKeyring,
}

impl Keyring for ArchiveReadFailsKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        if name == "enc-key" {
            return Err(SecurityError::KeyUnavailable(
                "simulated archive read failure".into(),
            ));
        }
        self.inner.get_secret(name)
    }
    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        self.inner.set_secret(name, value)
    }
    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        self.inner.delete_secret(name)
    }
}

/// If the current key cannot be READ for archiving, the rotation must
/// refuse before the promote: promoting anyway would replace the only
/// copy of a key that may still decrypt rows, with nothing archived.
/// The fresh key stays parked in staging for a later retry.
#[test]
fn trait_rotate_key_archive_read_failure_refuses_promote() {
    let k = ArchiveReadFailsKeyring {
        inner: InMemoryKeyring::new(),
    };
    k.inner.set_secret("enc-key", "original-current").unwrap();
    k.inner.set_secret("enc-key-prev", "older-archive").unwrap();

    let err = k
        .rotate_key("enc-key")
        .expect_err("an unreadable current key must refuse the rotation");
    assert!(
        err.to_string().contains("simulated archive read failure"),
        "{err}"
    );
    assert_eq!(
        k.inner.get_secret("enc-key").unwrap(),
        Some("original-current".into()),
        "the current key must survive a refused rotation"
    );
    assert_eq!(
        k.inner.get_secret("enc-key-prev").unwrap(),
        Some("older-archive".into()),
        "the archive must not be clobbered when the current key is unreadable"
    );
    assert!(
        k.inner.get_secret("enc-key-staging").unwrap().is_some(),
        "the fresh key stays parked in staging for a retry"
    );
}

/// The timestamp write runs AFTER the promote, so its failure is the
/// one rotation error that arrives with the new key already current.
/// Pin that contract: the error surfaces (a stale timestamp must not
/// pass silently), the outgoing key is archived, and the staging slot
/// is left for the next rotation to overwrite — a caller retrying on
/// the error rotates again from a known state, it does not lose a key.
#[test]
fn trait_rotate_key_created_at_failure_surfaces_after_promote() {
    let k = PromoteFailsKeyring {
        inner: InMemoryKeyring::new(),
        target: "enc-key-created-at",
    };
    k.inner.set_secret("enc-key", "original-current").unwrap();

    let err = k
        .rotate_key("enc-key")
        .expect_err("the timestamp write is wired to fail");
    assert!(
        err.to_string().contains("simulated promote failure"),
        "{err}"
    );

    let current = k.get_secret("enc-key").unwrap().unwrap();
    assert_ne!(
        current, "original-current",
        "the promote already happened when the timestamp write failed"
    );
    assert_eq!(current.len(), 64, "32 bytes as hex");
    assert_eq!(
        k.get_secret("enc-key-prev").unwrap(),
        Some("original-current".into()),
        "the outgoing key was archived before the promote"
    );
    assert_eq!(
        k.key_created_at("enc-key").unwrap(),
        None,
        "no timestamp was recorded for the promoted key"
    );
    assert!(
        k.get_secret("enc-key-staging").unwrap().is_some(),
        "cleanup never ran, so staging is left for the next rotation"
    );
}

/// A legacy blank entry (stored before the setter refused blank, or
/// by another tool) must not make rotation fail: rotation is the
/// repair path for a blank key. The blank current value is
/// unconfigured, so there is nothing worth archiving to `-prev` —
/// archiving it would also trip the blank-setter refusal.
#[test]
fn trait_rotate_key_repairs_legacy_blank_entry() {
    struct BlankCurrentKeyring {
        inner: InMemoryKeyring,
    }
    impl Keyring for BlankCurrentKeyring {
        fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
            match self.inner.get_secret(name)? {
                Some(value) => Ok(Some(value)),
                // The legacy blank current entry, until rotation
                // promotes a real key over it.
                None if name == "enc-key" => Ok(Some("   ".into())),
                None => Ok(None),
            }
        }
        fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
            self.inner.set_secret(name, value)
        }
        fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
            self.inner.delete_secret(name)
        }
    }

    let k = BlankCurrentKeyring {
        inner: InMemoryKeyring::new(),
    };
    let info = k
        .rotate_key("enc-key")
        .expect("rotation must repair a legacy blank entry, not refuse");
    assert_eq!(info.key_bytes, 32);
    let current = k.inner.get_secret("enc-key").unwrap().unwrap();
    assert_eq!(current.len(), 64, "32 bytes as hex");
    assert_eq!(
        k.inner.get_secret("enc-key-prev").unwrap(),
        None,
        "a blank current value is unconfigured: nothing to archive"
    );
}

/// The store holds live secret material, so its `Debug` must redact
/// like `InstallKeyResolution` does: a derived `Debug` prints every
/// stored name and value into any log line, panic message or `dbg!`
/// that formats the keyring; values must never appear.
#[test]
fn in_memory_debug_redacts_stored_secrets() {
    let k = InMemoryKeyring::new();
    k.set_secret("api-key", "sk-live-do-not-print-me").unwrap();
    k.set_secret("other", "second-secret-value").unwrap();
    let rendered = format!("{k:?}");
    assert!(
        !rendered.contains("sk-live-do-not-print-me"),
        "Debug printed a stored secret: {rendered}"
    );
    assert!(
        !rendered.contains("second-secret-value"),
        "Debug printed a stored secret: {rendered}"
    );
    assert!(
        rendered.contains("<redacted>"),
        "Debug must show secrets are present without showing them: {rendered}"
    );
}

/// The in-memory override must match the trait default here: a legacy
/// blank current entry is unconfigured, so rotation archives nothing —
/// archiving the blank would clobber a real `-prev` archive with a
/// value that reads back as absent, destroying the only copy of the
/// outgoing key.
#[test]
fn in_memory_rotate_does_not_archive_blank_over_prev() {
    let k = InMemoryKeyring::new();
    k.set_secret("enc-key-prev", "real-archive").unwrap();
    k.secrets
        .lock()
        .unwrap()
        .insert("enc-key".into(), "   ".into());
    let info = k
        .rotate_key("enc-key")
        .expect("rotation must repair a legacy blank entry, not refuse");
    assert_eq!(info.key_bytes, 32);
    assert_eq!(k.get_secret("enc-key").unwrap().unwrap().len(), 64);
    assert_eq!(
        k.get_secret("enc-key-prev").unwrap(),
        Some("real-archive".into()),
        "a blank current value must not clobber the archived key"
    );
}

/// The in-memory `key_created_at` override reads the companion entry
/// directly, so it must apply the same blank-as-absent rule the trait
/// default gets from `get_secret`: a legacy blank timestamp is
/// unconfigured, never `Some(blank)` for a presence-keyed reader to
/// parse or compare.
#[test]
fn in_memory_key_created_at_blank_companion_reads_as_absent() {
    let k = InMemoryKeyring::new();
    k.secrets
        .lock()
        .unwrap()
        .insert("enc-key-created-at".into(), "   ".into());
    assert_eq!(k.key_created_at("enc-key").unwrap(), None);
}
