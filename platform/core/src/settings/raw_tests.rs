//! Tests for the sealed ingest policy and the funnelled settings accessors.
//!
//! These prove the CONTRACT, not any lane's behaviour. Two of the three
//! funnelled accessors do have production callers now — the stamped variant
//! `set_with_policy_and_stamp` from sync ingest
//! (`platform/sync/src/queue.rs:1261` and
//! `platform/sync/src/queue/legacy_apply.rs:331`, RemoteSync),
//! `set_with_policy` from the bridge restore door
//! (`crates/kasirmu-bridge/src/data.rs:1371`, PortablePackage), and
//! `load_exportable` from the bridge export door (`data.rs:513`) — while `set_batch_with_policy` still has none, because the
//! CLI `.kasirpkg` lane asks the policy directly and has no platform-core
//! dependency edge. Each of those lanes pins its own behaviour in its own
//! suite, so the questions here are only (a) does a refusal refuse, (b) is it
//! the POLICY doing the filtering rather than the predicate alone, and (c) does
//! the unfiltered `load_all` still see every row, which is what keeps feature
//! pruning alive. Helpers come from `settings::test_helpers::fresh`, the same
//! in-memory `settings` table the rest of this module's tests use.

use super::*;
use crate::settings::keys;
use crate::settings::test_helpers::fresh;

/// A refusal refuses: `RemoteSync` must not write a deny-listed key, and the
/// row that was already there must survive untouched.
#[test]
fn remote_sync_refusal_writes_nothing_and_keeps_the_existing_value() {
    let conn = fresh();
    Settings::set(&conn, keys::MACHINE_ID, "own-machine-fingerprint").unwrap();

    let written = Settings::set_with_policy(
        &conn,
        keys::MACHINE_ID,
        "from-foreign-source",
        IngestPolicy::RemoteSync,
    )
    .unwrap();
    assert!(
        !written,
        "RemoteSync must refuse machine_id, the device-bound KDF factor"
    );
    assert_eq!(
        Settings::get(&conn, keys::MACHINE_ID).unwrap().as_deref(),
        Some("own-machine-fingerprint"),
        "a refusal must leave the pre-existing value byte-identical"
    );
}

/// The same key under the same predicate, admitted: it is the POLICY that
/// filters, not the predicate. Without this pair the first test could be
/// satisfied by an accessor that refuses everything.
#[test]
fn trusted_local_admits_the_key_the_other_policies_refuse() {
    let conn = fresh();
    let written = Settings::set_with_policy(
        &conn,
        keys::MACHINE_ID,
        "minted-locally",
        IngestPolicy::TrustedLocal,
    )
    .unwrap();
    assert!(written, "TrustedLocal is the lane that owns these keys");
    assert_eq!(
        Settings::get(&conn, keys::MACHINE_ID).unwrap().as_deref(),
        Some("minted-locally")
    );
    // And the two untrusted policies refuse that very key on the same row.
    for policy in [IngestPolicy::PortablePackage, IngestPolicy::RemoteSync] {
        let refused = Settings::set_with_policy(&conn, keys::MACHINE_ID, "x", policy).unwrap();
        assert!(!refused, "{policy:?} must refuse machine_id");
        assert_eq!(
            Settings::get(&conn, keys::MACHINE_ID).unwrap().as_deref(),
            Some("minted-locally"),
            "the refusal must not have touched the value"
        );
    }
}

/// `load_exportable` is a strict subset of `load_all`, and `load_all` is
/// UNCHANGED. The second half is the load-bearing one: `load_all` is also the
/// internal accessor behind `load_features` / `prune_stale_features`, so if
/// anyone ever "simplifies" the two functions together, feature pruning starts
/// reading a filtered table and this assertion is what catches it.
#[test]
fn load_exportable_is_a_strict_subset_and_load_all_still_sees_everything() {
    let conn = fresh();
    Settings::set(&conn, keys::STORE_NAME, "Warung Sedap").unwrap();
    let guarded: Vec<&str> = keys::SECRET_KEY_DENY_LIST
        .iter()
        .chain(keys::NON_EXPORTABLE_DEVICE_KEYS.iter())
        .copied()
        .collect();
    assert!(!guarded.is_empty(), "the shared lists must be populated");
    for key in &guarded {
        Settings::set(&conn, key, "value").unwrap();
    }

    let all = Settings::load_all(&conn).unwrap();
    let portable = Settings::load_exportable(&conn).unwrap();

    // load_all: every row, guarded ones included — the internal accessor is
    // not an egress surface.
    assert_eq!(
        all.len(),
        guarded.len() + 1,
        "load_all must return every row"
    );
    for key in &guarded {
        assert!(all.iter().any(|(k, _)| k == key), "load_all lost {key}");
    }
    // load_exportable: the ordinary row survives, nothing guarded travels.
    assert_eq!(portable.len(), 1, "only the ordinary row may be exported");
    assert_eq!(portable[0].0, keys::STORE_NAME);
    assert_eq!(portable[0].1, "Warung Sedap", "and it keeps its value");
    for key in &guarded {
        assert!(
            !portable.iter().any(|(k, _)| k == key),
            "load_exportable leaked {key}"
        );
    }
    assert!(portable.len() < all.len(), "strict subset");
}

