/*
last audited 25-07-26 by RSA-Agent (modules-settings slice A: repository verified)
crate: modules-settings | status: SAFE | lint: CLEAN
findings: MSL-5 — SettingsRepository.set writes the settings table directly WITHOUT the DB-08 delta ledger (no versioned delta row) and without platform-core typed.rs encrypted-at-rest handling. STATUS AS MEASURED 12-09-26, credential arm closed 2026-12-25: DORMANT, DOCUMENTED, PINNED — zero production callers (tree-wide untruncated git grep for SettingsRepository / SettingsService / modules_settings:: plus alias and re-export forms; the only non-test caller of this fn is SettingsService::set, which is itself a door and not a consumer). The remaining hazard is stated on the function; the credential refusal is pinned by set_refuses_every_deny_listed_credential_key.
UPDATE 2026-12-25: the credential arm is CLOSED. kasirmu-core became a normal dependency (Phase 3 P3.2) and re-exports platform-core's keys module, so the authoritative is_secret_setting_key predicate is reachable with no new dependency edge and no re-transcribed deny list; get/set now refuse deny-listed keys (near-miss spellings fold onto the list). Stricter than the funnel in one place: the funnel's exact-spelling smtp_config cleartext exception is not replicated here, so the mirror refuses it too — fail-safe for a door with zero production callers. Still open: no permission check, no ingest policy, no delta ledger.
next: when this mirror is wired into the runtime, route writes through platform_core::settings::Settings::set_tracked for the delta ledger and policy arms | perf: N/A
*/
//! Settings Repository — key-value database persistence layer.

use crate::error::SettingsError;
use kasirmu_core::CoreError;
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};
use kasirmu_core::settings::keys::{
    CREDIT_MAX_LIMIT, CREDIT_REMINDER_INTERVAL, DEFAULT_CURRENCY, HARDWARE_TOKEN,
    RATE_SYNC_BASE_CURRENCY, RECEIPT_MARGIN_BOTTOM, RECEIPT_MARGIN_LEFT, RECEIPT_MARGIN_RIGHT,
    RECEIPT_MARGIN_TOP, TAX_ROUNDING_MODE, device_base, is_peer_named_hazard_key,
    is_secret_setting_key, normalised_candidate,
};

use rusqlite::Connection;

/// The keys the canonical typed-value gate
/// (`Settings::validated_value`) types, by their exact spellings —
/// the same arms that gate matches, named through the constants that
/// own the spellings. `store.default_currency` is the legacy fallback
/// currency key; its constant is crate-private upstream, so the
/// literal is carried here. When the gate gains a typed arm, this
/// list gains the key in the same change.
const TYPED_KEYS: &[&str] = &[
    DEFAULT_CURRENCY,
    "store.default_currency",
    RATE_SYNC_BASE_CURRENCY,
    CREDIT_MAX_LIMIT,
    CREDIT_REMINDER_INTERVAL,
    RECEIPT_MARGIN_TOP,
    RECEIPT_MARGIN_BOTTOM,
    RECEIPT_MARGIN_LEFT,
    RECEIPT_MARGIN_RIGHT,
    TAX_ROUNDING_MODE,
];

/// The API token-revocation record: application-owned security state
/// (global/terminal cutoffs and a jti denylist) persisted in the
/// settings table by kasirmu-api's revocation lane
/// (`revocation::SETTINGS_KEY`) and consulted on every authenticated
/// request. Its constant lives in that crate, which this module does
/// not depend on, so the literal is carried here — the same shape as
/// the legacy currency literal in `TYPED_KEYS` above. No canonical
/// predicate the mirror asks names it: it is not a credential, not
/// manager-owned, not device identity, and not a peer-named hazard,
/// so without this arm the unpermissioned mirror could overwrite it
/// and an empty value — which the reader parses as an empty record —
/// would un-revoke every token, including a revoke-all issued for a
/// compromised signing secret.
const TOKEN_REVOCATIONS_KEY: &str = "auth.token_revocations";

