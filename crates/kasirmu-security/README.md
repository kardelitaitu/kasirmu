<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major) · Re-audit of the crate README; the 2026-07-22/2026-08-31/2026-09-12 bodies are merged at the bottom as original evidence. MAJOR: the §Public API table listed SIX modules while the crate declares NINE pub mods (src/lib.rs:71-86). Added `install_key` — the per-install at-rest key resolution seam (`resolve_install_key`, the generate-once `InstallKeySource`/`InstallKeyResolution` verdicts, and the `begin_/resume_/retire_` rotation trio) — and `keychain_status`, the backend-independent status-code predicate, both of which are substantive public surfaces rather than internals. The row count matters here more than usual because the file's own subject is 'do not read two secret mechanisms as one story', and a reader counting the modules would not have found the one that actually resolves the key. (test_helpers is also a pub mod and is deliberately NOT tabulated: it is a test-only surface, not part of the crate's API.) Also corrected the prose that said only the three platform modules are gate-controlled: install_key and keychain_status are compile-gated on nothing, which is the whole reason keychain_status was split out — its docstring records that the predicate was previously untestable off macOS, 'which is how SEC-1 shipped'. VERIFIED AND LEFT ALONE: the headline and its two scope paragraphs (they are mirrored from the crate module doc by an earlier repair, and that mirroring is still true); the Keyring trait / default_keyring / RotationInfo locations; the angle-bracketed placeholder in the example (an earlier repair replaced a live-key-shaped string); `#![deny(unsafe_code)]` with FFI confined to the platform modules. NOT re-measured: the live keychain round-trip on each OS, and the rotation trio's runtime behaviour. · Superseded stamp bodies follow as plain quoted text:

Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings, code matches doc) · verified against crates/kasirmu-security/src: all 6 modules present (error.rs, mask.rs, tls.rs, linux.rs, macos.rs, windows.rs); Keyring trait at lib.rs:78; default_keyring() at lib.rs:139 returns platform-native or InMemoryKeyring (lib.rs:166); #![deny(unsafe_code)] at lib.rs:24 (windows.rs uses #![allow(unsafe_code)] for FFI, documented with SAFETY comments) · doc's "scaffold" label at docs/ARCHITECTURE.md:79 is itself stale (this crate is fully implemented) · RE-AUDITED 2026-08-31 by docs-auditor: all 6 modules + Keyring/default_keyring/InMemoryKeyring/deny(unsafe_code) re-confirmed against current HEAD; three post-08-29 commits are additive, not contradicting — b6692a92 mask_token (bearer-credential masking, covered by the "sensitive-data masking" row), fe655711 SEC-4 staged rotate_key + SEC-6 entropy scrubbing (rotate_key is an extra trait method beyond the illustrative set/get/delete example), 
20dc2054 clippy lint repairs · REPAIRED 12-09-26 by DSH: the opening headline asserted at-rest encryption, which 7b3a7291c had already corrected away in the module doc; the headline and the two scope paragraphs now mirror that doc rather than restating it in new words, the keyring example value was a live-key-shaped string (a payment-provider secret prefix followed by hex-ish text) that a secret scanner would match, and is now an angle-bracketed non-value, and crates/kasirmu-security/Cargo.toml carries the same description field corrected the same way -->

# kasirmu-security

TLS configuration, PAN masking, and OS credential-store helpers for kasir.mu.

> This headline, and the two paragraphs below, are mirrored from the crate module
> doc in `src/lib.rs` rather than written fresh, so the README and the doc cannot
> drift the next time somebody edits one of them. That drift is the reason this
> file used to open with a claim about encryption.

`kasirmu-security` owns TLS configuration (`tls`), sensitive-data masking including the
masked-PAN display the cashier flow renders (`mask`), and platform keychain
storage behind the `Keyring` trait (with `Keyring::rotate_key` staging the SEC-4
rotation). It is **not** the crate that encrypts stored values: at-rest encryption
of settings and profile credentials is the `encrypt_*` / `decrypt_*` surface in the
`kasirmu-crypto` crate, applied by the typed accessors in
`platform/core/src/settings/typed.rs`.

Those are two different mechanisms and must not be read as one story about
"secrets": a keychain entry is an OS credential store addressed by name, while the
settings columns are encoded by `kasirmu-crypto` under a derived key. They are not
wired to each other — the entry this crate rotates is read back only to report
rotation status (three functions in `crates/kasirmu-bridge/src/security.rs`), and it is
NOT the key that any settings or PII ciphertext is derived from.

## Public API