/// Warn-and-continue at batch scale: a mixed batch under a filtering policy
/// returns `Ok(())`, writes the permitted rows, and skips the refused ones —
/// no abort, no error, no counter.
#[test]
fn set_batch_with_policy_writes_permitted_rows_and_skips_refused_ones() {
    let conn = fresh();
    Settings::set(&conn, keys::LOCAL_API_SECRET, "own-secret").unwrap();
    let rows: Vec<(String, String)> = [
        (keys::STORE_NAME, "Packaged Store"),
        (keys::DEFAULT_CURRENCY, "IDR"),
        (keys::LOCAL_API_SECRET, "from-package"),
        (keys::SYNC_TERMINAL_SECRET, "from-package"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();

    let tx = conn.unchecked_transaction().unwrap();
    Settings::set_batch_with_policy(&tx, &rows, IngestPolicy::PortablePackage).unwrap();
    tx.commit().unwrap();

    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("Packaged Store")
    );
    assert_eq!(
        Settings::get(&conn, keys::DEFAULT_CURRENCY)
            .unwrap()
            .as_deref(),
        Some("IDR")
    );
    assert_eq!(
        Settings::get(&conn, keys::LOCAL_API_SECRET)
            .unwrap()
            .as_deref(),
        Some("own-secret"),
        "the refused row must not have been written"
    );
    assert_eq!(
        Settings::get(&conn, keys::SYNC_TERMINAL_SECRET)
            .unwrap()
            .as_deref(),
        None,
        "a refused key must not be created either"
    );
}

/// The asymmetry this policy deliberately encodes: the lifecycle-manager
/// prefixes (`local_api.*`, `lan_server.*`) are refused by the untrusted
/// policies and admitted locally.
///
/// Every lane asks the ONE predicate now, which is what this test pins:
/// `Settings::load_exportable` and both ingest arms reach it through
/// [`IngestPolicyKind::admits`] (so the GUI export, the CLI `.kasirpkg` gate in
/// `crates/kasirmu-cli/src/commands/kasirpkg.rs` and sync ingest in
/// `platform/sync/src/queue.rs` all refuse it), the tablet write funnel calls
/// `is_manager_owned_key` directly, and the desktop bridge refuses through its
/// `managed_key_owner` in `crates/kasirmu-bridge/src/settings.rs` — which adds only
/// the owner label the refusal message shows and keeps no prefix of its own.
/// No lane carries a prefix list, so a third manager-owned prefix joins this
/// predicate and refuses everywhere at once. There is no bridge-local
/// `is_managed_key` to grep for: it was the duplicate, and it is deleted.
#[test]
fn manager_owned_prefixes_follow_the_policy() {
    for key in [
        "local_api.enabled",
        "lan_server.bind",
        "local_api.secret",
        "lan_client.server_addr",
    ] {
        assert!(is_manager_owned_key(key), "{key} is manager-owned");
        assert!(!is_manager_owned_key(keys::STORE_NAME), "store.name is not");
        assert!(
            !IngestPolicy::PortablePackage.admits(key),
            "PortablePackage must refuse {key}"
        );
        assert!(
            !IngestPolicy::RemoteSync.admits(key),
            "RemoteSync must refuse {key}"
        );
        assert!(
            IngestPolicy::TrustedLocal.admits(key),
            "TrustedLocal must admit {key} — the managers write these themselves"
        );
    }
}
/// A settings key is a producer-minted identity: every consumer reads the
/// exact declared spelling, so a blank, padded, interior-whitespace or
/// control spelling names a phantom row no reader will ever find. The
/// deny-list fold already refuses near-miss spellings OF A REFUSED key
/// (`" license.api_key "`), but an ordinary key in sloppy clothing was
/// ADMITTED by both untrusted lanes: egress exported it verbatim, the
/// package distinct-key preflight counted each padding variant as a
/// distinct admitted key (enough variants skip the whole settings arm
/// aggregated), and the empty key even persisted — the bounds charset
/// check is vacuously true on `""`. Exact spellings must keep travelling.
#[test]
fn inexact_settings_key_spellings_are_refused_by_the_untrusted_lanes() {
    let conn = fresh();
    Settings::set(&conn, keys::STORE_NAME, "Warung Sedap").unwrap();
    for key in [
        "",
        "   ",
        " store.name",
        "store.name ",
        "store name",
        "\tstore.name\n",
        "store\u{7}.name",
        "\u{1b}store.name",
        "store.name\u{7f}",
        // Deny-list bypass spellings: refused before, must stay refused.
        " license.api_key ",
        " machine_id ",
    ] {
        for policy in [IngestPolicy::PortablePackage, IngestPolicy::RemoteSync] {
            assert!(
                !policy.admits(key),
                "{policy:?} must refuse the inexact spelling {key:?}"
            );
            let written = Settings::set_with_policy(&conn, key, "from-package", policy).unwrap();
            assert!(!written, "{policy:?} must not persist {key:?}");
            assert_eq!(
                Settings::get(&conn, key).unwrap(),
                None,
                "{policy:?} created the phantom row {key:?}"
            );
        }
        assert!(
            IngestPolicy::TrustedLocal.admits(key),
            "TrustedLocal owns the local table and must not filter {key:?}"
        );
        // A phantom row already in the table (legacy or hand-planted)
        // must not leave in a package either.
        Settings::set(&conn, key, "phantom").unwrap();
    }
    let portable = Settings::load_exportable(&conn).unwrap();
    assert_eq!(
        portable,
        vec![(keys::STORE_NAME.to_string(), "Warung Sedap".to_string())],
        "only the exact ordinary row may travel"
    );
    // Legitimate exact portable keys are untouched, dynamic suffixes too.
    for key in [
        keys::STORE_NAME,
        keys::UI_LOCALE,
        "tax.rounding_mode",
        "feature.example",
        "auth.device_ids.user-1",
    ] {
        assert!(
            IngestPolicy::PortablePackage.admits(key),
            "exact portable key {key:?} must still travel"
        );
    }
}

// -- SECURITY: can an untrusted lane forge the audit-sweep marker? --------
//
// `audit_log_immutable_delete` (migration 20260920) raises UNLESS the
// `audit.retention_sweep_active` row exists in `settings`. The sweep holds that
// marker only inside its own transaction, which stops another connection seeing
// it COINCIDENTALLY -- but it does not stop an attacker writing the key on their
// own connection and leaving it there. If either untrusted ingest lane admits
// the key, the immutability trigger becomes a general bypass: forge the marker,
// then DELETE the audit trail the trigger exists to protect.
#[test]
fn the_audit_sweep_marker_is_refused_by_the_untrusted_lanes() {
    // Spelled out rather than imported: `kasirmu-core` depends on THIS crate, so
    // the reverse edge would be a cycle. The literal is pinned against its
    // definition by `the_sweep_marker_literal_matches_its_definition` in
    // `kasirmu-core`, which reads both files.
    let marker = "audit.retention_sweep_active";
    assert!(
        !IngestPolicy::PortablePackage.admits(marker),
        "a .kasirpkg must not be able to forge the audit-sweep marker: doing so 
         permits deleting the audit trail the immutability trigger protects"
    );
    assert!(
        !IngestPolicy::RemoteSync.admits(marker),
        "a sync payload must not be able to forge the audit-sweep marker"
    );
    // TrustedLocal must KEEP admitting it: the sweep runs on the local
    // connection and writes this key itself.
    assert!(
        IngestPolicy::TrustedLocal.admits(marker),
        "filtering this key locally would break the sweep"
    );

    // And the two spellings must agree — the core constant and this crate's.
    assert_eq!(
        marker,
        keys::AUDIT_SWEEP_MARKER_KEY,
        "the sweep marker is written by kasirmu-core and refused by this crate; 
         the two literals are one key and must not drift"
    );
}

// ── Cleartext-credential refusal at the tracked funnel ───────────────────

/// The write face of the credential deny list: `set_tracked` — the one door
/// all three renderer-reachable funnels (desktop bridge single write, desktop
/// bridge batch, tablet set_setting) pass through — refuses every key on
/// [`keys::SECRET_KEY_DENY_LIST`] with an ERROR (not the ingest policy's
/// warn-and-skip), names the key in the message and never the value, and
/// writes nothing. Iterating the live list (minus the named exception) means
/// a deny-list key another worker registers is covered here the moment it
/// lands — that composition is intended, not a conflict.
#[test]
fn set_tracked_refuses_every_deny_listed_credential_as_an_error() {
    let conn = fresh();
    assert!(
        !keys::SECRET_KEY_DENY_LIST.is_empty(),
        "the shared deny list must be populated"
    );
    let mut refused = 0usize;
    for key in keys::SECRET_KEY_DENY_LIST {
        if *key == keys::SMTP_CONFIG {
            continue; // the one funnel-written exception, proven below
        }
        let err = Settings::set_tracked(&conn, key, "leaked-credential-value", "term-a")
            .expect_err("a deny-listed credential must be refused with an error");
        let msg = err.to_string();
        assert!(
            msg.contains(key),
            "the refusal must name the key, got: {msg}"
        );
        assert!(
            !msg.contains("leaked-credential-value"),
            "the refusal must never echo the value (log-lane leak), got: {msg}"
        );
        assert_eq!(
            Settings::get(&conn, key).unwrap(),
            None,
            "a refusal must not write the row"
        );
        refused += 1;
    }
    // A floor, not an exact count: the list grows, it does not shrink.
    assert!(
        refused >= 16,
        "the refusal must cover the real deny list, refused {refused}"
    );
}

/// Positive control for the refusal above: an ordinary key still writes
/// through the tracked funnel, so the guard cannot be satisfied by an
/// accessor that refuses everything.
#[test]
fn set_tracked_still_writes_ordinary_keys() {
    let conn = fresh();
    Settings::set_tracked(&conn, keys::STORE_NAME, "Warung Sedap", "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("Warung Sedap")
    );
}

/// The named exception: `smtp_config` is deny-listed but legitimately
/// funnel-written — both shells merge its password JSON upstream and then
/// write the merged blob through the tracked path so the ADR #22 delta still
/// records the change — so the refusal must except it by name.
#[test]
fn set_tracked_exception_still_writes_smtp_config() {
    let conn = fresh();
    Settings::set_tracked(&conn, keys::SMTP_CONFIG, "{\"password\":\"pw\"}", "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, keys::SMTP_CONFIG).unwrap().as_deref(),
        Some("{\"password\":\"pw\"}")
    );
}

/// DECISION PIN — the asymmetry between the folded deny list and the
/// exactly-matched exception. This is a security decision, not an accident of
/// implementation, and it is what the two halves below are here to keep apart.
///
/// Folded half: `keys::is_secret_setting_key` trims and ASCII-case-folds the
/// candidate, so `STRIPE.API_KEY` and `"stripe.api_key "` are refused by the
/// funnel where a case- and whitespace-exact match used to admit them — the
/// settings table is TEXT under BINARY collation, so those are distinct rows
/// that used to read straight back over IPC.
///
/// Exact half: the exception is compared against the RAW key, so no variant of
/// `smtp_config` inherits it — `SMTP_CONFIG`, `"smtp_config "` and
/// `" Smtp_Config"` are refused like any other credential. Folding the
/// exception the same way would hand back the exact bypass the fold just
/// closed, because an exception to a security guard is the narrowest thing in
/// the guard. The cost is that a hand-written variant of the legitimate key is
/// refused rather than admitted: a support annoyance, not a hole, and a
/// theoretical one — both shells write that key from code as an exact constant.
///
/// The other edge of the pair — the legitimate key in exact form IS admitted
/// through this funnel — is already pinned by
/// `set_tracked_exception_still_writes_smtp_config` above, and is not restated
/// here — nor are the in-tx and batch forms of the same admission.
#[test]
fn decision_pin_the_credential_exception_is_matched_exactly() {
    let conn = fresh_with_delta();
    // Every spelling below IS on the deny list once the candidate is folded;
    // none of them is the exception, because the exception is matched raw.
    let near_misses = [
        "SMTP_CONFIG",    // the exception, uppercased
        "smtp_config ",   // the exception, padded
        " Smtp_Config",   // both at once
        "STRIPE.API_KEY", // another deny-listed key
        "stripe.api_key ",
    ];
    for key in near_misses {
        assert!(
            keys::is_secret_setting_key(key),
            "the folded predicate must flag {key:?}, or this case proves nothing"
        );
        let msg = Settings::cleartext_credential_refusal(key).unwrap_or_else(|| {
            panic!("{key:?} must be refused: it is deny-listed but is not the exact exception")
        });
        assert!(
            msg.contains(key),
            "the refusal must name the key as handed to it, got: {msg}"
        );
        let err = Settings::set_tracked(&conn, key, "leaked-credential-value", "term-a")
            .expect_err("a near-miss of a deny-listed key must be refused, not written");
        assert!(
            !err.to_string().contains("leaked-credential-value"),
            "the refusal must never echo the value, got: {err}"
        );
        assert_eq!(
            Settings::get(&conn, key).unwrap(),
            None,
            "a refusal must not write the row for {key:?}"
        );
        assert_eq!(
            Settings::get_version(&conn, key, "term-a").unwrap(),
            None,
            "a refusal must not write a delta for {key:?}"
        );
    }
    // The exception key is still FLAGGED by the predicate in every casing — it
    // is only the funnel's byte-exact comparison that lets the one spelling
    // through, so casing can never widen the exception from either side.
    assert!(
        keys::is_secret_setting_key("SMTP_CONFIG"),
        "the folded predicate must keep flagging the exception key too"
    );
}

/// The bare face refuses BEFORE it opens its transaction: a caller that is
/// already inside one and asks `set_tracked` with a deny-listed key gets the
/// refusal — the same words the in-tx form raises — and never the rusqlite
/// "cannot start a transaction within a transaction" error, whose exact
/// wording rusqlite 0.31 does not guarantee. Until 12-09-26 the begin came
/// first, so an in-transaction caller got the nested-BEGIN failure instead
/// of the refusal; this test pins the order. Only the refusal face is
/// pinned — the nested-BEGIN error itself is unspecified in rusqlite 0.31,
/// so its presence is asserted by absence of the refusal, never by wording.
#[test]
fn set_tracked_refuses_before_it_begins_when_a_transaction_is_already_open() {
    let conn = fresh_with_delta();
    // The caller's own transaction, held open across the bare call.
    let held = conn.unchecked_transaction().unwrap();
    let err = Settings::set_tracked(&conn, keys::STRIPE_API_KEY, "sk_live_leaked", "term-a")
        .expect_err("a deny-listed credential must be refused even inside a transaction");
    let msg = err.to_string();
    assert!(
        msg.contains(keys::STRIPE_API_KEY),
        "the caller must see the refusal, which names the key, got: {msg}"
    );
    assert!(
        !msg.contains("sk_live_leaked"),
        "the refusal must never echo the value, got: {msg}"
    );
    assert!(
        !msg.contains("within a transaction"),
        "the nested-BEGIN error must not be the answer a caller gets, got: {msg}"
    );
    // The refusal must have changed nothing: commit the caller's
    // transaction ANYWAY, so a write that had already landed would show.
    held.commit().unwrap();
    assert_eq!(
        Settings::get(&conn, keys::STRIPE_API_KEY).unwrap(),
        None,
        "a refusal must not write the row"
    );
    assert_eq!(
        Settings::get_version(&conn, keys::STRIPE_API_KEY, "term-a").unwrap(),
        None,
        "a refusal must not write a delta either"
    );
}

/// The batch door gets the same check: one deny-listed row aborts the whole
/// batch BEFORE any write (all-or-nothing, matching the bridge's
/// `run_set_settings_batch` guard), so `set_batch_tracked` cannot become
/// the new front door — the gap the census found once already.
#[test]
fn set_batch_tracked_refuses_a_deny_listed_row_before_any_write() {
    let conn = fresh();
    let rows: Vec<(String, String)> = vec![
        (keys::STORE_NAME.to_string(), "ok".to_string()),
        (
            keys::STRIPE_API_KEY.to_string(),
            "sk_live_leaked".to_string(),
        ),
    ];
    let err = Settings::set_batch_tracked(&conn, &rows, "term-a")
        .expect_err("a batch containing a deny-listed credential must be refused");
    let msg = err.to_string();
    assert!(
        msg.contains(keys::STRIPE_API_KEY),
        "the refusal must name the offending key, got: {msg}"
    );
    assert!(
        !msg.contains("sk_live_leaked"),
        "the refusal must never echo the value, got: {msg}"
    );
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap(),
        None,
        "the refusal must happen before any row is written"
    );
    assert_eq!(
        Settings::get(&conn, keys::STRIPE_API_KEY).unwrap(),
        None,
        "the offending row must not be written either"
    );
}

// ── The in-transaction form: the canonical body the batch door calls ──────

/// A `settings` + `setting_updated` pair, the shape `set_tracked_in_tx` needs.
/// `test_helpers::fresh` gives the value table only, which is exactly right
/// for the delta-loss test below and wrong for the delta-written ones.
fn fresh_with_delta() -> rusqlite::Connection {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS setting_updated (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            key         TEXT    NOT NULL,
            value       TEXT    NOT NULL,
            terminal_id TEXT    NOT NULL DEFAULT 'unknown',
            version     INTEGER NOT NULL,
            created_at  TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
        );",
    )
    .unwrap();
    conn
}

/// The whole point of the in-tx form: it runs inside a transaction the caller
/// already owns. `set_tracked` cannot do this — it opens its own
/// `unchecked_transaction`, and the second BEGIN fails. If the extracted body
/// ever grows a transaction of its own, this test is the one that says so.
#[test]
fn set_tracked_in_tx_writes_value_and_delta_inside_the_callers_transaction() {
    let conn = fresh_with_delta();
    let tx = conn.unchecked_transaction().unwrap();
    Settings::set_tracked_in_tx(&tx, keys::STORE_NAME, "Warung Sedap", "term-a").unwrap();
    tx.commit().unwrap();
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("Warung Sedap"),
        "the value write joined the caller's transaction"
    );
    assert_eq!(
        Settings::get_version(&conn, keys::STORE_NAME, "term-a").unwrap(),
        Some(1),
        "the delta write joined it too — ADR #22 owes one row per tracked write"
    );
}

/// The refusal is OWNED by the body, not by the wrapper: the in-tx form
/// refuses a deny-listed credential with the same error, naming the key and
/// never the value, and it does so without nesting a BEGIN.
#[test]
fn set_tracked_in_tx_refuses_a_deny_listed_credential_in_the_callers_transaction() {
    let conn = fresh_with_delta();
    let tx = conn.unchecked_transaction().unwrap();
    let err = Settings::set_tracked_in_tx(&tx, keys::STRIPE_API_KEY, "sk_live_leaked", "term-a")
        .expect_err("the in-tx form must carry the refusal, not just the wrapper");
    let msg = err.to_string();
    assert!(
        msg.contains(keys::STRIPE_API_KEY),
        "names the key, got: {msg}"
    );
    assert!(
        !msg.contains("sk_live_leaked"),
        "never echoes the value, got: {msg}"
    );
    // Commit ANYWAY: a rollback would hide a write that had already landed.
    tx.commit().unwrap();
    assert_eq!(
        Settings::get(&conn, keys::STRIPE_API_KEY).unwrap(),
        None,
        "a refusal must not write the row"
    );
    assert_eq!(
        Settings::get_version(&conn, keys::STRIPE_API_KEY, "term-a").unwrap(),
        None,
        "a refusal must not write a delta either"
    );
}

/// The named exception survives the extraction: the in-tx form must still
/// write `smtp_config`, or the email-report card's Save button breaks again
/// in the batch lane that now calls this door.
#[test]
fn set_tracked_in_tx_admits_the_smtp_exception() {
    let conn = fresh_with_delta();
    let tx = conn.unchecked_transaction().unwrap();
    Settings::set_tracked_in_tx(&tx, keys::SMTP_CONFIG, "{\"password\":\"pw\"}", "term-a").unwrap();
    tx.commit().unwrap();
    assert_eq!(
        Settings::get(&conn, keys::SMTP_CONFIG).unwrap().as_deref(),
        Some("{\"password\":\"pw\"}")
    );
    assert_eq!(
        Settings::get_version(&conn, keys::SMTP_CONFIG, "term-a").unwrap(),
        Some(1)
    );
}

/// Delta loss stays NON-FATAL in the in-tx form: no `setting_updated` table,
/// so the delta write fails, and the value write must still land and the
/// caller's transaction must still commit. This is the same contract
/// `set_tracked` has always had; the extraction must not move it.
#[test]
fn set_tracked_in_tx_delta_loss_is_non_fatal_and_the_value_stands() {
    let conn = fresh(); // settings only — every delta write here fails
    let tx = conn.unchecked_transaction().unwrap();
    Settings::set_tracked_in_tx(&tx, keys::STORE_NAME, "No Ledger", "term-a")
        .expect("a lost delta must not fail the tracked write");
    tx.commit().unwrap();
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("No Ledger")
    );
}

