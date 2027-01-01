# kasirmu-crypto

AES-256-GCM helpers for encrypting sensitive values at rest.

- **Package:** `kasirmu-crypto` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Depends on:** nothing in the workspace (lowest leaf)

## Purpose

Encrypt and decrypt small secrets — settings values, connection strings, rows
that must not sit in plaintext. The ciphertext format is envelope v2
(G5.1): `kasirmu.v2.<key-id>.base64url(nonce || ciphertext || tag)` — a
random 12-byte nonce, the encrypted plaintext, the 16-byte GCM tag, and a
16-hex-char key-id naming the derivation that wrote the row (header bound
as AEAD additional data). Readers also accept the pre-v2 bare form;
unknown `kasirmu.v<N>.` versions are refused, never passed through.
Corrupted envelope headers refuse too: a value keeping the 16-hex
key-id and payload shape behind a corrupted brand/version segment
(`kasirmu.vx.…`, merged or extra separators) classifies `Malformed`
and fails closed — never demoted to legacy plaintext, never sealed
over by a rotation sweep. The merged form (brand/version separator
itself gone) is judged by the same bar as the window form: a `v`
tail of at most four characters behind a stem of at least three,
digits or not (`…v`, `…vx`, `…v2x`, `…v100`); past that bar
(`…v1000`, or a stem under three) the same shape stays a legacy
lookalike and passes through. The version segment is judged by exact spelling, not numeric value:
zero-padded forms (`kasirmu.v02.…`, `v002`) classify `Malformed`,
never `V2` — the header is AEAD additional data, so a respelled row
can never open and must not survey as converted. Zero-padded unknown
versions (`v03`) still survey as unknown version 3. Only values with
no envelope shape pass through.

Key derivation is the interesting part, because old rows must still decrypt after
a key scheme changes.

## Public surface

| Item | What it does |
|---|---|
| `encrypt` / `decrypt` | The pair every caller uses. `decrypt` tries each candidate derivation in turn. |
| `install_key` / `set_install_key` | Install a per-install key into this process (C1 slice S2b-1). |
| `survey_envelope` / `has_ciphertext_shape` | Classify a stored value (v1 / v2+key-id / unknown / malformed / legacy) without decrypting; the public shape discriminator reader gates delegate to. |
| `rewrap_resumable` / `is_current_envelope` / `current_key_id` | Resumable, idempotent rewrap sweep: already-current rows are recognised and skipped. |
| `install_key_derivation_active` / `master_key_derivation_active` | Report which derivation writes currently use. |
| `CryptoError` | `#[non_exhaustive]` error type. |

## Invariants

- **Reads are branch-tolerant; writes use exactly one derivation.** `decrypt`
  accepts whichever candidate key authenticates the row: the legacy family
  derivation, the master-key HMAC derivation, or an installed per-install key.
  `encrypt` selects by `portable_key_checked`: install key, else master key, else legacy — and refuses a malformed or all-zero master key outright (even with an install key present), and refuses the legacy derivation when confidential writes are required. `portable_key` is the tolerant read-side selector, now `#[cfg(test)]`-only; no writer or current-writer predicate may use it.
- **Envelope v2 writes, v1+v2 reads.** New rows are surveyable by
  version + key-id; pre-v2 rows keep decrypting. Downgrading to a
  pre-v2 binary after v2 rows exist fails closed on those rows.
- **The master key is `KASIRMU_MASTER_KEY`** (64 hex characters). `OZ_MASTER_KEY`
  is read as the legacy alias (AGENTS.md §4).
- **All-zero key material is refused as publicly known.** `KASIRMU_MASTER_KEY`
  (or the `OZ_MASTER_KEY` alias) set to 64 zeros is
  `MasterKeyError::KnownZero`: sealing refuses, even when an install key is
  present, but reads keep the zero key as a candidate so rows already sealed
  under it stay readable for migration. `set_install_key([0u8; 32])` and
  `set_previous_install_key([0u8; 32])` return `false` and install nothing —
  the previous-key slot does not keep zero as a read candidate either. Any
  key with a non-zero byte is unaffected.
- **Current-writer predicates refuse when the writer refuses.** `is_current_license_api_key_seal`, `opens_under_current_key_only` and `is_current_envelope` answer `false` for every row, and `current_key_id` returns empty, whenever the checked writer would refuse (malformed/all-zero master, or confidential writes required with only the legacy derivation available) — a sweep can no longer report a clean no-op over publicly known material. `master_key_derivation_active` is `true` only for a valid master key (all-zero and malformed report `false`, undistinguished). `rewrap_license_api_key` resolves the checked key before its empty/already-current shortcuts, so a refusing sweep errors instead of succeeding silently.
- **Portable derivation is obfuscation, not confidentiality.** It is documented
  as such in the source; the master key is opt-in.
- `#![deny(unsafe_code)]` at the crate root.

- **A blank stored credential is cleared, never sealed over.** `rewrap_license_api_key` no-ops (`Ok(None)`) on empty or whitespace-only values, and no at-rest family accepts a blank value as legacy plaintext, so a rotation sweep reports it unreadable instead of resurrecting it as a non-empty envelope; a padded real value still migrates byte-for-byte.

## How to test

```bash
cargo test -p kasirmu-crypto
cargo test -p kasirmu-crypto --test at_rest_key_lifecycle
```

## Related

- [`crates/kasirmu-security/README.md`](../kasirmu-security/README.md) — TLS, PAN masking and credential stores. At-rest encryption lives here, not there.
- `docs/decisions/2026-09-11-adr51-sealed-settings-ingest-policy.md` — the settings ingest rule this crate serves.