/// Audit-owned security state persisted in the settings table by
/// kasirmu-core's audit lane: the hash-chain re-anchor point chain
/// verification starts from (`audit.chain.anchor`), the keyed head
/// checkpoint (`audit.chain.head.v1`, kasirmu-crypto), and the rate
/// limiter's window/count/dropped/gap accounting
/// (`audit.rate_limit.*`). Their constants live in crates this
/// module does not depend on for them, so the literals are carried
/// here — the same shape as `TOKEN_REVOCATIONS_KEY` above. No
/// canonical predicate the mirror asks names them, so without this
/// arm the unpermissioned mirror could re-anchor or decapitate
/// chain verification, saturate the limiter to drop non-security
/// audit writes, or falsify the dropped/gap accounting. The sweep
/// marker (`audit.retention_sweep_active`) is absent on purpose:
/// `manager_owned_key_refusal` already refuses it.
const AUDIT_OWNED_KEYS: &[&str] = &[
    "audit.chain.anchor",
    "audit.chain.head.v1",
    "audit.rate_limit.count",
    "audit.rate_limit.window_start",
    "audit.rate_limit.dropped_total",
    "audit.rate_limit.gap_window",
];

/// The persisted sync vector clock: platform-sync's `CLOCK_KEY`
/// (`platform/sync/src/crdt/clock_store.rs`), the counter the daemon
/// seeds its push stamping from and persists after every push attempt
/// so a restart cannot rewind it. Its constant lives in a crate this
/// module does not depend on, so the literal is carried here — the
/// same shape as `TOKEN_REVOCATIONS_KEY` above. No canonical
/// predicate the mirror asks names it: it is not a credential, not
/// manager-owned, not device identity, and not a peer-named hazard
/// (`sync_server_url`/`sync_enabled` are listed, the clock is not),
/// so without this arm the unpermissioned mirror could rewind it —
/// the server then classifies every push from this terminal as stale
/// and conflict detection silently stops — or plant garbage, which
/// degrades the terminal to unstamped pushes.
const SYNC_CLOCK_COUNTER_KEY: &str = "sync.clock.counter";

/// The settings module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("settings");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// Database access repository for key-value settings.
///
/// Phase 3 P3.2: the repository now reaches the database through a
/// [`NamespacedStore`] scoped to the `settings` namespace rather than a bare
/// `&Connection`. `settings` owns the `settings` table
/// (`modules/ownership.json`), so it holds no foreign grant; the grant set is
/// derived from the embedded manifest (Phase 4 P4.1). Every statement is
/// checked against the ownership map before it runs — a future edit that
/// reached for another vertical's table would fail the check instead of
/// compiling into a silent foreign read.
pub struct SettingsRepository<'a> {
    ns: NamespacedStore<'a>,
}