/// The batch pre-flight and the per-row door must not be able to disagree:
/// this pins the public QUESTION against the live deny list, the named
/// exception and an ordinary key, which is the exact triple a lane would
/// otherwise restate. It is the drift the bridge's copied predicate was.
#[test]
fn cleartext_credential_refusal_agrees_with_the_tracked_door() {
    assert!(
        !keys::SECRET_KEY_DENY_LIST.is_empty(),
        "the shared deny list must be populated"
    );
    for key in keys::SECRET_KEY_DENY_LIST {
        let refused = Settings::cleartext_credential_refusal(key);
        if *key == keys::SMTP_CONFIG {
            assert!(refused.is_none(), "{key} is the named exception");
            continue;
        }
        let msg = refused.unwrap_or_else(|| format!("{key} must be refused"));
        assert!(msg.contains(key), "the refusal names the key: {msg}");
        // The question takes no value argument at all, so a value CANNOT
        // appear; what is checkable is that the message is the fixed clause
        // and nothing else — no interpolated payload riding along.
        assert_eq!(
            msg,
            format!(
                "{key} holds a credential — the tracked settings funnel refuses to store it in cleartext"
            ),
            "the refusal is the fixed clause, named by key and nothing more"
        );
    }
    assert!(
        Settings::cleartext_credential_refusal(keys::STORE_NAME).is_none(),
        "an ordinary key is admissible"
    );
}

/// The batch door still admits the `smtp_config` exception and ordinary
/// keys — a mixed batch without a credential writes every row.
#[test]
fn set_batch_tracked_admits_the_smtp_exception_and_ordinary_keys() {
    let conn = fresh();
    let rows: Vec<(String, String)> = vec![
        (keys::STORE_NAME.to_string(), "ok".to_string()),
        (
            keys::SMTP_CONFIG.to_string(),
            "{\"password\":\"pw\"}".to_string(),
        ),
    ];
    Settings::set_batch_tracked(&conn, &rows, "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, keys::SMTP_CONFIG).unwrap().as_deref(),
        Some("{\"password\":\"pw\"}")
    );
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("ok")
    );
}

/// Near-miss spellings that ONLY the manager arm of the ingest boolean can
/// refuse: the trimmed-and-folded form of each is neither on
/// `SECRET_KEY_DENY_LIST` nor `NON_EXPORTABLE_DEVICE_KEYS` (asserted in the
/// lanes below), so a refusal here is the lifecycle-manager prefix rule doing
/// the work — not the credential arm happening to reach the same answer.
/// Before this commit the two halves of one `||` disagreed: the credential
/// arm folded, the prefix arm `starts_with`-matched raw, so these spellings
/// walked through both untrusted lanes.
fn manager_prefix_only_near_misses() -> Vec<&'static str> {
    vec![
        "LAN_SERVER.BIND",       // the whole manager key uppercased
        "Local_api.enabled",     // mixed case, a non-credential manager key
        "\tlan_server.bind\n",   // tab + newline padding, lowercase
        "  LOCAL_API.ENABLED  ", // padded AND folded
    ]
}

/// Lane 1 of the two untrusted lanes: `.kasirpkg` ingest must refuse a variant
/// spelling of a manager-owned key, not only the exact lowercase one.
#[test]
fn portable_package_ingest_refuses_a_variant_spelling_of_a_manager_key() {
    let conn = fresh();
    for key in manager_prefix_only_near_misses() {
        assert!(
            is_manager_owned_key(key),
            "the prefix rule must fold {key:?}"
        );
        assert!(
            !keys::is_non_exportable_setting_key(key),
            "{key:?} must be refused by the MANAGER arm, not the credential arm"
        );
        assert!(
            !IngestPolicy::PortablePackage.admits(key),
            "PortablePackage must refuse the variant {key:?}"
        );
        let written = Settings::set_with_policy(
            &conn,
            key,
            "from-foreign-package",
            IngestPolicy::PortablePackage,
        )
        .unwrap();
        assert!(!written, "PortablePackage must skip {key:?}, not store it");
        assert_eq!(
            Settings::get(&conn, key).unwrap(),
            None,
            "a refused variant must not create the {key:?} row"
        );
    }
    for key in manager_prefix_only_near_misses() {
        assert!(
            IngestPolicy::TrustedLocal.admits(key),
            "TrustedLocal must not filter {key:?}"
        );
    }
}

/// Lane 2: remote-sync ingest refuses the same variant spellings. Asserted
/// separately because the two untrusted lanes reach the shared `||` through
/// different accessors — sync via `set_with_policy` in
/// `platform/sync/src/queue.rs`, the package lane via `load_exportable` /
/// `set_batch_with_policy`. No transport, no network: driven through `admits`
/// and the funnelled accessor, which is what the lane itself calls.
#[test]
fn remote_sync_ingest_refuses_a_variant_spelling_of_a_manager_key() {
    let conn = fresh();
    for key in manager_prefix_only_near_misses() {
        assert!(
            !IngestPolicy::RemoteSync.admits(key),
            "RemoteSync must refuse the variant {key:?}"
        );
        let written =
            Settings::set_with_policy(&conn, key, "from-sync-server", IngestPolicy::RemoteSync)
                .unwrap();
        assert!(!written, "RemoteSync must skip {key:?}, not store it");
        assert_eq!(
            Settings::get(&conn, key).unwrap(),
            None,
            "a refused variant must not create the {key:?} row"
        );
    }
    // The fold refuses the incoming near-miss write; it does not reconcile or
    // rewrite the real lowercase row.
    Settings::set(&conn, keys::LAN_SERVER_BIND, "127.0.0.1").unwrap();
    let written = Settings::set_with_policy(
        &conn,
        "LAN_SERVER.BIND",
        "0.0.0.0",
        IngestPolicy::RemoteSync,
    )
    .unwrap();
    assert!(!written, "the variant write must be refused");
    assert_eq!(
        Settings::get(&conn, keys::LAN_SERVER_BIND)
            .unwrap()
            .as_deref(),
        Some("127.0.0.1"),
        "a refusal must not rewrite the real row"
    );
}

/// The other side of the fold, and the side that matters more: an ordinary
/// lowercase manager-owned key is STILL manager-owned. The exclusion exists
/// because a bulk write of `local_api.enabled` desyncs the Local API server
/// behind its back and `lan_server.bind` widens a listener with no PSK
/// change — a fold that quietly admitted manager keys through ingest would be
/// a real bug wearing a cleanup's clothes.
#[test]
fn an_ordinary_lowercase_manager_key_is_still_admitted_by_the_manager_door_and_refused_at_ingest() {
    for key in [
        keys::LOCAL_API_SECRET,
        "local_api.enabled",
        keys::LAN_SERVER_BIND,
        keys::LAN_SERVER_PSK,
        "lan_server.enabled",
    ] {
        assert!(
            is_manager_owned_key(key),
            "{key} is manager-owned and must stay so under the fold"
        );
        for policy in [IngestPolicy::PortablePackage, IngestPolicy::RemoteSync] {
            assert!(
                !policy.admits(key),
                "{policy:?} must refuse the manager key {key}"
            );
        }
        assert!(
            IngestPolicy::TrustedLocal.admits(key),
            "TrustedLocal must admit {key}: it is the lane that owns it"
        );
    }
    // And the fold did not over-reach: ordinary keys stay non-manager and
    // still travel on both untrusted lanes in their exact spelling.
    //
    // Why ui.locale is safe to pin as ordinary: it is a declared key
    // (keys::UI_LOCALE), it sits on neither SECRET_KEY_DENY_LIST nor
    // NON_EXPORTABLE_DEVICE_KEYS, it matches no manager prefix family, and it is
    // one of the names ordinary operation replicates - a remote that stopped
    // applying it would break the Settings page for every tenant, which is the
    // property that keeps this leg from being quietly edited away later.
    for key in [keys::STORE_NAME, keys::UI_LOCALE, "STORE.NAME"] {
        assert!(!is_manager_owned_key(key), "{key:?} is not manager-owned");
        assert!(
            IngestPolicy::PortablePackage.admits(key) && IngestPolicy::RemoteSync.admits(key),
            "an ordinary key must still travel on both untrusted lanes: {key:?}"
        );
    }
    // The padded spelling of that same ordinary key is still not
    // manager-owned — the fold must not widen a refusal into a name
    // nobody listed — but it no longer TRAVELS: a settings key is a
    // producer-minted identity, and the padded spelling is a phantom
    // row no exact reader finds (see
    // `inexact_settings_key_spellings_are_refused_by_the_untrusted_lanes`).
    assert!(!is_manager_owned_key("  ui.locale\t"));
    for policy in [IngestPolicy::PortablePackage, IngestPolicy::RemoteSync] {
        assert!(
            !policy.admits("  ui.locale\t"),
            "{policy:?} must refuse the padded spelling of an ordinary key"
        );
    }
    // And the fold cuts the other way too, which is the half that matters now
    // that a third list exists: a hazard name arriving sloppy must still be
    // REFUSED. Trimming and case-folding are one shared step
    // (keys::normalised_candidate), so the RemoteSync arm cannot be walked past
    // by padding a name - the spelling the exclusion lists see is the spelling
    // every lane sees. The package lane refuses the padded spellings too,
    // for their form; the lane asymmetry itself is unchanged, pinned on
    // the exact spellings below.
    for key in ["  sync_enabled\t", "  SYNC_ENABLED  ", "\tPg_Sync.Host\n"] {
        assert!(
            !IngestPolicy::RemoteSync.admits(key),
            "{key:?} is a peer-named hazard in sloppy clothing and must still be refused"
        );
        assert!(
            !IngestPolicy::PortablePackage.admits(key),
            "{key:?} is an inexact spelling and must not ride in a package"
        );
    }
    for key in [keys::SYNC_ENABLED, keys::PG_SYNC_HOST] {
        assert!(
            !IngestPolicy::RemoteSync.admits(key),
            "{key:?} is a peer-named hazard and must be refused by RemoteSync"
        );
        assert!(
            IngestPolicy::PortablePackage.admits(key),
            "{key:?} must still ride in a package: the hazard refusal belongs to one lane"
        );
    }
}

/// EVERY peer-named hazard key must be refused by `RemoteSync` — swept, not listed.
///
/// WHY THIS EXISTS, and it is a measured gap rather than a defensive addition.
/// The fold-leg test above names THREE of the six hazard keys as sloppy spellings
/// (`sync_enabled`, `Pg_Sync.Host`, and `SYNC_ENABLED` again), and the three-list
/// disjointness assertion in `raw.rs` checks only that the lists do not OVERLAP —
/// neither sweeps the list through the gate that consumes it. So `SYNC_SERVER_URL`,
/// which the list's own doc calls the sharpest of the six (`sync_auth.rs` sends
/// `Authorization: Bearer <sync api key>` to whatever that setting holds, so
/// planting the name exfiltrates a credential without naming one), was never
/// asserted refused by anything.
///
/// MEASURED: deleting `SYNC_SERVER_URL` from `PEER_NAMED_HAZARD_KEYS` left the whole
/// `platform-core` settings suite GREEN — 168 passed, 0 failed. The protection could
/// be removed without a single test objecting, which is the definition of an
/// unguarded invariant.
///
/// Driven off the constant rather than a copied list, so a SEVENTH name added to
/// `PEER_NAMED_HAZARD_KEYS` is covered the moment it is written — the failure this
/// catches is exactly the one a hand-written list would reintroduce.
#[test]
fn every_peer_named_hazard_key_is_refused_by_remote_sync() {
    // ANCHORED MEMBERSHIP FIRST, and this half is the one my first draft missed.
    // A sweep driven off `PEER_NAMED_HAZARD_KEYS` cannot see a name being DELETED
    // from that list: the expected set shrinks with the subject and every remaining
    // entry still passes. Measured — dropping `SYNC_SERVER_URL` left that draft
    // GREEN. So the literal below is the oracle, and the list is checked against it
    // exactly as `gate_error_mapping_tests` checks ten live copies against
    // `CANONICAL_ARMS`. Removing a protected name now fails HERE, naming it.
    const EXPECTED_HAZARD_KEYS: &[&str] = &[
        "sync_server_url",
        "sync_enabled",
        // These four use DOTS, not underscores — the constant names are SNAKE_CASE
        // but their values are not, and my first literal got that wrong. The test
        // caught it, which is the reason the literal is worth having at all.
        "pg_sync.host",
        "pg_sync.user",
        "pg_sync.dbname",
        "redis.cache_ttl",
        "report_schedule",
        "cloud_export_config",
    ];
    let declared: Vec<&str> = keys::PEER_NAMED_HAZARD_KEYS.to_vec();
    assert_eq!(
        declared, EXPECTED_HAZARD_KEYS,
        "PEER_NAMED_HAZARD_KEYS changed. Every name here is refused at the replication \
         egress, so a REMOVAL re-opens a hole (sync_server_url exfiltrates the sync API \
         key through its own Authorization header) and an ADDITION needs a deliberate \
         review. Update this literal only after deciding the policy change is intended."
    );

    assert!(
        !declared.is_empty(),
        "the hazard list is empty, so this sweep would pass vacuously"
    );
    for key in declared {
        assert!(
            !IngestPolicy::RemoteSync.admits(key),
            "{key:?} is a peer-named hazard and must be refused by RemoteSync"
        );
        // The asymmetry, narrowed in Wave 2: transport hazard keys still
        // ride in a package (a restore legitimately carries them), but
        // destination-bearing keys no longer do — a carried package must
        // not repoint report email / cloud export on the receiver.
        assert_eq!(
            IngestPolicy::PortablePackage.admits(key),
            !keys::is_destination_bearing_key(key),
            "{key:?} package admission must follow the destination rule"
        );
    }
}

