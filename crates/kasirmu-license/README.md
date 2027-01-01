# kasirmu-license

Licence verification and activation client: RSA-2048 signature checks over
signed subscriptions and the CRL, the HTTP client for
activate/renew/status/pause/resume/ping, server-origin resolution
(ADR #55), origin attestation, the service-health vocabulary, and the desktop device-link / pairing / email sign-in client (`desktop_link`, extracted from core 2026-12-30; core re-exports it so `kasirmu_core::desktop_link` paths are unchanged).

- **Package:** `kasirmu-license` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Depends on:** `foundation` in the workspace; `kasirmu-core` re-exports
  it as `license_verification` / `server_origin` / `service_health` /
  `attestation` / `desktop_link` so call sites are unchanged.

## Purpose

Extracted from `kasirmu-core` on 2026-12-25 under core-ceiling policy E
(the licence cluster was the named non-db extraction). Pure + HTTP code
lives here; the SQLite cache/store functions
(`store_subscription`, `apply_license_verdict_to_cache`,
`apply_crl_to_cache`, `is_revoked_in_cached_crl`) stay in core's
`license_cache` module this slice.

## Public surface

| Item | What it does |
|---|---|
| `activate_license` / `renew_license` / `check_license_status` | Signed-subscription lifecycle calls; every response signature-verified before trust. |
| `pause_subscription` / `resume_subscription` / `ping_license_server` | Lifecycle + unauthenticated health probe. |
| `verify_license_signature` / `verify_crl_signature(_with_pem)` / `fetch_license_crl` | RSA PKCS1v15/SHA-256 verification against the embedded `oz-license.key.pub`. |
| `server_origin` | The one compiled definition of the unified deployment origin + precedence resolver. |
| `attestation` | Prove an origin is really kasir.mu before credentials are sent. The process pin (`cache_origin`, `attestation.rs:304`) accepts only a compiled ladder origin under its own tier (`source_for`, `attestation.rs:192`): a non-compiled URL, a compiled URL labelled with the other tier, or an `EnvOverride` pair is refused without consuming the slot, so a stray first writer cannot redirect licence/sync credentials to a host that never attested; the first valid writer wins for the process. |
| `service_health` | Shared health-state vocabulary and license-server classifier (`classify_license_health`, `service_health.rs:355`): `Operational` only when every signal agrees — a 2xx status, a body reporting `ok`, and no broken subsystems. An `ok` body on a non-2xx (wrong service or intercepting proxy) is `Degraded` with cause `HTTP {status}`, never connected and never `Unavailable`; broken subsystems and a non-`ok` reported status take precedence as the named cause. |
| `local_payload_verdict` | Fail-closed licence verdict: non-active/unknown status or malformed expiry/grace dates are inactive; grace bounded by the earlier of expiry plus tier grace days and the signed `grace_until` (a locally recomputed tier window never grants past the server's signed bound, and a longer signed grace never extends the tier window); a parseable `starts_at` or `issued_at` more than 300 s in the future is not yet valid (inactive, never debug-forgiven), while an empty/unparseable `starts_at`/`issued_at` carries no such bound. An unrepresentable grace window (extreme `grace_days`, or expiry plus window overflowing the calendar) fails closed to the expiry instant itself — no grace, no panic; before expiry the paid window still governs. |
| `crl_cache_decision` / `merge_crl_payloads` | CRL cache rule: same-instant lists union; future-dated (>300 s skew) or unparseable lists are enforced as the union but never stored as the freshness floor; a cached floor that is itself future-dated or unparseable neither starves a genuine list nor drops its revocations — the union is stored under the incoming instant; older replay enforces the cache. Legacy cleartext entries revoke and dedupe by the SHA-256 digest derived from `key` when `key_hash` is empty or omitted entirely — distinct legacy keys never collapse onto the empty string, and an omitted field never refuses the whole signed payload. |
| `desktop_link` | Device-link client (ADR #54 §2.5/§2.6, ADR #56 pairing): PKCE/state generation, Google consent start/consume, emailed link codes, tablet pairing start/poll, and email OTP/password sign-in against the licence server. Refusals a merchant can act on map to `LicenseError::Validation` naming the field; outages stay `Internal` — as do contradictory successes: a 2xx emailed-code consume body reporting `verified: false` refuses `Internal` (`desktop_link.rs:427`), and a consume success on either door (loopback or emailed code) naming no account — blank `tenant_id` or `email` — refuses `Internal` (`refuse_unnamed_account`, `desktop_link.rs:446`), both before any terminal credential the body carries is stored, since the code may already be spent and blaming the typed code would mislead. A sign-in success carrying no session — empty or whitespace-only token on the emailed-code and password doors alike — likewise refuses `Internal` (`parse_web_session`, `desktop_link.rs:687`) rather than completing the account step with no session behind it. `Pkce` `Debug` redacts the verifier (the secret half); the public challenge stays. The Google consent URL a link start answers with is bound to this attempt before the opener ever sees it (`consent_url_binds_attempt`, `desktop_link.rs:282`): exactly `https://accounts.google.com/o/oauth2/v2/auth` with no credentials, non-default port, or fragment, whitespace/control/backslash shapes refused outright, and exactly the producer's eight query parameters, each once — this attempt's `state`, the S256 `code_challenge` of its verifier, `response_type=code`, identity-only `scope=openid email profile`, `prompt=select_account`, a non-blank `client_id`, and a `redirect_uri` that is an https URL (no credentials, query, or fragment) on the `/api/v1/desktop/link/google/callback` path. Anything else — lookalike host, userinfo confusion, fragment smuggling, another flow's state/challenge, a widened scope or extra parameter such as `access_type=offline`, a duplicated parameter — refuses `Internal` without echoing the URL, since the shell opener alone would accept any public https host and a genuine Google URL for another attempt would bind the merchant's consent to that flow. |
| `LicenseError` | `#[non_exhaustive]`; Display wire-identical to the former `CoreError` variants, including the `Validation { field, message }` arm device-link refusals use, converted back to `CoreError::Validation` by core. |

## Invariants

- Every licence-server request starts from the one hardened client builder: no environment/system proxy and no redirect following, so credentials and licence-key bodies reach only the resolved origin. A 3xx answer is a refusal, and a builder failure is an error, never a plain-client fallback.
- Credentials travel only in `Authorization` headers, never bodies.
- Activation and renewal bind the signed payload to the tenant being stored: after signature verification the payload must parse and name exactly that tenant — the response `tenant_id` on activate, the request tenant on renew — and that tenant must be a canonical identity (non-empty, whitespace/control-free, never trimmed). A genuine payload for another tenant, or an unparseable one, refuses `InvalidSubscriptionSignature` before anything is stored.
- `CrlEntry` Debug redacts the legacy cleartext `key` (`<absent>` when empty; `key_hash`/tenant/`revoked_at`/`reason` stay visible) and `CrlResponse` Debug redacts the raw payload and signature; derived `CrlPayload` Debug inherits the entry redaction but still shows revoked tenant/device ids. Serialization is unchanged (`key` is `skip_serializing`, hash-only).
- The embedded public key is the trust root; a response never carries
  the key it is verified with.
- `sync-http` feature mirrors core's: HTTP paths need reqwest; the pure
  verification surface builds without it.

## How to test

```bash
cargo test -p kasirmu-license --all-features
```

## Related

- `crates/kasirmu-core/src/license_cache.rs` — the SQLite half.
- ADR-67 (core-size ratchet) and ADR #55 / #58 / #9.