impl<'a> SettingsRepository<'a> {
    /// Create a new `SettingsRepository` over the module's own namespace.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Validate a key before either door touches the table: empty or
    /// whitespace-padded keys write rows no canonical reader reads (the
    /// tracked funnel refuses the same shapes), case variants of typed
    /// keys refuse (a spelling no reader reads), and deny-listed credential
    /// keys refuse via platform-core's predicate, reached through the
    /// kasirmu-core re-export — the deny list itself is never copied here.
    /// The scoped spelling of a credential (`smtp_config:{tenant}`, the
    /// per-tenant form kasirmu-api writes) refuses too: the canonical
    /// identity predicate is deliberately suffix-blind, so the exact-name
    /// question never sees the scoped row, and this zero-caller mirror
    /// already refuses stricter than the funnel where a credential is
    /// concerned. The refusal names the key, never the value.
    fn validate_key(key: &str) -> Result<(), SettingsError> {
        if key.trim().is_empty() || key.trim() != key {
            return Err(SettingsError::validation(
                "key",
                "settings key must be non-empty and unpadded",
            ));
        }
        // A case variant of a typed key names a money/tax setting in
        // a spelling neither the typed-value gate nor any canonical
        // reader matches: admitted, it lands as a distinct row that
        // silently never takes effect (and stores verbatim the
        // garbage the exact spelling refuses). Refuse the variant;
        // case variants of ordinary keys stay distinct rows.
        if let Some(canonical) = TYPED_KEYS
            .iter()
            .find(|typed| **typed != key && typed.eq_ignore_ascii_case(key))
        {
            return Err(SettingsError::validation(
                "key",
                format!(
                    "{key} is a case variant of the typed setting {canonical} — use the exact spelling"
                ),
            ));
        }
        if is_secret_setting_key(key) {
            return Err(SettingsError::validation(
                "key",
                format!(
                    "{key} holds a credential — the settings mirror refuses to store or return it in cleartext"
                ),
            ));
        }
        // The rotated hardware attestation token is a credential in
        // everything but list membership: minted by the licence
        // server, presented back on every status check, stored in
        // cleartext, and on neither the secret deny list nor the
        // non-exportable device list — so without this arm the read
        // door hands it verbatim to an unpermissioned caller (the
        // write door refused it only incidentally, via the
        // `hardware.` peer-hazard prefix). Folded like the deny
        // list, scoped spelling included; the refusal names the
        // key, never the value.
        let candidate = normalised_candidate(key);
        let scoped_candidate = key
            .split_once(':')
            .map(|(base, _scope)| normalised_candidate(base));
        if candidate == HARDWARE_TOKEN || scoped_candidate.as_deref() == Some(HARDWARE_TOKEN) {
            return Err(SettingsError::validation(
                "key",
                format!(
                    "{key} is the hardware attestation token — the settings mirror refuses to store or return it in cleartext"
                ),
            ));
        }
        // The scoped form of a credential name is the same credential
        // under a tenant suffix; ask the same predicate about the base
        // before the first colon rather than restating the deny list.
        // Ordinary scoped keys (a branch-scoped store name) pass: the
        // refusal is the credential base, not the colon.
        if let Some((base, _scope)) = key.split_once(':')
            && is_secret_setting_key(base)
        {
            return Err(SettingsError::validation(
                "key",
                format!(
                    "{key} is the scoped form of a credential setting — the settings mirror refuses to store or return it in cleartext"
                ),
            ));
        }
        Ok(())
    }

    /// Ask the canonical typed-value gate the one question both doors
    /// share, mapping its refusal onto this crate's error without
    /// echoing the value beyond the gate's own wording.
    fn canonical_value(key: &str, value: &str) -> Result<String, SettingsError> {
        kasirmu_core::settings::Settings::validated_value(key, value, "settings-mirror").map_err(
            |err| match err {
                CoreError::Validation { field, message } => {
                    SettingsError::validation(field, message)
                }
                // validated_value refuses with Validation today; anything
                // else still refuses, without echoing the value.
                _ => SettingsError::validation(
                    "value",
                    "settings value refused by canonical validation",
                ),
            },
        )
    }

    /// Retrieve setting value by key. Deny-listed credential keys refuse:
    /// a row seeded by another door must not read back through this one.
    /// The hardware attestation token refuses likewise (see
    /// `validate_key`): it is on no deny list, but it is a cleartext
    /// credential the licence server minted.
    /// Typed money/tax keys get the same fail-closed read: a corrupt
    /// seeded row (negative `credit.max_limit`, garbage
    /// `currency.default`, unknown `tax.rounding_mode`) refuses through
    /// the canonical typed-value gate instead of presenting a value no
    /// write door would have admitted, and a valid non-canonical
    /// spelling reads canonicalised. Ordinary keys read verbatim.
    pub fn get(&self, key: &str) -> Result<Option<String>, SettingsError> {
        Self::validate_key(key)?;
        let rows = self.ns.own().query(
            "SELECT value FROM settings WHERE key = ?1",
            rusqlite::params![key],
            |row| row.get::<_, String>(0),
        )?;
        match rows.into_iter().next() {
            Some(value) if TYPED_KEYS.contains(&key) => {
                Ok(Some(Self::canonical_value(key, &value)?))
            }
            other => Ok(other),
        }
    }