/// Peer-named hazard FAMILIES: security/lifecycle/destination keys a
/// tenant peer must not plant on other terminals. The exact-name list
/// above named six transport keys; these families were admitted by
/// exclusion — a peer could downgrade PG TLS (`pg_sync.require_tls`),
/// clear revocation (`device.revoked`, `crl.*`), forge attestation
/// (`machine.verified_at`, `hardware.token`), repoint media/printer
/// destinations, raise credit ceilings, or redirect scheduled reports
/// (`report_schedule`, `report_delivery:*`, `cloud_export_config`).
#[test]
fn peer_named_hazard_families_are_refused_by_remote_sync() {
    let conn = fresh();
    for key in [
        "pg_sync.require_tls",
        "pg_sync.enabled",
        "pg_sync.port",
        "device.revoked",
        "crl.cache_json",
        "crl.checked_at",
        "machine.verified_at",
        "hardware.token",
        "media.root_path",
        "media.storage_backend",
        "printer.device_path",
        "printer.connection",
        "credit.enabled",
        "credit.max_limit",
        "report_schedule",
        "cloud_export_config",
        "report_delivery:2026-01",
        // The fold applies to families too: a near-miss spelling is
        // still the same destination.
        " PG_SYNC.REQUIRE_TLS ",
        "Device.Revoked",
    ] {
        assert!(
            !IngestPolicy::RemoteSync.admits(key),
            "RemoteSync must refuse hazard family key {key:?}"
        );
        let written =
            Settings::set_with_policy(&conn, key, "from-peer", IngestPolicy::RemoteSync).unwrap();
        assert!(!written, "RemoteSync must skip {key:?}, not store it");
        assert_eq!(
            Settings::get(&conn, key.trim()).unwrap(),
            None,
            "a refused hazard key must not create the {key:?} row"
        );
    }
    // Ordinary store settings still sync: the refusal is scoped to the
    // hazard families, not the namespace.
    for key in ["store.name", "ui.locale", "tax.default_rate_bps"] {
        assert!(
            IngestPolicy::RemoteSync.admits(key),
            "RemoteSync must still admit ordinary key {key:?}"
        );
    }
}

// ── DRIFT PIN — the prefix literals inside `is_manager_owned_key` against ──
// the constants that spell the manager's real keys ────────────────────────

/// A DRIFT PIN, not a behaviour test. The behaviour already has owners in this
/// file (`manager_owned_prefixes_follow_the_policy` and
/// `an_ordinary_lowercase_manager_key_is_still_admitted_by_the_manager_door_and_refused_at_ingest`),
/// both of which mix constants with hand-written literals in one list, so a
/// failure there says "a policy answer changed". This one names ONLY the
/// constants, so a red run can mean exactly one thing: the two prefix literals
/// inside [`is_manager_owned_key`] and the `keys::` constants have stopped
/// agreeing.
///
/// It goes red in BOTH directions of a rename, and the two directions are not
/// equal:
///
/// * Rename a CONSTANT (`keys::LAN_SERVER_PSK` → `"lan.psk"`) and the literals
///   stop matching what the manager actually writes, so the predicate answers
///   `false` for a live manager key. Both untrusted ingest lanes then ADMIT it,
///   and `managed_key_owner` (`crates/kasirmu-bridge/src/settings.rs:111`) answers
///   `None` for it too — the write carries neither a refusal nor a label. A
///   WIDENED admission, and a silent one: the failure mode this subsystem has
///   been treating as unforgivable all night.
/// * Retype the LITERALS and the predicate over-claims instead: an ordinary row
///   refused where it should travel, and a generic label where a real owner
///   belongs. Still a bug, merely the survivable direction — the negative leg
///   below is what sees it.
///
/// Why a pin and not a unification: the bridge already DERIVES its prefixes
/// from these same constants (`family_prefix(LOCAL_API_SECRET)`), so what can
/// drift is literal-against-constant, and one assertion is red on either move
/// without any production line changing. Folding the two literals into an
/// owner table would be a policy rewrite, not a drift fix.
///
/// Every constant platform-core names inside these two families IS
/// manager-owned, so none is excused here: `LOCAL_API_SECRET`,
/// `LAN_SERVER_PSK`, `LAN_SERVER_BIND`. It names no others —
/// `local_api.enabled`, `local_api.port` and `local_api.store_id` are spelled
/// only in `crates/kasirmu-local-api/src/lib.rs`, because platform-core must not
/// depend on that crate (`keys.rs:229-232`: `LOCAL_API_SECRET` is its declared
/// mirror). Those four are pinned from the side that CAN see both halves, in
/// that crate's own suite; no dependency edge was added to make this file
/// reach them.
#[test]
fn drift_pin_manager_prefix_literals_still_match_the_key_constants() {
    for key in [
        keys::LOCAL_API_SECRET,
        keys::LAN_SERVER_PSK,
        keys::LAN_SERVER_BIND,
        keys::LAN_CLIENT_NOISE_STATIC,
    ] {
        assert!(
            is_manager_owned_key(key),
            "{key:?} is a manager-owned settings key but is_manager_owned_key no longer recognises it: the prefix literal in raw.rs and the constant that spells the manager key have drifted apart, so both untrusted ingest lanes now ADMIT it and the label lookup answers None. Move one to meet the other; do not delete this assertion."
        );
    }
    // The survivable direction, still worth seeing: a literal shortened to a
    // stem, or dropped to an empty prefix, claims ordinary rows too — and
    // ordinary rows travelling on both untrusted lanes is what the rest of this
    // suite assumes.
    for key in [keys::STORE_NAME, keys::SMTP_CONFIG, keys::SYNC_SERVER_URL] {
        assert!(
            !is_manager_owned_key(key),
            "{key:?} belongs to the generic settings surface, not to a lifecycle manager: the prefix rule has widened past the two families it owns."
        );
    }
}