| Module | What |
|--------|------|
| `error` | `SecurityError` (thiserror) |
| `mask` | PAN / sensitive-data masking, incl. `sanitize_log_text` log redaction |
| `tls` | TLS configuration helpers |
| `install_key` | Per-install at-rest key **resolution** — `resolve_install_key`, the generate-once `InstallKeySource`/`InstallKeyResolution` verdicts, and the `begin_/resume_/retire_` rotation trio. This is the seam that hands 32 raw bytes to `kasirmu_crypto::set_install_key`; the two crates are deliberate siblings and neither depends on the other |
| `keychain_status` | Backend-independent keychain status-code classification — `status_means_item_not_found` and the `errSec*` constants. Deliberately NOT `cfg`-gated, so the predicate is testable on every host rather than only macOS |
| `machine_id` | Machine identity anchors — `generate_machine_id` (15-char) and `generate_hardware_fingerprint` (`hw_<64hex>`) hash the same OS anchor (wmic UUID / registry MachineGuid / `/etc/machine-id` / dbus fallback); empty, all-zero/all-F placeholder, and literal `uninitialized` machine-id contents refuse and fall through, so uninitialised images never share an anchor — a host with no queryable anchor uses a per-process random fallback |
| `linux` | `LibSecretKeyring` — Linux Secret Service (libsecret/DBus) |
| `macos` | `MacOsKeychain` — macOS Keychain (Security framework) |
| `windows` | `WindowsCredentialManager` — Windows Credential Manager |
| `test_helpers` | Test-only helpers (not part of the production surface) |

`sanitize_log_text` redacts over the whole text, not line by line: quoted `Bearer "…"` / `Bearer '…'` credentials redact inside their quotes, and a JSON secret (`pin`/`password`/`session_token`/`sessiontoken`) whose value wraps onto the next line still redacts. A Bearer credential does not cross a newline, and a JSON value containing a literal newline is unterminated and left alone so it cannot shield secrets on later lines. CRLF folds to LF and a final newline is added when missing; empty input stays empty. The whole-quoted JSON credential key set is `pin`, `password`, `passphrase`, `session_token`, `api_key`, `access_token`, `refresh_token`, `client_secret`, `private_key`, `authorization`, `secret`, `token`, `psk`, `otp`, `cookie`, `cvv` (snake_case and camelCase spellings); lookalike metadata such as `token_type`/`api_key_id` passes through.

The `Keyring` trait, `default_keyring()` and `RotationInfo` live in the crate root
(`src/lib.rs`); the three platform modules are compile-gated per target OS, and
`InMemoryKeyring` is the development fallback. `install_key` and `keychain_status` are
compile-gated on nothing — the at-rest-key resolution and the status predicate are
exercised on every host, which is the reason `keychain_status` was split out.

### Keyring trait

OS-level credential store abstraction:

```rust
use kasirmu_security::Keyring;

let keyring = kasirmu_security::default_keyring()?;
keyring.set_secret("api-key", "<example-value-not-a-real-key>")?;
let secret = keyring.get_secret("api-key")?;
keyring.delete_secret("api-key")?;
```

`default_keyring()` returns the platform-native keyring. CI/dev fallback is `InMemoryKeyring` (not secure).

`set_secret` refuses a blank value on every backend: an empty or whitespace-only value is an error, stores nothing, and never clobbers an existing secret — blank is unconfigured, and a present-but-blank entry would read back as a configured credential. Clearing an entry is `delete_secret`'s job, never a blank write; a padded real secret is stored verbatim. Key rotation treats a blank current value as a legacy unconfigured entry and does not archive it, so rotation stays the repair path for such an entry. The read side matches: `get_secret` returns `None` for a present-but-blank legacy entry on every backend, never `Some(blank)`, so presence-keyed readers mint or regenerate instead of signing with empty key material; a padded real secret passes through verbatim. A blank `-created-at` companion likewise reads as absent (`key_created_at` returns `None`), matching the trait default's route through `get_secret`. `InMemoryKeyring`'s `Debug` is hand-written and renders its secret map as `<redacted>` without taking the lock, so formatting the fallback keyring can never print stored values. On Linux, a matching item in a locked Secret Service collection is present-but-unreadable, never absent: get/set/delete refuse `KeyUnavailable` until the operator unlocks the keyring, mutating nothing — a locked install key is never read as missing and re-minted over. Duplicate unlocked Linux items are read in full and compared: identical duplicates read normally, but differing duplicates (a blank beside a real value included) refuse `KeyUnavailable` naming neither value and mutating nothing, so `set_secret`/`delete_secret` remain the heal path that collapses the entry to one item. A stored install key that decodes to all zero bytes is likewise refused as publicly known key material — on the current slot, the parked previous slot, and as a rotation's outgoing key — never loaded and never regenerated over; a near-zero key is a real key and loads. `begin_install_key_rotation` itself refuses a non-durable keyring with `KeyUnavailable` before any read or write, so no caller can rotate into a volatile store by omitting its own durability check; the CLI `rekey` refusal is now defence in depth, not the only guard.

## Conventions

- `#![deny(unsafe_code)]` — platform modules may use FFI with `// SAFETY:`.

> last audited 11-10-26 by docs-auditor