    /// The key-family refusals of [`Self::set`], in their original
    /// order, extracted for RS-R1000 complexity: manager-owned,
    /// device-identity, token-revocation, audit-owned, sync-clock,
    /// feature-flag, updater-owned, and peer-named hazard keys.
    /// `None` admits the
    /// key to the canonical-value gate and the write.
    fn set_key_refusal(key: &str) -> Option<SettingsError> {
        // Manager-owned keys refuse on write, as on every generic
        // settings door on both shells: the rule and its wording are
        // platform-core's (`manager_owned_key_refusal`), asked here
        // rather than restated. Writing `local_api.enabled` behind
        // its manager is a fail-open intent, `lan_server.bind`
        // widens a listener with no PSK change, and the audit-sweep
        // marker row is what lets the immutable-audit trigger allow
        // deletes — none may land through this mirror. After
        // `validate_key`, so a manager-owned credential keeps the
        // credential refusal; reads are unaffected, matching the
        // bridge read door.
        if let Some(refusal) =
            platform_core::settings::Settings::manager_owned_key_refusal(key, None)
        {
            return Some(SettingsError::validation("key", refusal));
        }
        // Device-bound identity keys refuse on write too, asking
        // platform-core's `device_base` identity question rather
        // than restating the list: `sync_terminal_id` is the
        // cleartext half of the client-credentials pair,
        // `machine_id` a KDF factor, `hardware_fingerprint` the
        // trial/licence identity — writing any of them through this
        // unpermissioned mirror re-identities the install. The
        // scoped spelling is the same identity under a tenant
        // suffix, as with credentials in `validate_key`:
        // `device_base` is deliberately suffix-blind, and the
        // portable-package exclusion asks that same predicate, so
        // an admitted `machine_id:{tenant}` row would export this
        // install's KDF factor in a package the exact name can
        // never enter. Ask the same predicate about the base
        // before the first colon. The CLI settings door refuses
        // them as never writable; reads are unaffected, matching
        // the canonical `get_setting` surface where identifiers
        // are not credentials.
        let scoped_base = key.split_once(':').map(|(base, _scope)| base);
        if let Some(canonical) = device_base(key).or_else(|| scoped_base.and_then(device_base)) {
            return Some(SettingsError::validation(
                "key",
                format!(
                    "{key} is the device identity setting {canonical} — the settings mirror refuses to rewrite it"
                ),
            ));
        }
        // The token-revocation record refuses on write too: it is
        // application-owned security state no canonical predicate
        // names (see `TOKEN_REVOCATIONS_KEY`), and this door has no
        // permission check, so admitting it would let an
        // untrusted-equivalent caller clear every revocation with
        // one empty write. Folded like the audit-sweep marker, so a
        // case variant names the same record to the refusal even
        // though storage would keep it distinct; reads are
        // unaffected, as with device identity — jtis and terminal
        // ids are not credentials.
        if normalised_candidate(key) == TOKEN_REVOCATIONS_KEY {
            return Some(SettingsError::validation(
                "key",
                format!(
                    "{key} is the token-revocation record — the settings mirror refuses to rewrite it"
                ),
            ));
        }
        // Audit-owned security state refuses on write too, for the
        // token-revocation reason: no canonical predicate names the
        // chain anchor/head checkpoint or the rate-limiter
        // accounting (see `AUDIT_OWNED_KEYS`), and this door has no
        // permission check, so admitting them would let an
        // untrusted-equivalent caller re-anchor chain verification
        // or saturate the limiter. Folded like the revocation
        // record; reads are unaffected — hashes and counters are
        // not credentials.
        if AUDIT_OWNED_KEYS.contains(&normalised_candidate(key).as_str()) {
            return Some(SettingsError::validation(
                "key",
                format!(
                    "{key} is audit-owned security state — the settings mirror refuses to rewrite it"
                ),
            ));
        }
        // The persisted sync vector clock refuses on write too, for
        // the token-revocation reason: no canonical predicate names
        // it (see `SYNC_CLOCK_COUNTER_KEY`), and this door has no
        // permission check, so admitting it would let an
        // untrusted-equivalent caller rewind the counter the daemon
        // seeds push stamping from — every later push classified
        // stale, conflict detection silently stopped — or plant
        // garbage that degrades the terminal to unstamped pushes.
        // Folded like the revocation record; reads are unaffected,
        // a counter is not a credential.
        if normalised_candidate(key) == SYNC_CLOCK_COUNTER_KEY {
            return Some(SettingsError::validation(
                "key",
                format!(
                    "{key} is the persisted sync clock counter — the settings mirror refuses to rewrite it"
                ),
            ));
        }
        // Feature-flag rows refuse on write too: `feature.<name>`
        // rows are the persisted feature registry, loaded verbatim
        // at startup with no dependency validation, and the
        // dedicated feature doors are where toggles are gated
        // (`settings:edit`), safety-checked on disable (orphaned
        // KDS tickets, unreconciled shifts), dependency-cascaded
        // on enable, and tied to kernel module lifecycle. No
        // canonical predicate the mirror asks names the family,
        // and this door has no permission check, so admitting it
        // would let an untrusted-equivalent caller disable
        // tax-engine/card-payment/inventory mid-shift or enable
        // a feature without its dependencies. The prefix literal
        // is carried here — the registry spells rows
        // `format!("feature.{}")` with no exported prefix
        // constant — folded like the revocation record; reads
        // are unaffected, flags are not credentials.
        if normalised_candidate(key).starts_with("feature.") {
            return Some(SettingsError::validation(
                "key",
                format!("{key} is a feature-flag row — the settings mirror refuses to toggle it"),
            ));
        }
        // Updater-owned rows refuse on write too: `updater.*` is
        // application-owned machinery state no canonical predicate
        // names. `updater.verified_apk` holds the file-name and
        // sha256 pair the tablet updater records only on a
        // verified download and re-checks before install
        // (`require_verified_apk` in the mobile updater), so
        // admitting it would let an untrusted-equivalent caller
        // vouch for an APK that never verified against a manifest
        // (or clear the vouch and strand a verified download);
        // `updater.previous_version` and
        // `updater.last_backup_path` are the rollback-marker pair
        // naming the recovery point, and falsifying either makes
        // the banner name a recovery point that is not one. The
        // constants live in the mobile shell, which this module
        // does not depend on, so the prefix literal is carried
        // here — folded like the feature-flag family; reads are
        // unaffected, paths and digests are not credentials.
        if normalised_candidate(key).starts_with("updater.") {
            return Some(SettingsError::validation(
                "key",
                format!("{key} is updater-owned state — the settings mirror refuses to rewrite it"),
            ));
        }
        // Peer-named hazard keys refuse on write too, asking
        // platform-core's `is_peer_named_hazard_key` rather than
        // restating its lists: `sync_server_url` is where the sync
        // bearer credential is sent, `pg_sync.*` repoints the
        // transport, `report_schedule`/`cloud_export_config`
        // redirect report email and cloud export, and the
        // `device.`/`crl.`/`machine.`/`hardware.` families carry
        // revocation and attestation state. With no permission
        // check and no ingest policy, this mirror's caller is
        // untrusted-equivalent, so it gets the RemoteSync answer.
        // The scoped spelling is the same destination under a tenant
        // suffix, as with credentials and device identity above:
        // the predicate is deliberately suffix-blind, so its
        // exact-name singletons (`sync_server_url:{tenant}`,
        // `report_schedule:{tenant}`) slipped past while the prefix
        // families already refused -- and the destination-bearing
        // export predicate matches exact names only, so an admitted
        // scoped row would export where the exact name cannot. Ask
        // the same predicate about the base before the first colon.
        // The typed keys are exempt, exact spelling only: the
        // `credit.` hazard prefix exists for the peer lane, and the
        // canonical typed-value gate below already governs
        // `credit.max_limit` and `credit.reminder_interval` on this
        // door; a scoped credit name is not that door.
        let peer_hazard =
            is_peer_named_hazard_key(key) || scoped_base.is_some_and(is_peer_named_hazard_key);
        if peer_hazard && !TYPED_KEYS.contains(&key) {
            return Some(SettingsError::validation(
                "key",
                format!(
                    "{key} names a sync/report destination or security state — the settings mirror refuses to plant it"
                ),
            ));
        }
        None
    }