/// DB-08: migration 116's UNIQUE `(key, terminal_id, version)` index plus the
/// standalone writer's `BEGIN IMMEDIATE` retry loop must record GAPLESS
/// versions even when several CONNECTIONS allocate concurrently. This is the
/// one test that runs the real allocation race: the sibling tests each use a
/// single in-memory connection, where `MAX(version) + 1` can never collide,
/// so they cannot see a retry loop that lost a delta. File-backed on purpose —
/// two connections to one in-memory database are not two writers.
///
/// A lost delta here is silent: the ledger is an audit trail, nothing in the
/// product re-reads it, so only the versions themselves can prove the write
/// happened.
#[test]
fn delta_versions_stay_gapless_under_concurrent_connections() {
    let dir = std::env::temp_dir().join(format!("kasirmu-delta-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("probe.db");
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
             CREATE TABLE setting_updated (id INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT NOT NULL, value TEXT NOT NULL, terminal_id TEXT NOT NULL DEFAULT 'unknown', version INTEGER NOT NULL, created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
             CREATE UNIQUE INDEX idx_setting_updated_unique_version ON setting_updated(key, terminal_id, version);",
        ).unwrap();
    }
    let mut handles = Vec::new();
    for _ in 0..20 {
        let p = path.clone();
        handles.push(std::thread::spawn(move || {
            let c = rusqlite::Connection::open(&p).unwrap();
            c.busy_timeout(std::time::Duration::from_millis(2000))
                .unwrap();
            Settings::write_delta(&c, "gapless.k", "v", "term-x").unwrap();
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let c = rusqlite::Connection::open(&path).unwrap();
    let rows: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM setting_updated WHERE key='gapless.k'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 20, "no delta may be dropped");
    let versions: Vec<i64> = c
        .prepare("SELECT version FROM setting_updated WHERE key='gapless.k' ORDER BY version")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        versions,
        (1..=20).collect::<Vec<i64>>(),
        "every concurrent writer must land exactly one gapless version"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// ── Typed-value gate at the local tracked door ──────────────────────
//
// The receiving door (platform-sync settings.update ingest) refuses or
// canonicalises garbage typed values; the local generic doors funnel
// through `set_tracked`/`set_tracked_in_tx`, so the same gate must live
// here or a local batch writes what every peer then refuses — and the
// local readers see the garbage in the meantime.

/// Money-typed keys: garbage currency / credit limit / rounding mode
/// must refuse at the local door and write nothing (no row, no delta),
/// keeping any pre-existing value.
#[test]
fn set_tracked_refuses_garbage_typed_values_and_writes_nothing() {
    let conn = fresh_with_delta();
    Settings::set(&conn, keys::DEFAULT_CURRENCY, "IDR").unwrap();
    for (key, value) in [
        (keys::DEFAULT_CURRENCY, "rp"),
        (keys::DEFAULT_CURRENCY, ""),
        ("store.default_currency", "US"),
        (keys::RATE_SYNC_BASE_CURRENCY, "dollar"),
        (keys::CREDIT_MAX_LIMIT, "-1"),
        (keys::CREDIT_MAX_LIMIT, "5,000"),
        (keys::CREDIT_MAX_LIMIT, "unlimited"),
        (keys::CREDIT_MAX_LIMIT, ""),
        (keys::TAX_ROUNDING_MODE, "bankers"),
        (keys::TAX_ROUNDING_MODE, ""),
        // Margins/reminder: readers fold a planted negative or
        // garbage to 0/24h, so admitting one here is a tracked or
        // sync-ingested save that silently never takes effect —
        // the typed setters refuse negatives, this door agrees.
        (keys::RECEIPT_MARGIN_TOP, "-1"),
        (keys::RECEIPT_MARGIN_BOTTOM, "-1"),
        (keys::RECEIPT_MARGIN_LEFT, "wide"),
        (keys::RECEIPT_MARGIN_RIGHT, ""),
        (keys::CREDIT_REMINDER_INTERVAL, "-2"),
        (keys::CREDIT_REMINDER_INTERVAL, "daily"),
    ] {
        let err = Settings::set_tracked(&conn, key, value, "term-a")
            .expect_err("garbage typed value must refuse locally");
        assert!(
            err.to_string().contains(key),
            "refusal names the key {key}: {err}"
        );
        assert_eq!(
            Settings::get_version(&conn, key, "term-a").unwrap(),
            None,
            "a refused {key} write must not stamp a delta"
        );
    }
    assert_eq!(
        Settings::get(&conn, keys::DEFAULT_CURRENCY)
            .unwrap()
            .as_deref(),
        Some("IDR"),
        "a refused currency keeps the pre-existing value"
    );
    assert_eq!(Settings::get(&conn, keys::CREDIT_MAX_LIMIT).unwrap(), None);
    assert_eq!(Settings::get(&conn, keys::TAX_ROUNDING_MODE).unwrap(), None);
    for key in [
        keys::RECEIPT_MARGIN_TOP,
        keys::RECEIPT_MARGIN_BOTTOM,
        keys::RECEIPT_MARGIN_LEFT,
        keys::RECEIPT_MARGIN_RIGHT,
        keys::CREDIT_REMINDER_INTERVAL,
    ] {
        assert_eq!(Settings::get(&conn, key).unwrap(), None, "{key} unwritten");
    }
}

/// Spelling variants a legitimate producer can emit land canonicalised,
/// exactly as the receiving door stores them — never verbatim.
#[test]
fn set_tracked_canonicalises_typed_values() {
    let conn = fresh_with_delta();
    Settings::set_tracked(&conn, keys::DEFAULT_CURRENCY, " usd ", "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, keys::DEFAULT_CURRENCY)
            .unwrap()
            .as_deref(),
        Some("USD")
    );
    Settings::set_tracked(&conn, keys::CREDIT_MAX_LIMIT, " 7500 ", "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, keys::CREDIT_MAX_LIMIT)
            .unwrap()
            .as_deref(),
        Some("7500")
    );
    Settings::set_tracked(&conn, keys::TAX_ROUNDING_MODE, "truncate", "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, keys::TAX_ROUNDING_MODE)
            .unwrap()
            .as_deref(),
        Some("truncate")
    );
    // The delta ledger carries the canonical value too: it is the
    // origin record peers reconstruct from.
    let delta: String = conn
        .query_row(
            "SELECT value FROM setting_updated WHERE key = ?1",
            rusqlite::params![keys::DEFAULT_CURRENCY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(delta, "USD", "delta stamps the canonical value");
}

/// Identity shape: a padded or empty key writes a row no reader reads;
/// an empty terminal_id stamps the delta with no origin. Both refuse
/// locally, matching the receiving door. (This deliberately reverses
/// the old empty-terminal pins in `settings::tests`.)
#[test]
fn set_tracked_refuses_padded_or_empty_key_and_empty_terminal() {
    let conn = fresh_with_delta();
    for (key, terminal) in [
        (" store.name", "term-a"),
        ("store.name ", "term-a"),
        ("", "term-a"),
        ("store.name", ""),
        ("store.name", "  "),
    ] {
        Settings::set_tracked(&conn, key, "Planted", terminal)
            .expect_err("padded/empty key or empty terminal must refuse");
    }
    assert_eq!(Settings::get(&conn, " store.name").unwrap(), None);
    assert_eq!(Settings::get(&conn, "store.name").unwrap(), None);
}

/// The namespace stays open locally too: unknown keys and free-text
/// values — including a legitimately large `store.logo` — pass
/// verbatim. Value validation must not become an allow-list or a cap.
#[test]
fn set_tracked_admits_unknown_keys_and_large_free_text_verbatim() {
    let conn = fresh_with_delta();
    Settings::set_tracked(&conn, "future.feature_flag", "on", "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, "future.feature_flag")
            .unwrap()
            .as_deref(),
        Some("on")
    );
    let logo = "A".repeat(200_000);
    Settings::set_tracked(&conn, keys::STORE_LOGO, &logo, "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, keys::STORE_LOGO).unwrap().as_deref(),
        Some(logo.as_str()),
        "a large logo lands byte-identical, no invented size cap"
    );
    Settings::set_tracked(&conn, "future.note", "", "term-a").unwrap();
    assert_eq!(
        Settings::get(&conn, "future.note").unwrap().as_deref(),
        Some(""),
        "an empty free-text value is still a legitimate write"
    );
}

/// The batch form refuses batch-wide BEFORE any write, like the
/// credential pre-flight: one garbage typed row aborts the batch and
/// the innocent sibling is not written either.
#[test]
fn set_batch_tracked_refuses_garbage_typed_row_before_any_write() {
    let conn = fresh_with_delta();
    let rows: Vec<(String, String)> = vec![
        (keys::STORE_NAME.to_string(), "ok".to_string()),
        (keys::CREDIT_MAX_LIMIT.to_string(), "-5".to_string()),
    ];
    Settings::set_batch_tracked(&conn, &rows, "term-a")
        .expect_err("a batch with a garbage typed row must refuse");
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap(),
        None,
        "the refusal is pre-flight, not per-row"
    );
    assert_eq!(Settings::get(&conn, keys::CREDIT_MAX_LIMIT).unwrap(), None);
}

// ── Origin-stamp LWW convergence (G3.3) ─────────────────────────────
//
// `fresh()` builds the pre-G3.3 table shape (no stamp columns), which
// only exercises the degrade-to-unstamped fallback. The stamped
// fixture below is the migrated shape (migration
// 20261225_settings_origin_stamp): the same table plus the two
// nullable `origin_*` columns. Every convergence case seeds the
// stored stamp directly, so the comparison under test is the SQL
// row-value ordering itself, never wall-clock timing.

/// The migrated settings shape: `fresh()` plus the origin-stamp columns.
fn fresh_stamped() -> rusqlite::Connection {
    let conn = fresh();
    conn.execute_batch(
        "ALTER TABLE settings ADD COLUMN origin_created_at TEXT;
         ALTER TABLE settings ADD COLUMN origin_terminal_id TEXT;",
    )
    .unwrap();
    conn
}

/// Seed one row with an explicit stored stamp. `None` halves seed SQL
/// NULL, which is how a pre-stamp (or partially stamped) row looks.
fn seed_stamped(
    conn: &rusqlite::Connection,
    key: &str,
    value: &str,
    created_at: Option<&str>,
    terminal_id: Option<&str>,
) {
    conn.execute(
        "INSERT INTO settings (key, value, origin_created_at, origin_terminal_id)
         VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![key, value, created_at, terminal_id],
    )
    .unwrap();
}

const T_OLD: &str = "2026-12-25T10:00:00.000Z";
const T_MID: &str = "2026-12-25T11:00:00.000Z";
const T_NEW: &str = "2026-12-25T12:00:00.000Z";

/// A local `set` stamps itself: `(now, sync_terminal_id)` when paired,
/// `(now, "")` when not — the empty id sorts before any paired id at
/// the same instant, so an unpaired edit never beats a paired one on
/// the tie-break. A re-set re-stamps, so the row always carries the
/// stamp of the write that produced its value.
#[test]
fn origin_lww_set_stamps_paired_and_unpaired_terminals() {
    let conn = fresh_stamped();
    Settings::set(&conn, keys::STORE_NAME, "Unpaired").unwrap();
    let (created_at, terminal_id) = Settings::origin_stamp(&conn, keys::STORE_NAME)
        .unwrap()
        .expect("a local set on the migrated shape must stamp the row");
    assert_eq!(terminal_id, "", "unpaired stamps the empty terminal id");
    assert_eq!(created_at.len(), 24, "millisecond UTC shape: {created_at}");
    assert!(created_at.ends_with('Z') && created_at.contains('T'));

    seed_stamped(&conn, keys::SYNC_TERMINAL_ID, "term-a", None, None);
    // Backdate the stored stamp so the re-set's fresh stamp is
    // provably newer than what it replaced, not just re-read.
    conn.execute(
        "UPDATE settings SET origin_created_at = '2020-01-01T00:00:00.000Z' WHERE key = ?1",
        rusqlite::params![keys::STORE_NAME],
    )
    .unwrap();
    Settings::set(&conn, keys::STORE_NAME, "Paired").unwrap();
    let (created_at, terminal_id) = Settings::origin_stamp(&conn, keys::STORE_NAME)
        .unwrap()
        .unwrap();
    assert_eq!(terminal_id, "term-a", "paired stamps the terminal id");
    assert!(
        created_at.as_str() > "2020-01-01T00:00:00.000Z",
        "a re-set re-stamps with now, got {created_at}"
    );
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("Paired")
    );
}

/// The stamp must carry the terminal identity the rest of the system
/// reads: `get_sync_terminal_id` trims, so a whitespace-only stored id
/// is unpaired and a padded id means the id it names. Stamping the
/// raw stored value would mint an origin no peer (and no local
/// reader) recognises as this terminal — the whitespace row would
/// sort as a distinct pseudo-terminal instead of the empty unpaired
/// id, and a padded id would lose every equal-instant tie against
/// its own trimmed spelling arriving from a peer.
#[test]
fn origin_lww_set_stamps_the_trimmed_terminal_id_the_getter_reads() {
    let conn = fresh_stamped();
    seed_stamped(&conn, keys::SYNC_TERMINAL_ID, "   ", None, None);
    assert_eq!(Settings::get_sync_terminal_id(&conn).unwrap(), None);
    Settings::set(&conn, keys::STORE_NAME, "Blank").unwrap();
    assert_eq!(
        Settings::origin_stamp(&conn, keys::STORE_NAME)
            .unwrap()
            .unwrap()
            .1,
        "",
        "whitespace-only terminal id stamps as unpaired, like the getter reads it"
    );

    conn.execute(
        "UPDATE settings SET value = '  term-42\t' WHERE key = ?1",
        rusqlite::params![keys::SYNC_TERMINAL_ID],
    )
    .unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("term-42")
    );
    Settings::set(&conn, keys::STORE_NAME, "Padded").unwrap();
    assert_eq!(
        Settings::origin_stamp(&conn, keys::STORE_NAME)
            .unwrap()
            .unwrap()
            .1,
        "term-42",
        "a padded terminal id stamps the id it names, trimmed"
    );
}

/// Twin of the settings-mirror stamp fix (86e0e2387), on the
/// production funnel itself: `set` resolved the origin identity in
/// SQL with an ASCII-charset TRIM and no typeof guard, while the
/// canonical reader (`get_sync_terminal_id`) trims Unicode
/// whitespace and can only read TEXT. An identity padded with em
/// spaces — plantable verbatim through `set_sync_terminal_id`,
/// which does not trim on write — reads as `term-a` yet stamped
/// the padded pseudo-terminal, so the equal-instant LWW tie-break
/// compared a different identity than this install mints
/// credentials with. A non-text stored identity (INTEGER, BLOB) or
/// TEXT-typed invalid UTF-8 names no terminal the reader can read,
/// yet stamped its corrupt spelling/bytes. The stamp must be the
/// identity the reader reads, or unpaired when no reader can read
/// one.
#[test]
fn origin_lww_set_stamps_the_identity_the_canonical_reader_reads() {
    let conn = fresh_stamped();
    seed_stamped(
        &conn,
        keys::SYNC_TERMINAL_ID,
        "\u{2003}term-a\u{2003}",
        None,
        None,
    );
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("term-a"),
        "premise broken: the identity reader must read term-a"
    );
    Settings::set(&conn, keys::STORE_NAME, "Unicode padded").unwrap();
    assert_eq!(
        Settings::origin_stamp(&conn, keys::STORE_NAME)
            .unwrap()
            .unwrap()
            .1,
        "term-a",
        "Unicode-whitespace padding must not reach the origin stamp"
    );

    // Unicode-whitespace-only reads as unpaired: empty id.
    conn.execute(
        "UPDATE settings SET value = ?1 WHERE key = ?2",
        rusqlite::params!["\u{2003}\u{00a0}", keys::SYNC_TERMINAL_ID],
    )
    .unwrap();
    assert_eq!(Settings::get_sync_terminal_id(&conn).unwrap(), None);
    Settings::set(&conn, "store.city", "Kediri").unwrap();
    assert_eq!(
        Settings::origin_stamp(&conn, "store.city")
            .unwrap()
            .unwrap()
            .1,
        "",
        "a Unicode-whitespace-only identity stamps as unpaired"
    );

    // An INTEGER spelling never reaches storage as one: the TEXT
    // column affinity converts it, so the reader reads "12345" and
    // the stamp must agree rather than refuse a readable identity.
    conn.execute(
        "UPDATE settings SET value = 12345 WHERE key = ?1",
        rusqlite::params![keys::SYNC_TERMINAL_ID],
    )
    .unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("12345")
    );
    Settings::set(&conn, "store.probe.integer", "probe").unwrap();
    assert_eq!(
        Settings::origin_stamp(&conn, "store.probe.integer")
            .unwrap()
            .unwrap()
            .1,
        "12345"
    );

    // Identities no reader can read stamp unpaired, never corrupt
    // bytes: TEXT-typed invalid UTF-8 and BLOB spellings.
    for (label, sql) in [
        ("invalid-utf8-text", "CAST(x'00ff' AS TEXT)"),
        ("blob", "x'00ff'"),
        // Valid UTF-8 in a BLOB is still unreadable as TEXT: the
        // typeof guard, not the UTF-8 check, refuses this one.
        ("valid-utf8-blob", "CAST('term-b' AS BLOB)"),
    ] {
        conn.execute(
            &format!("UPDATE settings SET value = {sql} WHERE key = ?1"),
            rusqlite::params![keys::SYNC_TERMINAL_ID],
        )
        .unwrap();
        let key = format!("store.probe.{label}");
        Settings::set(&conn, &key, "probe").unwrap();
        let (terminal, terminal_type): (Option<String>, String) = conn
            .query_row(
                "SELECT origin_terminal_id, typeof(origin_terminal_id) \
                 FROM settings WHERE key = ?1",
                rusqlite::params![key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            terminal.as_deref(),
            Some(""),
            "{label} identity must stamp as unpaired, not its corrupt bytes"
        );
        assert_eq!(terminal_type, "text", "{label} stamp stays TEXT");
    }
}

/// Twin of the settings-mirror oversized-identity fix (19221cb3a),
/// on the production funnel itself: a stored `sync_terminal_id`
/// longer than any value the canonical typed/bounds gate admits
/// (64 KiB for an ordinary key) is corrupt seeded data no canonical
/// write door could have stored, yet `set` copied it verbatim into
/// the origin stamp of every row it wrote -- amplifying the table
/// by the identity's size on each typed-setter write and letting
/// the LWW tie-break compare a pseudo-terminal no credential was
/// minted for. An identity the canonical gate refuses names no
/// terminal for stamping: the stamp is the empty unpaired id. An
/// identity exactly at the gate's cap still stamps, so the bound
/// is the gate's own, not a second invented one.
#[test]
fn origin_lww_set_stamps_unpaired_when_stored_terminal_identity_is_oversized() {
    let conn = fresh_stamped();
    let oversized = "t".repeat(64 * 1024 + 1);
    seed_stamped(&conn, keys::SYNC_TERMINAL_ID, &oversized, None, None);
    // Premise: the canonical gate refuses this identity as a value.
    assert!(
        Settings::validated_value(keys::SYNC_TERMINAL_ID, &oversized, "term-a").is_err(),
        "premise broken: the gate must refuse an over-cap identity value"
    );

    Settings::set(&conn, keys::STORE_NAME, "Toko").unwrap();
    let (created_at, terminal_id) = Settings::origin_stamp(&conn, keys::STORE_NAME)
        .unwrap()
        .expect("a local set on the migrated shape must stamp the row");
    assert!(
        terminal_id.is_empty(),
        "an oversized identity stamps as unpaired, not {} copied bytes",
        terminal_id.len()
    );
    assert_eq!(created_at.len(), 24, "the write instant still stamps");
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("Toko")
    );

    // Overwrite arm: restamping must not plant the oversized bytes
    // over a row that carried a real writer's origin.
    conn.execute(
        "UPDATE settings SET origin_terminal_id = 'term-old' WHERE key = ?1",
        rusqlite::params![keys::STORE_NAME],
    )
    .unwrap();
    Settings::set(&conn, keys::STORE_NAME, "Toko Baru").unwrap();
    let terminal_id = Settings::origin_stamp(&conn, keys::STORE_NAME)
        .unwrap()
        .unwrap()
        .1;
    assert!(
        terminal_id.is_empty(),
        "overwrite restamps unpaired, never the oversized identity ({} bytes)",
        terminal_id.len()
    );

    // Counter-pin: an identity exactly at the gate's value cap is a
    // value a canonical door admits, and it still stamps verbatim.
    let at_cap = "t".repeat(64 * 1024);
    conn.execute(
        "UPDATE settings SET value = ?1 WHERE key = ?2",
        rusqlite::params![at_cap, keys::SYNC_TERMINAL_ID],
    )
    .unwrap();
    Settings::set(&conn, "store.city", "Kediri").unwrap();
    let terminal_id = Settings::origin_stamp(&conn, "store.city")
        .unwrap()
        .unwrap()
        .1;
    assert!(
        terminal_id == at_cap,
        "an at-cap identity still stamps verbatim ({} bytes)",
        terminal_id.len()
    );
}

/// `origin_stamp` answers only for a complete stamp: absent key,
/// pre-stamp row, and either half NULL are all `None`, while an
/// empty-string terminal (the unpaired stamp) is a real stamp and
/// must not collapse into `None`.
#[test]
fn origin_lww_origin_stamp_cases() {
    let conn = fresh_stamped();
    assert_eq!(Settings::origin_stamp(&conn, "absent.key").unwrap(), None);

    seed_stamped(&conn, "unstamped", "v", None, None);
    assert_eq!(Settings::origin_stamp(&conn, "unstamped").unwrap(), None);

    seed_stamped(&conn, "created.only", "v", Some(T_MID), None);
    assert_eq!(
        Settings::origin_stamp(&conn, "created.only").unwrap(),
        None,
        "a stamp missing its terminal half is no stamp"
    );

    seed_stamped(&conn, "terminal.only", "v", None, Some("term-a"));
    assert_eq!(
        Settings::origin_stamp(&conn, "terminal.only").unwrap(),
        None,
        "a stamp missing its instant half is no stamp"
    );

    seed_stamped(&conn, "unpaired", "v", Some(T_MID), Some(""));
    assert_eq!(
        Settings::origin_stamp(&conn, "unpaired").unwrap(),
        Some((T_MID.to_string(), String::default())),
        "the empty unpaired terminal is a stamp, distinct from NULL"
    );

    seed_stamped(&conn, "paired", "v", Some(T_MID), Some("term-a"));
    assert_eq!(
        Settings::origin_stamp(&conn, "paired").unwrap(),
        Some((T_MID.to_string(), "term-a".to_string()))
    );
}

/// The convergence rule itself: an older stamp loses even from a
/// terminal that would win the tie-break (the instant dominates),
/// value and stored stamp stay byte-identical, and a newer stamp
/// wins even from a terminal that would lose the tie-break. The
/// first write to an absent key lands whatever its stamp — there is
/// nothing to converge against yet.
#[test]
fn origin_lww_older_stamp_loses_and_newer_stamp_wins() {
    let conn = fresh_stamped();
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        keys::STORE_NAME,
        "First",
        IngestPolicy::RemoteSync,
        T_OLD,
        "term-a",
    )
    .unwrap();
    assert!(landed, "an absent row accepts the first stamped write");
    assert_eq!(
        Settings::origin_stamp(&conn, keys::STORE_NAME).unwrap(),
        Some((T_OLD.to_string(), "term-a".to_string()))
    );

    seed_stamped(&conn, "race.key", "Winner", Some(T_MID), Some("term-b"));
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "race.key",
        "Stale",
        IngestPolicy::RemoteSync,
        T_OLD,
        "term-z",
    )
    .unwrap();
    assert!(!landed, "an older instant loses, tie-break terminal or not");
    assert_eq!(
        Settings::get(&conn, "race.key").unwrap().as_deref(),
        Some("Winner"),
        "a losing write changes no value"
    );
    assert_eq!(
        Settings::origin_stamp(&conn, "race.key").unwrap(),
        Some((T_MID.to_string(), "term-b".to_string())),
        "a losing write changes no stamp"
    );

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "race.key",
        "Newer",
        IngestPolicy::RemoteSync,
        T_NEW,
        "term-a",
    )
    .unwrap();
    assert!(landed, "a newer instant wins, tie-break terminal or not");
    assert_eq!(
        Settings::get(&conn, "race.key").unwrap().as_deref(),
        Some("Newer")
    );
    assert_eq!(
        Settings::origin_stamp(&conn, "race.key").unwrap(),
        Some((T_NEW.to_string(), "term-a".to_string())),
        "the winning stamp replaces the stored one"
    );
}

