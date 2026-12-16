# kasirmu-crypto

AES-256-GCM helpers for encrypting sensitive values at rest.

- **Package:** `kasirmu-crypto` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Depends on:** nothing in the workspace (lowest leaf)

## Purpose

Encrypt and decrypt small secrets — settings values, connection strings, rows
that must not sit in plaintext. The ciphertext format is
`base64(nonce || ciphertext || tag)`: a random 12-byte nonce, the encrypted
plaintext, and the 16-byte GCM tag.

Key derivation is the interesting part, because old rows must still decrypt after
a key scheme changes.

## Public surface

| Item | What it does |
|---|---|
| `encrypt` / `decrypt` | The pair every caller uses. `decrypt` tries each candidate derivation in turn. |
| `install_key` / `set_install_key` | Install a per-install key into this process (C1 slice S2b-1). |
| `install_key_derivation_active` / `master_key_derivation_active` | Report which derivation writes currently use. |
| `CryptoError` | `#[non_exhaustive]` error type. |

## Invariants

- **Reads are branch-tolerant; writes use exactly one derivation.** `decrypt`
  accepts whichever candidate key authenticates the row: the legacy family
  derivation, the master-key HMAC derivation, or an installed per-install key.
  `encrypt` selects by `portable_key`: install key, else master key, else legacy.
- **With no key installed, behaviour is byte-identical to the pre-S2b-1
  behaviour.** This seam alone changes nothing at runtime.
- **The master key is `KASIRMU_MASTER_KEY`** (64 hex characters). `OZ_MASTER_KEY`
  is read as the legacy alias (AGENTS.md §4).
- **Portable derivation is obfuscation, not confidentiality.** It is documented
  as such in the source; the master key is opt-in.
- `#![deny(unsafe_code)]` at the crate root.

## How to test

```bash
cargo test -p kasirmu-crypto
cargo test -p kasirmu-crypto --test at_rest_key_lifecycle
```

## Related

- [`crates/kasirmu-security/README.md`](../kasirmu-security/README.md) — TLS, PAN masking and credential stores. At-rest encryption lives here, not there.
- `docs/decisions/2026-09-11-adr51-sealed-settings-ingest-policy.md` — the settings ingest rule this crate serves.