    /// Insert or update a setting value by key.
    ///
    /// # Known hazard — this write path is only PARTLY guarded
    ///
    /// Deny-listed credential keys refuse before the UPSERT runs, asking
    /// platform-core's `is_secret_setting_key` through the kasirmu-core
    /// re-export (near-miss spellings fold onto the list; the funnel's
    /// exact-spelling `smtp_config` exception is deliberately not
    /// replicated, so this door is stricter there). That closes the
    /// cleartext-credential arm of MSL-5. The canonical typed-value
    /// and bounds gate is asked too (`Settings::validated_value`
    /// through kasirmu-core, the same question the tracked funnel and
    /// the sync receiving door ask), and the canonicalised value it
    /// returns is what lands — a planted `currency.default`,
    /// negative `credit.max_limit`, unknown `tax.rounding_mode`, or
    /// out-of-bounds key/value refuses here exactly as there. The
    /// table-capacity question is asked too, inside the write
    /// transaction exactly as the tracked funnel asks it
    /// (`Settings::settings_capacity_refusal`): a table at its key,
    /// namespace, or total-bytes cap refuses growth here, while
    /// overwriting an existing row still lands. Manager-owned keys
    /// (`local_api.*`, `lan_server.*`, `lan_client.*`, the
    /// audit-sweep marker) refuse on write too, asking platform-core's
    /// `manager_owned_key_refusal` exactly as the generic doors on
    /// both shells do. Device-bound identity keys
    /// (`sync_terminal_id`, `machine_id`, `hardware_fingerprint`)
    /// refuse on write too, asking platform-core's `device_base`,
    /// scoped spellings included (`machine_id:{tenant}` is the same
    /// identity under a suffix the identity predicate is blind to,
    /// and the portable-package exclusion asks that same predicate,
    /// so an admitted scoped row would export where the exact name
    /// cannot): with no permission check here, this door must not
    /// re-identity the install. Peer-named hazard keys
    /// (`sync_server_url`, `pg_sync.*`, report/cloud-export
    /// destinations, revocation/attestation families) refuse as
    /// well, asking `is_peer_named_hazard_key` — the caller is
    /// untrusted-equivalent until a permission check is wired;
    /// the typed credit keys stay writable under the typed gate. The
    /// API token-revocation record (`auth.token_revocations`) refuses
    /// as well: no canonical predicate names it, and one empty write
    /// through this unpermissioned door would un-revoke every token.
    /// Audit-owned security state (`audit.chain.anchor`,
    /// `audit.chain.head.v1`, `audit.rate_limit.*`) refuses likewise:
    /// no canonical predicate names it, and one write could re-anchor
    /// chain verification or saturate the audit rate limiter.
    /// The persisted sync vector clock (`sync.clock.counter`)
    /// refuses as well: the daemon seeds its push stamping from it,
    /// and a rewound counter makes the server classify every push
    /// from this terminal as stale. Feature-flag rows
    /// (`feature.<kebab-name>`) refuse as well:
    /// the dedicated feature doors gate toggles behind
    /// `settings:edit`, run disable safety guards, cascade
    /// dependencies, and drive kernel module lifecycle, and the
    /// stored registry loads verbatim at startup — this door does
    /// none of that, so it must not toggle a feature either.
    /// Updater-owned rows (`updater.*`) refuse as well:
    /// `updater.verified_apk` is the name+digest vouch the tablet
    /// updater re-checks before handing an APK to the installer,
    /// and `updater.previous_version` /
    /// `updater.last_backup_path` are the rollback markers naming
    /// the recovery point — a write here could vouch for an APK
    /// that never verified against a manifest or falsify that
    /// recovery point. The synthetic
    /// terminal id names this door for the validation
    /// question only; it stamps no delta (see below). The row itself
    /// carries the canonical local-write origin stamp — the write
    /// instant and the trimmed `sync_terminal_id` — trimmed as the
    /// canonical identity reader trims (Unicode whitespace), and a
    /// stored identity no reader can read (non-text, or TEXT-typed
    /// invalid UTF-8) or no canonical write could have stored
    /// (longer than the typed/bounds gate admits as a value) names
    /// no terminal and stamps unpaired, never its corrupt bytes —
    /// the capacity question counts key and value only, so copying
    /// an oversized identity into every stamp would amplify the
    /// table past the total-bytes cap it just approved — so
    /// a remote write older than this edit cannot overwrite it on
    /// arrival, and an overwrite never keeps the previous writer's
    /// origin identity.
    ///
    /// What is still NOT asked:
    ///
    /// - **no permission check** — `settings:edit`, the permission this
    ///   module's own `manifest.json` declares, is never consulted here;
    /// - **no ingest policy** — `IngestPolicy` is never consulted, so nothing
    ///   separates a trusted-local write from one that must not egress;
    /// - **no `terminal_id`**, so nothing reaches the DB-08 delta ledger
    ///   (`setting_updated`) and the write stays invisible to version tracking.
    ///
    /// The policy-aware funnel is
    /// `platform_core::settings::Settings::set_tracked`, which records the
    /// delta row inside the caller's transaction. When this mirror is
    /// wired in, writes go through that funnel for those arms.
    ///
    /// # State as measured, so the next reader need not guess
    ///
    /// This door has ZERO production callers (tree-wide grep for
    /// `SettingsRepository` / `SettingsService` outside this crate returns
    /// only a doc comment). The credential refusal is pinned by
    /// `set_refuses_every_deny_listed_credential_key` and
    /// `get_refuses_deny_listed_credential_key_even_if_row_exists` in
    /// `repository_tests.rs`, walking the authoritative deny list.
    ///
    /// The write opens an explicit `BEGIN IMMEDIATE` transaction
    /// (AGENTS.md section 3: every SQLite write sits inside one),
    /// pinned by a source pin in `repository_tests.rs` because a
    /// single-statement UPSERT is atomic in autocommit too and no
    /// runtime assertion can tell them apart. IMMEDIATE, not deferred,
    /// for the tracked funnel's reason: the capacity scan reads before
    /// the write, and a deferred read-to-write upgrade fails
    /// busy-snapshot under a concurrent writer instead of serialising
    /// (pinned behaviourally by
    /// `set_holds_the_write_lock_before_its_capacity_scan`).
    pub fn set(&self, key: &str, value: &str) -> Result<(), SettingsError> {
        Self::validate_key(key)?;
        if let Some(refusal) = Self::set_key_refusal(key) {
            return Err(refusal);
        }
        let value = Self::canonical_value(key, value)?;
        // The write handle is rebuilt over the transaction because `Namespace`
        // borrows the connection it was built from, and the transaction is that
        // connection here. The capability set is this module's own manifest,
        // which names only read:settings / write:settings, so the rebuild
        // grants nothing this repository did not already hold.
        // IMMEDIATE: the capacity scan below reads before the write,
        // and a deferred read-to-write upgrade deadlocks/fails
        // busy-snapshot under concurrent writers — the same reason
        // `Settings::set_tracked` begins immediate.
        let tx = rusqlite::Transaction::new_unchecked(
            self.ns.conn(),
            rusqlite::TransactionBehavior::Immediate,
        )?;
        // Capacity is asked inside the transaction, on the canonical
        // value, exactly as `set_tracked_in_tx` asks it, and a
        // refusal drops the transaction with nothing written. A scan
        // failure is a storage failure and surfaces as one, never as a
        // validation refusal.
        match platform_core::settings::Settings::settings_capacity_refusal(&tx, key, &value) {
            Ok(Some(message)) => {
                return Err(SettingsError::validation("value", message));
            }
            Ok(None) => {}
            Err(platform_core::PlatformError::Db(err)) => return Err(SettingsError::Db(err)),
            Err(platform_core::PlatformError::Validation { field, message }) => {
                return Err(SettingsError::validation(field, message));
            }
            Err(_) => {
                return Err(SettingsError::validation(
                    "value",
                    "settings capacity check refused the write",
                ));
            }
        }
        let ns = NamespacedStore::new(
            Store::new(&tx),
            OWNER,
            Grants::from_manifest_json(OWNER, MANIFEST),
        );
        // The origin identity is resolved here, inside the write
        // transaction, not by SQL TRIM: the canonical identity
        // reader trims Unicode whitespace, so an ASCII-charset TRIM
        // stamped a padded pseudo-terminal for an identity padded
        // with em spaces, and a TEXT-typed row carrying invalid
        // UTF-8 bytes passed the typeof guard and stamped corrupt
        // bytes. Only a text row whose bytes are valid UTF-8 names
        // a terminal, trimmed exactly as the reader trims; anything
        // else stamps unpaired. The bytes are read as a BLOB so a
        // corrupt row is data to classify, not a decode error.
        let identity_rows = ns.own().query(
            "SELECT typeof(value), CAST(value AS BLOB) FROM settings \
             WHERE key = 'sync_terminal_id'",
            rusqlite::params![],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?)),
        )?;
        let origin_terminal_id = match identity_rows.into_iter().next() {
            Some((kind, bytes)) if kind == "text" => std::str::from_utf8(&bytes)
                .map(|id| id.trim().to_owned())
                .ok()
                // An identity longer than the canonical gate admits
                // as a value is corrupt seeded data: stamping it
                // would copy it into every row this door writes,
                // amplifying the table past the total-bytes cap
                // the capacity question just approved (it counts
                // key and value, never the stamp). It names no
                // terminal for stamping, exactly like a non-text
                // identity. The bound is the gate's own, asked
                // through `canonical_value`, not a second cap.
                .filter(|id| Self::canonical_value("sync_terminal_id", id).is_ok())
                .unwrap_or_default(),
            _ => String::new(),
        };
        // The stamp is taken here, with the write lock held, never
        // before BEGIN IMMEDIATE: on a busy_timeout connection the
        // BEGIN can wait behind a rival writer, and a stamp taken
        // before that wait ages while the write queues — a remote
        // edit stamped during the wait would then win
        // last-writer-wins over this later local edit. The
        // canonical funnel stamps with SQL 'now' inside its
        // transaction for the same reason.
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = match ns.own().execute(
            "INSERT INTO settings (key, value, updated_at, origin_created_at, origin_terminal_id)
             VALUES (?1, ?2, ?3, ?3, ?4)
             ON CONFLICT(key) DO UPDATE SET value = ?2, updated_at = ?3,
                                            origin_created_at = ?3,
                                            origin_terminal_id = excluded.origin_terminal_id",
            rusqlite::params![key, value, now, origin_terminal_id],
        ) {
            Ok(rows) => rows,
            // A pre-origin-stamp table shape (unmigrated fixture
            // database) has no stamp columns; degrade to the
            // unstamped write there, exactly as the canonical
            // `Settings::set` does. A migrated database never takes
            // this arm, and any other failure still surfaces.
            Err(NamespaceError::Db(message))
                if message.contains("no column") || message.contains("no such column") =>
            {
                ns.own().execute(
                    "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT(key) DO UPDATE SET value = ?2, updated_at = ?3",
                    rusqlite::params![key, value, now],
                )?
            }
            Err(err) => return Err(err.into()),
        };
        // Unreachable by construction for this statement: an UPSERT always
        // accounts for its one row, even when the value and the timestamp are
        // both unchanged (measured with SELECT changes() in all four cases).
        // Kept so a future edit to the statement cannot silently write zero
        // rows and still report success.
        if rows == 0 {
            tx.rollback()?;
            return Err(SettingsError::validation(
                "key",
                "the settings write matched no row",
            ));
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