/// The stamped funnel is an untrusted lane like `set_with_policy`:
/// a filtering policy must gate the typed VALUE, not only the key. Both sync callers
/// pre-validate today, so this pins the funnel contract itself —
/// a caller that forgets must not plant a negative
/// `credit.max_limit` (reads as NO ceiling), a garbage
/// `currency.default`, or an unknown `tax.rounding_mode` under a
/// winning stamp, and an admitted typed value stores canonicalised.
#[test]
fn origin_lww_stamped_write_gates_typed_values_like_the_unstamped_funnel() {
    let conn = fresh_stamped();
    seed_stamped(
        &conn,
        keys::CREDIT_MAX_LIMIT,
        "50000",
        Some(T_MID),
        Some("term-a"),
    );
    // `credit.*` is peer-hazard under RemoteSync, so its typed arm
    // is asked under PortablePackage, the filtering lane that
    // admits the key; currency/tax are admitted by RemoteSync.
    for (policy, key, value) in [
        (IngestPolicy::PortablePackage, keys::CREDIT_MAX_LIMIT, "-1"),
        (
            IngestPolicy::RemoteSync,
            keys::DEFAULT_CURRENCY,
            "not-a-currency",
        ),
        (
            IngestPolicy::RemoteSync,
            keys::TAX_ROUNDING_MODE,
            "round-half-even-ish",
        ),
    ] {
        let landed =
            Settings::set_with_policy_and_stamp(&conn, key, value, policy, T_NEW, "term-b")
                .unwrap();
        assert!(
            !landed,
            "typed garbage for {key} must be refused, winning stamp or not"
        );
    }
    assert_eq!(
        Settings::get(&conn, keys::CREDIT_MAX_LIMIT)
            .unwrap()
            .as_deref(),
        Some("50000"),
        "a refused typed write keeps the existing value"
    );
    assert_eq!(
        Settings::origin_stamp(&conn, keys::CREDIT_MAX_LIMIT).unwrap(),
        Some((T_MID.to_string(), "term-a".to_string())),
        "a refused typed write must not advance the stored stamp"
    );
    assert_eq!(Settings::get(&conn, keys::DEFAULT_CURRENCY).unwrap(), None);
    assert_eq!(Settings::get(&conn, keys::TAX_ROUNDING_MODE).unwrap(), None);

    // Not a deleted arm: a valid typed value still lands under its
    // winning stamp, canonicalised as the typed reader parses it.
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        keys::CREDIT_MAX_LIMIT,
        " 25000 ",
        IngestPolicy::PortablePackage,
        T_NEW,
        "term-b",
    )
    .unwrap();
    assert!(landed, "a valid typed value must land");
    assert_eq!(
        Settings::get(&conn, keys::CREDIT_MAX_LIMIT)
            .unwrap()
            .as_deref(),
        Some("25000")
    );
    assert_eq!(
        Settings::origin_stamp(&conn, keys::CREDIT_MAX_LIMIT).unwrap(),
        Some((T_NEW.to_string(), "term-b".to_string()))
    );
}

/// Equal instants from DIFFERENT terminals resolve by terminal id
/// alone, in both directions — this is the deterministic tie-break
/// two tills editing in the same millisecond converge on.
#[test]
fn origin_lww_equal_instant_resolves_by_terminal_id() {
    let conn = fresh_stamped();
    seed_stamped(&conn, "race.key", "From B", Some(T_MID), Some("term-b"));

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "race.key",
        "From A",
        IngestPolicy::RemoteSync,
        T_MID,
        "term-a",
    )
    .unwrap();
    assert!(!landed, "same instant, lower terminal id loses");
    assert_eq!(
        Settings::get(&conn, "race.key").unwrap().as_deref(),
        Some("From B")
    );

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "race.key",
        "From C",
        IngestPolicy::RemoteSync,
        T_MID,
        "term-c",
    )
    .unwrap();
    assert!(landed, "same instant, higher terminal id wins");
    assert_eq!(
        Settings::get(&conn, "race.key").unwrap().as_deref(),
        Some("From C")
    );
    assert_eq!(
        Settings::origin_stamp(&conn, "race.key").unwrap(),
        Some((T_MID.to_string(), "term-c".to_string()))
    );

    // And the previous winner now loses the same tie it just won.
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "race.key",
        "From B again",
        IngestPolicy::RemoteSync,
        T_MID,
        "term-b",
    )
    .unwrap();
    assert!(!landed, "the tie-break is a total order, not first-arrival");
    assert_eq!(
        Settings::get(&conn, "race.key").unwrap().as_deref(),
        Some("From C")
    );
}

/// An EQUAL stamp from the SAME terminal lands: two successive
/// writes from one till inside one millisecond share a stamp and
/// refusing the second would lose it, while a redelivery of the
/// same write re-landing the same value is harmless. Both halves
/// are pinned — the second write must land, and landing it again
/// must leave value and stamp exactly as they were.
#[test]
fn origin_lww_equal_stamp_same_terminal_relands_idempotently() {
    let conn = fresh_stamped();
    seed_stamped(&conn, "race.key", "First", Some(T_MID), Some("term-a"));

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "race.key",
        "Second same millisecond",
        IngestPolicy::RemoteSync,
        T_MID,
        "term-a",
    )
    .unwrap();
    assert!(
        landed,
        "the same terminal's equal stamp must not be refused"
    );
    assert_eq!(
        Settings::get(&conn, "race.key").unwrap().as_deref(),
        Some("Second same millisecond")
    );

    for _ in 0..2 {
        let landed = Settings::set_with_policy_and_stamp(
            &conn,
            "race.key",
            "Second same millisecond",
            IngestPolicy::RemoteSync,
            T_MID,
            "term-a",
        )
        .unwrap();
        assert!(landed, "a redelivery re-lands harmlessly");
        assert_eq!(
            Settings::get(&conn, "race.key").unwrap().as_deref(),
            Some("Second same millisecond")
        );
        assert_eq!(
            Settings::origin_stamp(&conn, "race.key").unwrap(),
            Some((T_MID.to_string(), "term-a".to_string())),
            "redelivery leaves the stamp exactly as it was"
        );
    }
}

/// A row with no stored instant (pre-stamp row) accepts any stamp,
/// however old — there is no winner to defend. A row with an
/// instant but a NULL terminal compares as the empty unpaired id:
/// an older stamp still loses, the equal empty stamp re-lands, and
/// any paired id wins the equal instant.
#[test]
fn origin_lww_null_origin_accepts_and_partial_null_compares_as_empty() {
    let conn = fresh_stamped();
    seed_stamped(&conn, "pre.stamp", "Legacy", None, None);
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "pre.stamp",
        "Stamped",
        IngestPolicy::RemoteSync,
        T_OLD,
        "term-a",
    )
    .unwrap();
    assert!(landed, "an unstamped row accepts even an old stamp");
    assert_eq!(
        Settings::origin_stamp(&conn, "pre.stamp").unwrap(),
        Some((T_OLD.to_string(), "term-a".to_string()))
    );

    seed_stamped(&conn, "terminal.only", "Legacy", None, Some("term-z"));
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "terminal.only",
        "Stamped",
        IngestPolicy::RemoteSync,
        T_OLD,
        "term-a",
    )
    .unwrap();
    assert!(
        landed,
        "no stored instant means no winner, whatever terminal is stored"
    );

    seed_stamped(&conn, "created.only", "Winner", Some(T_MID), None);
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "created.only",
        "Stale",
        IngestPolicy::RemoteSync,
        T_OLD,
        "term-z",
    )
    .unwrap();
    assert!(
        !landed,
        "a stored instant still defends against older writes"
    );
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "created.only",
        "Unpaired reland",
        IngestPolicy::RemoteSync,
        T_MID,
        "",
    )
    .unwrap();
    assert!(
        landed,
        "NULL terminal compares as the empty id, so the equal empty stamp re-lands"
    );
    assert_eq!(
        Settings::origin_stamp(&conn, "created.only").unwrap(),
        Some((T_MID.to_string(), String::default())),
        "the re-land completes the stamp with the empty terminal"
    );
}

/// Policy refusal precedes the stamp comparison: a refused key
/// writes nothing however new its stamp, creates no row, and leaves
/// an existing row's value AND stamp untouched. The same write
/// under `TrustedLocal` lands, proving the policy — not the stamp
/// machinery — did the refusing.
#[test]
fn origin_lww_policy_refused_stamp_write_writes_nothing() {
    let conn = fresh_stamped();
    seed_stamped(
        &conn,
        keys::MACHINE_ID,
        "own-machine-fingerprint",
        Some(T_OLD),
        Some("term-a"),
    );

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        keys::MACHINE_ID,
        "from-foreign-source",
        IngestPolicy::RemoteSync,
        T_NEW,
        "term-z",
    )
    .unwrap();
    assert!(!landed, "a newer stamp does not buy past the policy");
    assert_eq!(
        Settings::get(&conn, keys::MACHINE_ID).unwrap().as_deref(),
        Some("own-machine-fingerprint")
    );
    assert_eq!(
        Settings::origin_stamp(&conn, keys::MACHINE_ID).unwrap(),
        Some((T_OLD.to_string(), "term-a".to_string())),
        "a refused write must not advance the stored stamp either"
    );

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "local_api.enabled",
        "true",
        IngestPolicy::PortablePackage,
        T_NEW,
        "term-z",
    )
    .unwrap();
    assert!(!landed, "manager-owned keys refuse under the package lane");
    assert_eq!(
        Settings::get(&conn, "local_api.enabled").unwrap(),
        None,
        "a refused write creates no row"
    );

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        keys::MACHINE_ID,
        "minted-locally",
        IngestPolicy::TrustedLocal,
        T_NEW,
        "term-z",
    )
    .unwrap();
    assert!(
        landed,
        "TrustedLocal admits what the untrusted lanes refuse"
    );
    assert_eq!(
        Settings::origin_stamp(&conn, keys::MACHINE_ID).unwrap(),
        Some((T_NEW.to_string(), "term-z".to_string()))
    );
}

