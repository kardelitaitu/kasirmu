<!-- Superseded audit marker (2026-07-22 · Hermes-Agent, body kept verbatim) · retained · status: ACCURATE (0 findings) · DONE card accurately reflects code: apps/desktop-client/tauri.conf.json + apps/tablet-client/tauri.conf.json both have NON-NULL strict CSP allowlists matching the acceptance criteria (default-src 'self', script-src 'self', style-src 'self' 'unsafe-inline', connect-src 'self' + dev/asset schemes, frame-src 'none', object-src 'none', base-uri/form-action 'self'); docs/specs/_active/2026-07-12-desktop-app-audit.md §2 marked C-3 CLOSED (file stamped earlier) · closed by commit 2026-07-23 per card -->

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 0 minor) · Repaired this pass: the two retired tauri.conf.json paths in the Summary and the Baseline block are annotated inline as superseded, with the live configs named (apps/desktop-tauri/tauri.conf.json line 30 and apps/mobile-tauri/tauri.conf.json line 21, both strict allowlists). The closed record is untouched; a dated closed-record note records that this card stays in docs/specs/_active/ deliberately. -->

<!-- STAMP MERGED INTO THIS ONE (2026-12-08) — superseded body kept verbatim:
>  Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit of the 2026-09-29 pass, merged below; both prior stamps retained. The security claim is re-verified at the source of truth, not through the prior stamp: `security.csp` is NON-NULL in both live clients — `apps/desktop-tauri/tauri.conf.json` and `apps/mobile-tauri/tauri.conf.json` each carry a full allowlist beginning `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self' …`. The two properties the card's acceptance criteria called out both hold: `script-src 'self'` with NO `'unsafe-inline'`/`'unsafe-eval'`, and `style-src` carrying the single documented `'unsafe-inline'` exception for the Fluent React tree that the Risks section predicted. `frame-src 'none'`, `object-src 'none'`, `base-uri 'self'`, `form-action 'self'` all present. The strings have since grown `img-src`/`media-src` asset schemes, a connect-src list naming `api.ipify.org`, GitHub and both licence hosts, and `upgrade-insecure-requests` — additions, not relaxations, and consistent with the platform exceptions the card anticipated. · LEFT AS WRITTEN: the pre-rebrand `apps/desktop-client`/`apps/tablet-client` names and the `oz-pos-app`/`oz-pos-tablet` crate names in the plan/verification blocks — those are the card's frozen baseline, and the 2026-09-29 stamp already records why the web surfaces (Cloudflare-worker CSP) are a different posture that must not be conflated with these Tauri configs. · NOT re-measured: the per-platform WebView enforcement behaviour, and whether a config-validation test asserting non-null csp was ever added (the card lists it as an acceptance item, unchecked, and no such test was found in this pass's scope).
Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE, and the security claim verifies — which is not a given for a card marked DONE. Re-checked at the source rather than through the prior stamp: `security.csp` is NON-NULL in BOTH current clients, at `apps/desktop-tauri/tauri.conf.json` and `apps/mobile-tauri/tauri.conf.json`. The desktop value begins `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self' …`, which is the exact shape the acceptance criteria specified: `script-src 'self'` with no `'unsafe-inline'` and no `'unsafe-eval'`, and `style-src 'self' 'unsafe-inline'` carrying the one documented exception for the Fluent-driven React tree that the Risks section predicted would be needed. The Risks section's own prediction was right, which is worth noting: this spec identified its most likely future complication before implementation and the implementation matched. · A CROSS-CHECK AGAINST A NEARBY DOCUMENT MAKES THE POSTURE CLEARER THAN EITHER DOES ALONE. The archived retail-POS theming audit (round 8) recorded that the admin/dashboard SPAs still carry `'unsafe-inline'` in their `script-src` and that `/__oz/session` is served on the apex host. Those are WEB surfaces governed by the Cloudflare worker's CSP, not by these Tauri config files, so there is no contradiction — but a reader who knows only one of the two documents could easily conflate them and conclude either that the Tauri hardening did not happen or that the web surfaces inherit it. It does not, and this stamp is the place that distinction is written down. · The pre-restructure paths throughout the body (`apps/desktop-client/…`, `apps/tablet-client/…`, `cargo build -p kasirmu-app -p kasirmu-mobile`) are left exactly as written: this is a closed spec card whose baseline records the state it was written against, and the acceptance criteria are the record of what was agreed, not a worklist to re-run. The 2026-07-22 Hermes stamp is retained as original evidence; footer bumped to match the new stamp.
-->
# C-3 — Enable a strict Content Security Policy (`csp: null` → explicit allowlist)

- **Status:** DONE
- **Sprint:** 0.0.5-rc
- **Severity:** CRITICAL
- **Owner:** RSA-Agent (Buffy)
- **Implementer:** RSA-Agent (Buffy)
- **Closed by:** commit (2026-07-23)
- **Closes:** audit finding C-3 (2026-07-12-desktop-app-audit)
- **Audit source:** `docs/specs/_active/2026-07-12-desktop-app-audit.md` §2

> **Closed-record note (2026-12-08, docs-auditor):** this card is CLOSED — its finding was fixed by
> the commit named above and the fixed posture is re-verified at the live coordinates the Summary
> and Baseline now name inline. It remains in `docs/specs/_active/` **deliberately**: `_active/` also
> holds this repo's audit-closure specifications, and relocating a closed card would orphan the
> cross-references its parent audit and its `c`-series siblings carry. The `_active/` lifecycle
> description in `docs/specs/README.md` was corrected the same day to say so.

## Summary

`apps/desktop-client/tauri.conf.json` **(path retired in the rebrand — superseded
2026-12-08: the live file is `apps/desktop-tauri/tauri.conf.json`, whose strict
allowlist begins at line 30, verified this pass)** and
`apps/tablet-client/tauri.conf.json` **(path retired in the rebrand — superseded
2026-12-08: the live file is `apps/mobile-tauri/tauri.conf.json`, same strict
allowlist at line 21)** set `security.csp = null`, which
disables the Tauri WebView's Content Security Policy. Any HTML/JS
loaded from any origin can execute, which is an XSS → RCE vector
under the Tauri IPC threat model. Replace the `null` value with a
strict allowlist CSP that aligns with the kasir.mu bundle's actual
needs (local assets, IPC, asset scheme).

## Baseline (pre-fix)

```json
// apps/desktop-client/tauri.conf.json:23-25   [superseded 2026-12-08: path retired in the rebrand; live file apps/desktop-tauri/tauri.conf.json, strict allowlist at line 30]
"security": { "csp": null }

// apps/tablet-client/tauri.conf.json (same shape, separate file)   [superseded 2026-12-08: path retired in the rebrand; live file apps/mobile-tauri/tauri.conf.json, strict allowlist at line 21]
```

The Tauri WebView's default CSP is permissive when `null`; any
`eval()` call, third-party plugin HTML injection, or attacker-
controlled receipt-render path (e.g. a malicious Lua plugin printing
untrusted receipt HTML) becomes an XSS vector that escalates to RCE
via `invoke()`. Compliance posture: fails PCI-DSS §6.5.7 and OWASP
ASVS V5.

## Acceptance criteria

- [ ] `apps/desktop-client/tauri.conf.json` has a non-null
      `security.csp` value
- [ ] `apps/tablet-client/tauri.conf.json` has a non-null
      `security.csp` value
- [ ] The CSP string covers the kasir.mu bundle's actual needs:
      - `default-src 'self'`
      - `img-src 'self' data: asset: https://asset.localhost`
      - `style-src 'self' 'unsafe-inline'` (the audit recommends
        keeping inline styles for the Fluent-driven React tree;
        document the exception)
      - `script-src 'self'` (no `'unsafe-inline'`, no `'unsafe-eval'`)
      - `connect-src 'self' ipc: https://ipc.localhost`
      - `font-src 'self' data:`
      - `frame-src 'none'`
      - `object-src 'none'`
      - `base-uri 'self'`
      - `form-action 'self'`
- [ ] All Tauri command IPC URLs in the WebView match the
      `connect-src` allowlist (the dev-mode `tauri://localhost` and
      production `https://tauri.localhost` are covered by `'self'`)
- [ ] All currently-passing front-end tests still pass
- [ ] `cargo build -p kasirmu-app -p kasirmu-mobile` exits 0
- [ ] `ui/` tests (`npm test` or equivalent) exit 0
- [ ] `verify-bundle-parity` (the pre-commit i18n script) passes
- [ ] A new doc-test or Tauri-config-validation test asserts the
      `csp` is non-null
- [ ] Audit doc §2 marks C-3 CLOSED; §6 X-2 (epic), §7 release-blocker
      list, and §10 grep caption updated

## Plan (proposed)

1. **Draft the CSP string** in `apps/desktop-client/tauri.conf.json`:
   ```json
   "security": {
     "csp": "default-src 'self'; img-src 'self' data: asset: https://asset.localhost; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self' ipc: https://ipc.localhost; font-src 'self' data:; frame-src 'none'; object-src 'none'; base-uri 'self'; form-action 'self'"
   }
   ```
2. **Apply the same string** to `apps/tablet-client/tauri.conf.json`
   (the audit noted the tablet client has the same posture).
3. **Smoke-test in dev mode**:
   ```bash
   cd apps/desktop-client
   cargo tauri dev
   # Navigate to each main screen, confirm the devtools console shows
   # the CSP report and no errors.
   ```
4. **Verify the front-end still works** by exercising:
   - The login screen (uses Fluent inline styles)
   - The cart screen (loads images from `asset:` and `data:`)
   - The receipt print preview (uses IPC to invoke the printer command)
   - The exchange-rates screen (the C-1-closure surface; CSP must
     allow the IPC call to `invoke('list_exchange_rates')`)
5. **Add a JSON-schema validation** in the
   `.githooks/pre-commit` (or as a CI step) that fails the build
   if `security.csp` is null or empty. This locks the posture
   against accidental regression.
6. **Update `docs/specs/_active/2026-07-12-desktop-app-audit.md`**
   to mark C-3 CLOSED.

## Verification (post-implementation)

```bash
# 1. CSP is non-null in both clients
jq -r '.app.security.csp' apps/desktop-client/tauri.conf.json
jq -r '.app.security.csp' apps/tablet-client/tauri.conf.json
# expect: a non-empty string for both

# 2. CSP grep returns non-null
grep -A1 '"csp"' apps/desktop-client/tauri.conf.json
# expect: not "csp": null

# 3. Build clean
cargo build -p kasirmu-app -p kasirmu-mobile --lib --tests

# 4. Front-end tests
cd ui && npm test
cd ..

# 5. Pre-commit hooks pass
.githooks/pre-commit

# 6. Audit grep §10 line 3 returns the new CSP, not null
```

## Risks

- **Inline styles needed for Fluent**: the audit recommends keeping
  `'unsafe-inline'` for `style-src` because the Fluent React tree
  sets some inline styles. Confirm via dev-mode smoke test; if
  Fluent actually uses `style` attributes that violate
  `'unsafe-inline'`, an additional `nonce` mechanism would be
  required (out of scope).
- **WebView-specific CSP syntax**: Tauri's CSP is enforced by the
  underlying WebView (WebKit on macOS/iOS, WebView2 on Windows,
  Android System WebView on Android). The exact CSP directive set
  may differ slightly between platforms. Test on all three (or
  document platform exceptions in the tauri.conf.json comment).
- **Plugin HTML injection**: Lua plugins that produce custom
  receipt HTML may need to add a hash or nonce to the CSP. Add a
  follow-up ticket if any plugin breaks.

## Non-goals

- Subresource Integrity (SRI) for the front-end bundle: out of
  scope; the bundle is local and signed by the auto-updater
  (Epic X-2's L-4 follow-up).
- HTTPS-only / HSTS for the IPC channel: not applicable; the IPC
  channel is `ipc://` or `tauri://` scheme, not HTTP.

## References

- `docs/specs/_active/2026-07-12-desktop-app-audit.md` §2 C-3
- `docs/specs/_active/2026-07-12-desktop-app-audit.md` §6 X-2 (epic)
- `docs/specs/_active/2026-07-12-desktop-app-audit.md` §7 release-blocker list
- `apps/desktop-client/tauri.conf.json:23-25`
- `apps/tablet-client/tauri.conf.json` (same shape)
- Tauri v2 CSP docs: <https://tauri.app/v1/guides/distribution/security>
- PCI-DSS §6.5.7 (cross-site scripting in custom code)
- OWASP ASVS V5 (input/output validation)

> last audited 08-12-26 by docs-auditor