/// The funnel enforces the canonical stamp shape it used to only
/// document: garbage that would win lexicographically, an
/// offset-spelled newer instant, a second-precision spelling, an
/// impossible date, and the empty stamp on an ADMITTED key are all
/// refused `Ok(false)` — nothing stored, existing value and stamp
/// untouched, no row created. A canonical stamp still lands after
/// the refusals, so the check refuses spellings, not writes.
#[test]
fn origin_lww_noncanonical_stamp_refused_and_not_stored() {
    let conn = fresh_stamped();
    seed_stamped(&conn, "race.key", "Winner", Some(T_MID), Some("term-b"));
    for stamp in [
        "zzzz-not-a-stamp",
        "2026-12-25T19:00:00.000+07:00",
        "2026-12-25T12:00:00Z",
        "2026-02-30T12:00:00.000Z",
        "2026-12-25T12:00:60.000Z",
        "",
    ] {
        let landed = Settings::set_with_policy_and_stamp(
            &conn,
            "race.key",
            "Poison",
            IngestPolicy::RemoteSync,
            stamp,
            "term-z",
        )
        .unwrap();
        assert!(!landed, "non-canonical stamp {stamp:?} must be refused");
        let landed = Settings::set_with_policy_and_stamp(
            &conn,
            "absent.key",
            "Poison",
            IngestPolicy::RemoteSync,
            stamp,
            "term-z",
        )
        .unwrap();
        assert!(!landed, "non-canonical stamp {stamp:?} creates no row");
    }
    assert_eq!(
        Settings::get(&conn, "race.key").unwrap().as_deref(),
        Some("Winner"),
        "a refused stamp changes no value"
    );
    assert_eq!(
        Settings::origin_stamp(&conn, "race.key").unwrap(),
        Some((T_MID.to_string(), "term-b".to_string())),
        "a refused stamp must not advance the stored stamp"
    );
    assert_eq!(Settings::get(&conn, "absent.key").unwrap(), None);

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "race.key",
        "Canonical",
        IngestPolicy::RemoteSync,
        T_NEW,
        "term-a",
    )
    .unwrap();
    assert!(landed, "a canonical newer stamp still wins");
    assert_eq!(
        Settings::origin_stamp(&conn, "race.key").unwrap(),
        Some((T_NEW.to_string(), "term-a".to_string()))
    );
}

/// Policy refusal precedes stamp validation: a hazard key carrying
/// the empty stamp the sync door presents for refused keys (or any
/// garbage) is warn-and-consume `Ok(false)`, never an error and
/// never stored — validating it would quarantine the item instead
/// of consuming it.
#[test]
fn origin_lww_hazard_key_empty_stamp_still_consumed() {
    let conn = fresh_stamped();
    for stamp in ["", "zzzz-not-a-stamp"] {
        let landed = Settings::set_with_policy_and_stamp(
            &conn,
            keys::MACHINE_ID,
            "from-foreign-source",
            IngestPolicy::RemoteSync,
            stamp,
            "term-z",
        )
        .unwrap();
        assert!(!landed, "hazard key is consumed, stamp {stamp:?} or not");
    }
    assert_eq!(Settings::get(&conn, keys::MACHINE_ID).unwrap(), None);
}

/// A stored non-canonical stamp is poison: garbage sorts after
/// every canonical stamp, so without healing one such row would
/// block all future writes forever. The funnel treats it as
/// unstamped — even an OLD canonical write lands and replaces the
/// stamp — for garbage, offset-spelled, and shape-canonical but
/// out-of-range stored stamps alike. Once healed, the canonical
/// stamp defends normally: a stale write loses and the equal
/// same-terminal write re-lands.
#[test]
fn origin_lww_stored_noncanonical_stamp_healed_by_canonical_write() {
    let conn = fresh_stamped();
    for (key, poison) in [
        ("garbage.key", "zzzz-garbage"),
        ("offset.key", "2026-12-25T19:00:00.000+07:00"),
        ("range.key", "9999-99-99T99:99:99.999Z"),
    ] {
        seed_stamped(&conn, key, "Poisoned", Some(poison), Some("term-z"));
        let landed = Settings::set_with_policy_and_stamp(
            &conn,
            key,
            "Healed",
            IngestPolicy::RemoteSync,
            T_OLD,
            "term-a",
        )
        .unwrap();
        assert!(landed, "stored poison {poison:?} must not block healing");
        assert_eq!(
            Settings::get(&conn, key).unwrap().as_deref(),
            Some("Healed")
        );
        assert_eq!(
            Settings::origin_stamp(&conn, key).unwrap(),
            Some((T_OLD.to_string(), "term-a".to_string())),
            "healing replaces the poisoned stamp with the canonical one"
        );
    }

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "garbage.key",
        "Stale",
        IngestPolicy::RemoteSync,
        "2026-12-25T09:00:00.000Z",
        "term-z",
    )
    .unwrap();
    assert!(!landed, "the healed stamp defends against stale writes");
    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        "garbage.key",
        "Same millisecond",
        IngestPolicy::RemoteSync,
        T_OLD,
        "term-a",
    )
    .unwrap();
    assert!(landed, "the healed equal same-terminal stamp re-lands");
}

/// The unmigrated fixture shape (no stamp columns) degrades to the
/// unstamped write instead of erroring: `set` lands, `origin_stamp`
/// answers `None`, and the stamped door falls back to the plain
/// policy write — which means the stamp is IGNORED there, so even
/// an ancient stamp overwrites. That last half is the documented
/// fallback, pinned so it cannot silently become a refusal (a
/// migrated database never takes this arm). Policy refusal still
/// refuses on the fallback path.
#[test]
fn origin_lww_no_column_fixture_falls_back_to_unstamped_write() {
    let conn = fresh();
    Settings::set(&conn, keys::STORE_NAME, "Legacy").unwrap();
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("Legacy")
    );
    assert_eq!(
        Settings::origin_stamp(&conn, keys::STORE_NAME).unwrap(),
        None,
        "no stamp columns, no stamp to report — not an error"
    );

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        keys::STORE_NAME,
        "Fallback overwrite",
        IngestPolicy::RemoteSync,
        T_OLD,
        "term-a",
    )
    .unwrap();
    assert!(landed, "the fallback is the unstamped policy write");
    assert_eq!(
        Settings::get(&conn, keys::STORE_NAME).unwrap().as_deref(),
        Some("Fallback overwrite"),
        "with no columns the stamp cannot be compared and does not gate"
    );

    let landed = Settings::set_with_policy_and_stamp(
        &conn,
        keys::MACHINE_ID,
        "from-foreign-source",
        IngestPolicy::RemoteSync,
        T_NEW,
        "term-z",
    )
    .unwrap();
    assert!(!landed, "policy refusal survives the fallback");
    assert_eq!(Settings::get(&conn, keys::MACHINE_ID).unwrap(), None);
}

/// The manager-owned refusal as a question: `None` for ordinary
/// keys (including near-miss spellings with no dot family), the one
/// fixed sentence for manager keys — generic `dedicated` owner when
/// the lane cannot name one, the named owner when it can. The
/// predicate folds, so variant spellings refuse too, and the
/// sentence names the key AS HANDED IN, never a value (it takes
/// none). The audit-sweep marker rides the same predicate and
/// refuses with the same sentence.
#[test]
fn manager_owned_key_refusal_names_the_owner_and_folds_variants() {
    for key in [
        keys::STORE_NAME,
        keys::SMTP_CONFIG,
        "local_api",
        "local_apix.enabled",
        "lan_server",
    ] {
        assert_eq!(
            Settings::manager_owned_key_refusal(key, None),
            None,
            "{key} is not manager-owned and must not be refused"
        );
        assert_eq!(
            Settings::manager_owned_key_refusal(key, Some("Local API")),
            None,
            "naming an owner must not widen the refusal to {key}"
        );
    }

    assert_eq!(
        Settings::manager_owned_key_refusal("local_api.enabled", None).as_deref(),
        Some("local_api.enabled is managed by the dedicated controls — use those"),
        "the unnamed lane gets the generic owner spelling"
    );
    assert_eq!(
        Settings::manager_owned_key_refusal("local_api.enabled", Some("Local API")).as_deref(),
        Some("local_api.enabled is managed by the Local API controls — use those"),
        "the named lane gets its owner label in the same sentence"
    );

    for key in ["LAN_SERVER.BIND", "  Local_api.enabled\t"] {
        let msg = Settings::manager_owned_key_refusal(key, None)
            .unwrap_or_else(|| panic!("{key:?} is a folded manager key and must refuse"));
        assert!(
            msg.starts_with(key),
            "the refusal names the key as handed in, got: {msg}"
        );
    }

    assert_eq!(
        Settings::manager_owned_key_refusal(keys::AUDIT_SWEEP_MARKER_KEY, None).as_deref(),
        Some("audit.retention_sweep_active is managed by the dedicated controls — use those"),
        "the sweep marker refuses through the same one sentence"
    );
}

/// The typed-value gate's deliberate asymmetries, pinned as a set:
/// currency and credit-limit values canonicalise the spelling
/// variants a legitimate producer can emit (padding, case, sign,
/// leading zeros), while `tax.rounding_mode` is exact — a padded or
/// upper-case mode refuses rather than canonicalising, because no
/// producer emits one. A padded KEY refuses but a padded TERMINAL
/// passes (only an empty-after-trim terminal refuses): the key is
/// the row identity a reader must match byte-for-byte, the terminal
/// is an origin label the shells substitute. Unknown keys pass
/// verbatim, hazard keys included — this gate is not the credential
/// or manager refusal, and callers ask those first.
#[test]
fn validated_value_canonicalises_currency_and_credit_but_tax_is_exact() {
    for key in [
        keys::DEFAULT_CURRENCY,
        "store.default_currency",
        keys::RATE_SYNC_BASE_CURRENCY,
    ] {
        assert_eq!(
            Settings::validated_value(key, " usd ", "term-a").unwrap(),
            "USD",
            "{key} canonicalises padding and case"
        );
        assert!(
            Settings::validated_value(key, "us d", "term-a").is_err(),
            "{key} still refuses a non-code"
        );
    }
    assert_eq!(
        Settings::validated_value(keys::CREDIT_MAX_LIMIT, " +007500 ", "term-a").unwrap(),
        "7500",
        "credit limit canonicalises padding, sign and leading zeros"
    );
    assert_eq!(
        Settings::validated_value(keys::CREDIT_MAX_LIMIT, "0", "term-a").unwrap(),
        "0",
        "zero is a legitimate ceiling value, not a refusal"
    );
    for key in [
        keys::RECEIPT_MARGIN_TOP,
        keys::RECEIPT_MARGIN_BOTTOM,
        keys::RECEIPT_MARGIN_LEFT,
        keys::RECEIPT_MARGIN_RIGHT,
        keys::CREDIT_REMINDER_INTERVAL,
    ] {
        assert_eq!(
            Settings::validated_value(key, " +007 ", "term-a").unwrap(),
            "7",
            "{key} canonicalises like the credit limit"
        );
        assert_eq!(
            Settings::validated_value(key, "0", "term-a").unwrap(),
            "0",
            "{key}: zero is legitimate"
        );
        for bad in ["-1", "", "1.5"] {
            assert!(
                matches!(
                    Settings::validated_value(key, bad, "term-a"),
                    Err(PlatformError::Validation { .. })
                ),
                "{key}: {bad:?} refuses as Validation"
            );
        }
    }

    for mode in ["half_up", "truncate"] {
        assert_eq!(
            Settings::validated_value(keys::TAX_ROUNDING_MODE, mode, "term-a").unwrap(),
            mode
        );
    }
    for mode in [" half_up", "half_up ", "HALF_UP", "Truncate"] {
        assert!(
            Settings::validated_value(keys::TAX_ROUNDING_MODE, mode, "term-a").is_err(),
            "tax.rounding_mode is exact: {mode:?} refuses, never canonicalises"
        );
    }

    assert!(
        Settings::validated_value(" store.name", "Warung", "term-a").is_err(),
        "a padded key writes a row no reader reads"
    );
    assert_eq!(
        Settings::validated_value(keys::STORE_NAME, "Warung", " term-a ").unwrap(),
        "Warung",
        "a padded terminal passes: only empty-after-trim refuses"
    );
    let err = Settings::validated_value(keys::STORE_NAME, "Warung", "  ")
        .expect_err("a whitespace-only terminal is no origin");
    assert!(
        err.to_string().contains("terminal_id"),
        "the refusal names the terminal field, got: {err}"
    );

    assert_eq!(
        Settings::validated_value("future.note", "  keep verbatim  ", "term-a").unwrap(),
        "  keep verbatim  ",
        "unknown keys pass byte-identical, padding included"
    );
    assert_eq!(
        Settings::validated_value(keys::STRIPE_API_KEY, "sk_live_x", "term-a").unwrap(),
        "sk_live_x",
        "the typed gate alone does not refuse credentials — the funnel asks that first"
    );
    assert_eq!(
        Settings::validated_value("local_api.enabled", "true", "term-a").unwrap(),
        "true",
        "nor manager keys — ordering of the refusals is the caller's contract"
    );
}

/// A case variant of a typed key is the whitespace-padded key's twin:
/// the gate matches typed arms by exact spelling and every canonical
/// reader reads the exact row, so `Credit.Max_Limit` admitted here
/// lands as a distinct inert row — the save reports success, the
/// ceiling silently never takes effect, and the garbage the exact
/// spelling refuses (`-1`) is stored verbatim. The mirror door
/// already refuses these spellings; the canonical gate is the one
/// definition both doors apply, so it refuses them itself. Case
/// variants of ordinary keys stay distinct rows (open namespace).
#[test]
fn validated_value_refuses_case_variants_of_typed_keys() {
    for canonical in [
        keys::DEFAULT_CURRENCY,
        "store.default_currency",
        keys::RATE_SYNC_BASE_CURRENCY,
        keys::CREDIT_MAX_LIMIT,
        keys::CREDIT_REMINDER_INTERVAL,
        keys::RECEIPT_MARGIN_TOP,
        keys::RECEIPT_MARGIN_BOTTOM,
        keys::RECEIPT_MARGIN_LEFT,
        keys::RECEIPT_MARGIN_RIGHT,
        keys::TAX_ROUNDING_MODE,
    ] {
        let variant = canonical.to_ascii_uppercase();
        for value in ["-1", "garbage"] {
            let err = Settings::validated_value(&variant, value, "term-a")
                .expect_err("case variant of a typed key must refuse");
            assert!(
                matches!(err, PlatformError::Validation { field: "key", .. }),
                "{variant}: refusal is a key Validation, got: {err}"
            );
            assert!(
                err.to_string().contains(canonical),
                "{variant}: refusal names the exact spelling {canonical}, got: {err}"
            );
        }
    }
    // A valid value under a variant spelling refuses too: admitted, it
    // would still write the inert row no reader reads.
    assert!(
        Settings::validated_value("Currency.Default", "USD", "term-a").is_err(),
        "valid value, variant spelling: still the inert-row refusal"
    );
    assert_eq!(
        Settings::validated_value("Future.Note", "keep", "term-a").unwrap(),
        "keep",
        "case variants of ordinary keys stay distinct rows"
    );
}

// ── Settings bounds (Wave 2): open namespace, bounded rows ──────────

#[test]
fn set_tracked_refuses_oversized_value_and_bad_key_shape() {
    let conn = fresh_with_delta();
    let big = "A".repeat(64 * 1024 + 1);
    let err = Settings::set_tracked(&conn, "future.note", &big, "term-a")
        .expect_err("value past the cap must refuse");
    assert!(
        err.to_string().contains("future.note"),
        "error names key: {err}"
    );
    assert!(
        !err.to_string().contains(&big[..64]),
        "error must not carry value"
    );
    assert_eq!(Settings::get(&conn, "future.note").unwrap(), None);
    for key in ["bad key!", "bad/key", &"k".repeat(129)] {
        Settings::set_tracked(&conn, key, "x", "term-a")
            .expect_err("key past length/charset bounds must refuse");
    }
    // The legitimately large logo keeps its larger allowance.
    let logo = "A".repeat(200_000);
    Settings::set_tracked(&conn, keys::STORE_LOGO, &logo, "term-a").unwrap();
}

#[test]
fn untrusted_ingest_skips_oversized_rows_per_item() {
    let conn = fresh();
    let big = "B".repeat(64 * 1024 + 1);
    for policy in [IngestPolicy::PortablePackage, IngestPolicy::RemoteSync] {
        assert!(!Settings::set_with_policy(&conn, "future.note", &big, policy).unwrap());
        assert!(Settings::set_with_policy(&conn, "future.note", "small", policy).unwrap());
    }
}

#[test]
fn key_flood_refuses_new_namespace_keys_but_admits_updates() {
    let conn = fresh_with_delta();
    for i in 0..2048 {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, 'x')",
            rusqlite::params![format!("flood.k{i}")],
        )
        .unwrap();
    }
    Settings::set_tracked(&conn, "flood.one_more", "x", "term-a")
        .expect_err("namespace at cap must refuse a new key");
    Settings::set_tracked(&conn, "flood.k0", "updated", "term-a")
        .expect("updating an existing key is not a flood");
    Settings::set_tracked(&conn, "other.key", "x", "term-a")
        .expect("a different namespace still has room");
}

#[test]
fn total_bytes_cap_refuses_growth_but_admits_shrink() {
    let conn = fresh_with_delta();
    let chunk = "C".repeat(2 * 1024 * 1024);
    for i in 0..8 {
        Settings::set(&conn, &format!("bulk.k{i}"), &chunk).unwrap();
    }
    Settings::set_tracked(&conn, "bulk.one_more", "x", "term-a")
        .expect_err("total bytes at cap must refuse growth");
    Settings::set_tracked(&conn, "bulk.k0", "small", "term-a")
        .expect("shrinking an existing row is always admitted");
}

#[test]
fn portable_package_refuses_destination_bearing_keys() {
    let conn = fresh();
    for key in [
        "auth.token_revocations",
        "report_schedule",
        "cloud_export_config",
        "report_delivery:2026-01",
        " Report_Schedule ",
    ] {
        for policy in [IngestPolicy::PortablePackage, IngestPolicy::RemoteSync] {
            assert!(
                !policy.admits(key),
                "{policy:?} must refuse protected key {key:?}"
            );
            assert!(!Settings::set_with_policy(&conn, key, "planted", policy).unwrap());
        }
    }
    Settings::set(&conn, "report_schedule", "own").unwrap();
    assert!(
        Settings::load_exportable(&conn)
            .unwrap()
            .iter()
            .all(|(k, _)| k != "report_schedule"),
        "destination keys do not leave in a package either"
    );
}

// ── The delta ledger two failure paths (round 255) ───────────────────────

/// A ledger that refuses every insert.
///
/// A trigger is the structural stand-in for the UNIQUE collision the retry
/// loop exists for: `RAISE(ABORT, ...)` surfaces as `SQLITE_CONSTRAINT_TRIGGER`,
/// which rusqlite maps to `ErrorCode::ConstraintViolation` - exactly the class
/// `write_delta_standalone` treats as transient and `write_delta_nested` rolls
/// its savepoint back for.
fn fresh_with_a_refusing_ledger() -> rusqlite::Connection {
    let conn = fresh_with_delta();
    conn.execute_batch(
        "CREATE TRIGGER ledger_refuses_every_row
             BEFORE INSERT ON setting_updated
         BEGIN
             SELECT RAISE(ABORT, 'ledger refused this delta');
         END;",
    )
    .unwrap();
    conn
}

fn ledger_rows(conn: &rusqlite::Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM setting_updated", [], |row| row.get(0))
        .unwrap()
}

/// A nested caller (already inside its own transaction) gets the SAVEPOINT
/// variant: the failed insert is rolled back to the savepoint, the error is
/// returned, and the caller transaction keeps working - the point of the
/// savepoint is that one refused delta does not poison the surrounding batch.
#[test]
fn nested_delta_write_rolls_the_savepoint_back_and_leaves_the_transaction_usable() {
    let conn = fresh_with_a_refusing_ledger();
    let tx = conn.unchecked_transaction().unwrap();
    let err = Settings::write_delta(&tx, "receipt.footer", "v1", "term-a")
        .expect_err("a refused ledger insert must surface to the caller");
    assert!(
        matches!(
            err,
            PlatformError::Db(rusqlite::Error::SqliteFailure(ref failure, _))
                if failure.code == rusqlite::ErrorCode::ConstraintViolation
        ),
        "expected a constraint-class error, got {err:?}"
    );
    assert_eq!(
        ledger_rows(&tx),
        0,
        "ROLLBACK TO must undo the attempted insert"
    );
    tx.execute(
        "INSERT INTO settings (key, value) VALUES ('probe.key', 'x')",
        [],
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        Settings::get(&conn, "probe.key").unwrap().as_deref(),
        Some("x"),
        "the caller transaction must still commit after a rolled-back delta"
    );
}

/// A standalone caller walks the bounded retry: every attempt is transient
/// (constraint class), so the loop burns all 32 tries and gives up with the
/// same error - and each attempt's ROLLBACK must leave the connection back in
/// autocommit, or the next settings write on this connection would fail.
#[test]
fn standalone_delta_write_gives_up_after_the_bounded_retries_and_leaves_no_open_transaction() {
    let conn = fresh_with_a_refusing_ledger();
    let err = Settings::write_delta(&conn, "receipt.footer", "v1", "term-a")
        .expect_err("the retry budget must exhaust");
    assert!(
        matches!(
            err,
            PlatformError::Db(rusqlite::Error::SqliteFailure(ref failure, _))
                if failure.code == rusqlite::ErrorCode::ConstraintViolation
        ),
        "expected the original constraint-class error, got {err:?}"
    );
    assert_eq!(ledger_rows(&conn), 0, "no attempt may leave a row behind");
    assert!(
        conn.is_autocommit(),
        "each attempt's ROLLBACK must leave the connection outside a transaction"
    );
    Settings::set(&conn, "probe.key", "x").unwrap();
    assert_eq!(
        Settings::get(&conn, "probe.key").unwrap().as_deref(),
        Some("x"),
        "the connection must stay usable after the give-up"
    );
}

/// The tablet LAN pairing family upstream (AGENT3-0938-RESIDUALS-01):
/// `lan_client.noise_static` is the sealed Noise static secret the
/// tablet presents on every LAN handshake, and `lan_client.server_addr`
/// is where it dials and presents that identity. Neither was named by
/// any upstream predicate — the credential deny list had no row for
/// the identity slot and the manager-owned rule covered the desktop
/// `lan_server.*` family only — so the canonical generic doors
/// admitted both: the identity could be read back / exported /
/// planted, and the dial target repointed at a chosen host. A
/// settings-mirror-local refusal carried this meanwhile; this pin is
/// the upstream rule that lets that mirror arm be deleted. Reads of
/// non-credential family members stay open (manager-owned is a write
/// rule, matching `lan_server.bind`); `TrustedLocal` still admits
/// the family because the identity loader mints through it.
#[test]
fn lan_client_pairing_family_refuses_on_the_generic_doors() {
    // Credential half: the sealed identity slot, folded like every
    // deny-list row.
    for key in ["lan_client.noise_static", "  LAN_CLIENT.NOISE_STATIC\t"] {
        assert!(
            keys::is_secret_setting_key(key),
            "{key:?} is the sealed LAN identity and must be deny-listed"
        );
        assert!(
            keys::is_non_exportable_setting_key(key),
            "{key:?} must never leave the backend"
        );
    }
    // Manager-owned half: the whole pairing family, folded, with the
    // family boundary exact (no dot, no family).
    for key in [
        "lan_client.server_addr",
        "lan_client.noise_static",
        "lan_client.future_pairing_knob",
        "  Lan_Client.Server_Addr\t",
    ] {
        assert!(is_manager_owned_key(key), "{key:?} is manager-owned");
        assert!(
            Settings::manager_owned_key_refusal(key, None).is_some(),
            "{key:?} must refuse at the generic write door"
        );
        for policy in [IngestPolicy::PortablePackage, IngestPolicy::RemoteSync] {
            assert!(!policy.admits(key), "{policy:?} must refuse {key:?}");
        }
        assert!(
            IngestPolicy::TrustedLocal.admits(key),
            "TrustedLocal mints/writes {key:?} itself and must admit it"
        );
    }
    for key in ["lan_client", "lan_clientx.note"] {
        assert!(!is_manager_owned_key(key), "{key:?} is not the family");
        assert!(
            !keys::is_secret_setting_key(key),
            "{key:?} is not a credential"
        );
    }

    // Door behaviour, not just predicates: untrusted writes land
    // nothing, the tracked funnel errors on the identity slot, and
    // export excludes seeded family rows.
    let conn = fresh();
    for policy in [IngestPolicy::PortablePackage, IngestPolicy::RemoteSync] {
        for key in ["lan_client.server_addr", "lan_client.noise_static"] {
            let written = Settings::set_with_policy(&conn, key, "planted", policy).unwrap();
            assert!(!written, "{policy:?} must not write {key}");
            assert_eq!(
                Settings::get(&conn, key).unwrap(),
                None,
                "a refused {key} write must leave no row"
            );
        }
    }
    Settings::set_tracked(&conn, "lan_client.noise_static", "sealed-blob", "term-1")
        .expect_err("the tracked funnel must refuse the sealed LAN identity");
    assert_eq!(
        Settings::get(&conn, "lan_client.noise_static").unwrap(),
        None,
        "the refused identity write must leave no row"
    );
    Settings::set(&conn, "lan_client.noise_static", "sealed-blob").unwrap();
    Settings::set(&conn, "lan_client.server_addr", "192.0.2.1:7777").unwrap();
    Settings::set(&conn, keys::STORE_NAME, "Warung").unwrap();
    let exportable: Vec<String> = Settings::load_exportable(&conn)
        .unwrap()
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert!(
        !exportable.iter().any(|key| key.starts_with("lan_client.")),
        "no lan_client row may travel in a package, got {exportable:?}"
    );
    assert!(
        exportable.iter().any(|key| key == keys::STORE_NAME),
        "ordinary rows still export, got {exportable:?}"
    );
}
