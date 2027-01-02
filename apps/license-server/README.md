# license-server

The licence and account server. A Go binary built on PocketBase, with RSA-2048
licence signing.

- **Language:** Go 1.25 · **Framework:** PocketBase v0.39.6 · **Tier:** `apps/` (no `Cargo.toml`)
- **Source of truth:** `main.go` package doc, `go.mod`, `SCHEMA.md`

## Purpose

Issue, renew, verify and revoke licences; run the account and admin surfaces;
handle payments and trials; and report on revenue. It is a separate process from
the POS and does not share its database.

Field names in the HTTP surface are `oz_`-prefixed and frozen: the desktop client
reads them, so `mask.go` and the mask-convention tests guard the wire shape.

## Layout

| Area | Files |
|---|---|
| Entry point | `main.go` |
| Schema | `pb_schema.json` (embedded at build time), `SCHEMA.md` |
| Licences | `activate.go`, `renew.go`, `expiry.go`, `pause.go`, `resume.go`, `crl.go`, `license_recover.go` |
| Machine binding | `attest.go`, `pairing.go`, `identities.go`, `identities_web.go` |
| Accounts and auth | `web_password.go`, `web_otp.go`, `login_lockout.go`, `password_rotation.go`, `web_oauth_google.go` |
| Plans and features | `feature_grants.go`, `quota_effect.go`, `trial.go`, `enterprise_trial.go` |
| Payments | `midtrans_checkout.go`, `midtrans_webhook.go`, `paddle_webhook.go`, `provider_revenue.go`, `revenue_events.go` |
| Admin | `admin_dashboard.go`, `admin_stats.go`, `admin_tenant_lifecycle.go`, `enterprise_admin.go`, `addon_admin.go` |
| Integrity and health | `build_integrity.go`, `health.go`, `healthcheck.go`, `ratelimit.go`, `sync_terminals.go` |
| Tests | `*_test.go` beside each source file |

## Build and run

```bash
cd apps/license-server
go build ./...
go test ./...
go vet ./...
```

**Run the Go lane on the toolchain `go.mod` pins — the repo already does it
for you.** `scripts/check.sh` derives `GO_PINNED` from the `go` directive in
`apps/license-server/go.mod` and exports `GOTOOLCHAIN="$GO_PINNED"` before its
Go steps — the same version `go-version-file` installs in dev-ci.yml#go-gate —
so `bash scripts/check.sh` is green as it stands (re-measured 2026-12-11).

What overflows is a **hand-run** `go test ./...` on a newer toolchain:
measured 2026-12-11 on Go 1.27.4 / darwin-arm64 it exits 1 with
`runtime: goroutine stack exceeds 1000000000-byte limit` /
`fatal error: stack overflow` during
`TestEnsureTenantIdentitiesCollectionIsIdempotent`, on the way through
`ensureCollections` (the `importing pb_schema.json` path of
`ensureCollections` in `apps/license-server/main.go`) and PocketBase's
`ImportCollectionsByMarshaledJSON`. The cycle is inside the dependency:
`core.(*Collection).UnmarshalJSON` uses the `type alias *Collection` +
`json.Unmarshal(b, alias(m))` idiom, and Go 1.27's `encoding/json` resolves the
method **through** the defined alias type, re-entering `UnmarshalJSON` until the
1 GB goroutine stack limit. Go 1.25 does not do that, so the same suite passes
there. Two workarounds, in order of preference:
`GOTOOLCHAIN=go1.25.0 go test -short ./...` (what the gate does — a missing
toolchain is downloaded, not silently skipped), or `GOEXPERIMENT=none` to turn
off the v2 json path on a newer toolchain. Do not "fix" it by editing
`go.mod`: the version lock in AGENTS.md §3 forbids it, and the dependency's
alias idiom is the upstream bug.

Deployment: `DEPLOY.md`, `Dockerfile`, `docker-compose.yml`, `docker-entrypoint.sh`.
The committed `rsrc_windows_amd64.syso` embeds a Windows manifest so UAC never
raises an elevation prompt; regenerate it with `go generate ./...`.

## Invariants

- **OTP codes are keyed by purpose and email.** Login-family codes (web sign-in, register confirmation, password reset, licence recovery — all `purposeLogin`) and device-link codes (`purposeLink`) for one address coexist instead of the later mint destroying the earlier; a remint within one purpose still replaces that purpose's code, so login-family flows still supersede each other. Each code is single-use and expires 15 minutes after mint (`webOtpTTL`); presenting a code at the wrong purpose's door refuses and leaves it in place; a delivery failure deletes only the code just minted for that purpose, while an account rename or tenant purge deletes both purposes.

- **`OZ_LICENSE_PRIVATE_KEY` is required.** Without it the server calls
  `log.Fatal` — it fails closed, not open (AGENTS.md §4).
- **The schema is imported idempotently on first boot.** A fresh `pb_data` volume
  boots with system collections only; the business collections
  (`license_keys`, `tenants`, `subscriptions`, `tenant_machines`) come from the
  embedded `pb_schema.json` so activation never fails with "collections not found".
- **Webhook writers take the tenant and key locks.** Paddle/Midtrans webhook
  handlers save whole `license_keys`/`subscriptions` records, so their write
  phases serialize on the per-tenant lock, then the per-key lock (tenant → key,
  the order activate/renew use), re-fetching each row under its lock before
  mutating it. Concurrent provisions for one tenant mint one key and one
  subscription, and a webhook save cannot overwrite a concurrent activation,
  add-on grant, or admin pause. The receipt email is sent after the lock is
  released, but still whenever a key was minted, even if the subscription save
  then fails.
- **Activation machine identity is canonicalised before it can seat.** `POST /api/v1/license/activate` trims and lowercases `machine_id`, then requires exactly 15 `[a-z0-9]` characters — the only shape that can occupy a `tenant_machines` seat. A whitespace-only id refuses `400` (`key, email, and machine_id are required`); any other unregistrable shape (short, oversized, symbolic, control/non-ASCII) refuses `400` (`machine_id must be the 15-character device identifier`), both before the key is consumed, any subscription is minted, or any seat is registered — never a signed payload with zero registered machines. A padded or uppercase spelling folds onto the same seat as its canonical form.
- **Status machine identity is canonicalised (trim + lowercase) before it can name a seat.** `POST /api/v1/license/status` folds `machine_id` the same way activate does, so a padded or uppercase id names the seat registered under its canonical form: a revoked device answers `device_revoked=true` instead of a cacheable `false`, and `revoke:true` with a padded id performs the revocation instead of silently revoking nothing behind a 200. A whitespace-only `machine_id` reads as no machine supplied (plain poll, no lookup or revocation), matching an omitted field. Folding only: a garbled id still misses the lookup and answers `hardware_verified=false`, never a shape refusal.
- **Desktop-link machine identity is folded (trim + lowercase) before it can name a seat.** Google start/consume and the email link authentication doors judge the same canonical spelling activate stores, so a padded/uppercase respelling of the device's own id authenticates and consumes its own code instead of refusing as unregistered; blank stays `400`, a different id still refuses, folding only. Pinned by `TestDesktopLinkMachineIDCaseFolding`. On email consume the folded spelling is also the sync terminal identity registered for the device, so a padded/uppercase claim cannot mint a second terminal and device secret beyond the canonical terminal's rotation/revocation reach. Pinned by `TestDesktopLinkEmailConsumeRegistersFoldedTerminal`.
- **Status hardware fingerprint is canonicalised before it can bind.** `POST /api/v1/license/status` trims and lowercases `hardware_fingerprint` the same way (`status.go:174`): a padded or uppercase first report binds the canonical spelling, so the next correctly spelled report matches instead of reading as a cloned-machine mismatch (`device_revoked=true`); a whitespace-only report reads as no fingerprint supplied and binds nothing. The stored side is canonicalised the same way before comparison too (`status.go:234`), so a seat bound padded or uppercase before this canonicalization matches again — the comparison heals, the stored row is not rewritten.
- **A malformed status body is refused, never ignored.** `POST /api/v1/license/status` treats an empty/whitespace body as a plain poll, but a sent body that is malformed, wrong-typed, oversized, carries a duplicate key at any depth, or carries trailing data answers `400` `invalid JSON body` before any side effect — a revocation or fingerprint report is never silently dropped behind a 200. Unknown fields stay tolerated for forward compatibility.
- **Tenant/web request bodies refuse an instruction the server cannot see exactly once.** The tenant and web JSON doors (activate, renew, pause, enterprise-trial, trial, recover, Midtrans Snap checkout, contact, OTP/password/register/reset, exchange-consume, desktop-link email/Google, and pairing start/claim/poll) decode through `decodeStrictJSONBody` (Midtrans Snap checkout through its field-map variant `decodeStrictJSONBodyFields`, `helpers.go:93`, so it can tell an absent field from a present null/blank one): a duplicate key at any depth, an unknown or case-variant field, an empty/`null`/non-object body, or trailing data after the object answers `400` in the endpoint's existing error vocabulary, before any mutation, credential spend, or message forwarding - never a last-wins term, tier, or pause length. Two deliberate exceptions: web pause accepts a body `tenant_id` as known-ignored (the session names the tenant; the API-key pause refuses it), and `POST /api/v1/license/status` above keeps tolerating unknown fields for forward compatibility while refusing duplicates. Contact's honeypot `website` field remains a legitimate known field.
- **A present null/blank Midtrans period never defaults to yearly.** `POST /api/v1/midtrans/snap` distinguishes an omitted `period` (the deliberate yearly default) from a present `null`/empty/whitespace one, which answers `400` `period must not be null or blank (omit it for the yearly default)` before any checkout intent is recorded or Snap is called (`handleMidtransSnap`, `midtrans_checkout.go:249`) — a checkout whose period failed to serialise must not charge the yearly amount.
- **Status database failures fail closed, never as a verdict.** On `POST /api/v1/license/status`, a machine-lookup error (when `machine_id` is supplied) answers `500` `machine lookup failed` — only an empty result means not registered, never `device_revoked=false` for a possibly-revoked device; a failed revoke save answers `500` `machine revoke failed` with no `device_revoked=false` assurance and no hardware token (retry: it either performs the revoke or observes it persisted); and when no active subscription exists, a latest-subscription lookup error answers `500` `subscription lookup failed` instead of the `active`/`free` no-subscription defaults — only an empty result means a Free tenant.
- **Activation, renewal, pause, and resume persistence failures fail closed.** `POST /api/v1/license/activate` never hands out a payload while the key row stays `unused`: on the webhook-subscription arm a failed key-mark save answers 500 `failed to activate license key` (a healthy retry reuses the existing subscription), and on the new-subscription arm the subscription save and key consumption commit in one transaction (any failure → 500 `failed to save subscription`, no subscription, key `unused` for exactly one healthy retry). `POST /api/v1/license/renew` persists the replacement subscription, expiry of the old row, and key consumption in one transaction: any save failure answers 500 `failed to save subscription` with no signed payload, the original subscription stays active, and the key stays `unused` for exactly one healthy retry — a purchased key can never be replayed for a second term. A failed subscription save on pause/resume (either arm) likewise answers 500 (`failed to pause subscription` / `failed to resume subscription`), leaves the row untouched, and hands out no signed extension; a healthy retry then applies exactly once.
- **A missing `pins` field never clears a release channel.** `POST /api/v1/admin/release-channels/{channel}/pins` refuses a missing or `null` `pins` with 400 `pins is required (send an empty array to clear the channel)`, leaving the stored set untouched; only an explicit `{"pins":[]}` clears it (an empty set reads `Unknown`, so a typo'd field name must not silently disable pinning).
- **A missing `grants` field never clears feature withholds.** `POST /api/v1/admin/subscriptions/{id}/feature-grants` refuses a missing or `null` `grants` with 400 `grants field is required (send {"grants":{}} to clear all grants)`, and a `null` value for any key with 400 `grant value for {key} must be true or false, not null`, persisting and re-signing nothing; only an explicit `{"grants":{}}` clears all grants, so a typo'd field name cannot silently re-enable a withheld feature. The same door accepts only exact-case `grants`: an unknown/misspelled/case-variant field answers 400 naming the field, a duplicate key at any level (including a duplicated feature key) answers 400 `duplicate field … in feature-grants body`, and an empty, `null`, non-object, or trailing-data body answers 400 `invalid JSON body` — in every case grants are neither persisted nor re-signed, so an `expires_at` an operator believed time-limited the grant cannot be silently ignored while the grant persists permanently.
- **Admin renew refuses an instruction it cannot see.** `POST /api/v1/admin/tenants/{id}/renew` treats only an empty body or `{}` as the deliberate 365-day default. A body with an unknown/misspelled field, an explicit `null`, a duplicate key (400 `duplicate field {name} in renew body`, so `days:30` then `days:3650` never grants the last-wins ten years), `days:0`, or an empty `expires_at` answers 400 (naming the null field; `days must be between 1 and 3650`; `expires_at must be YYYY-MM-DD`) and leaves the subscription and its signature untouched — it never silently grants the default year.
- **Enterprise code mint refuses an instruction it cannot see.** `POST /api/v1/admin/enterprise-codes` treats only an empty body, `{}`, or explicit empty fields as the deliberate all-optional shape that mints a random code. An unknown/misspelled field, an explicit `null`, or a whitespace-only `email`/`prospect_name`/`custom_code` answers 400 naming the field and mints nothing, so a typo cannot mint a random bearer code instead of the agreed one or drop the tracking attribution.
- **Admin tier-override refuses an instruction it cannot see.** `POST /api/v1/admin/tenants/{id}/tier-override` accepts only `tier_key` (required) and `reason` (optional; omitted or explicit empty is legitimate). An unknown/misspelled field, explicit `null`, a duplicate key (400 `duplicate field {name} in tier-override body`, so `tier_key:"plus"` then `tier_key:"enterprise"` never grants the last-wins tier), or whitespace-only `reason` answers 400 naming the field; an empty, `null`, non-object, or trailing-data body answers 400 `invalid JSON body` — in every case the subscription and its signature are untouched, so a misread body never re-signs the tenant at a new tier. Tier-override also recomputes `grace_until` from the new tier (`expires_at` + free 7d / plus/pro 14d / premium 30d / enterprise 60d) in the record and the re-signed payload, so a downgrade sheds the old tier's longer grace and an upgrade receives its published window.
- **Admin grant-subscription refuses an instruction it cannot see.** POST /api/v1/admin/tenants/{id}/grant-subscription accepts only tier_key and reason (both required, reason non-blank) plus at most one term constraint, months or expires_at; omitting both is the deliberate 12-month default. An unknown/misspelled field, an explicit null on any field, a duplicate key (400 `duplicate field {name} in grant-subscription body`, so `months:1` then `months:120` never grants the last-wins term), months:0, an empty expires_at, or an empty/null/non-object/trailing-data body answers 400 naming the field where one is at fault, creating no subscription and leaving the tenant status untouched — a misread body never grants the default term.
- **Admin tenant contact edit refuses an instruction it cannot see.** `PATCH /api/v1/admin/tenants/{id}` accepts only `email` and `phone`; either may be omitted and an explicit empty string reads as omitted, but at least one must be non-empty (`nothing to update` otherwise). An unknown/misspelled field, an explicit `null`, a non-string value, or a whitespace-only value answers 400 naming the field, and an empty, `null`, non-object, or trailing-data body answers 400 `invalid JSON body` — in every case neither half applies and the tenant row (status included) is untouched, so a misspelled `emial` cannot apply the phone half while the rename silently never happens, and a whitespace-only phone cannot silently clear the stored number.
- **Admin set-region refuses an instruction it cannot see.** `POST /api/v1/admin/tenants/{id}/region` accepts only exact-case `region` and `reason`, both required strings. An unknown/misspelled/case-variant field, explicit `null`, or non-string value answers 400 naming the field, and an empty, `null`, non-object, or trailing-data body answers 400 `invalid JSON body` — in every case the tenant's region and audit trail are untouched, so a misread body never moves data residency.
- **Buyer email identity folds case at the tenant boundary.** `upsertTenantByEmail` canonicalises its address (`normalizeEmail`: trim + lowercase) before lookup/insert, and the Midtrans legacy doors — provisioning, revenue capture, refund adjustment — normalise `custom_field2` the same way, so a mixed-case or padded buyer address names the stored tenant instead of minting a second tenant or dropping the charge/adjustment as unknown. Pinned by `TestMidtransEmailCaseFoldsToStoredTenant`.
- **Tenant creation adopts a race winner.** If a concurrent first purchase, trial claim, self-signup, or activation commits the tenant row between lookup and insert, the unique-email rejection adopts the winner — in webhook upsert and in activation alike — instead of failing a paid flow; a save failure with no winner row stays an honest error. The activation loser discards its never-stored minted `api_key`, re-locks tenant→key, and passes the same existing-tenant gates, so the race cannot bypass the `api_key` requirement.
- **Admin license-addons refuses an instruction it cannot see.** `POST` and `DELETE /api/v1/admin/license-addons` accept only exact-case `license_key` and `addon_id`, both required strings. An unknown/misspelled/case-variant field, an explicit `null`, or a non-string value answers 400 naming the field, and an empty, `null`, non-object, or trailing-data body answers 400 `invalid JSON body` — in every case no add-on is added or removed, so a misread body never mutates a license on an instruction the operator believed constrained it.
- **Revenue amounts are bounded before booking.** Revenue events and adjustments refuse amounts outside `1..=1_000_000_000_000` minor units before booking and before consuming the `event_id` dedup key. The webhook callers are best-effort: a refused capture books nothing, triggers no provider retry by itself, and is not a webhook error response — but it is no longer silent; every capture site (Midtrans/Paddle, revenue and adjustment) logs the refusal with the provider transaction/event id, so an over-ceiling amount is operator-visible in the server log.
- **Midtrans amounts must be canonical before they book.** `parseMidtransGrossAmountMinor` (`revenue_events.go:143`) trims surrounding whitespace, then accepts only digits with an optional one- or two-digit sen fraction (half-up to whole rupiah); signed, scientific/hex-float, `Inf`/`NaN`, dangling-point, sub-sen, or int64-overflowing shapes return the `0` refusal sentinel and book nothing, and a negative `refunds[]` entry contributes `0` to the API-confirmed clawback total instead of offsetting it.
- **Midtrans clawbacks cannot exceed the charge.** `validateMidtransRefundAmount` (`midtrans_webhook.go:554`) refuses any refund amount — status-API-confirmed, or the unsigned notification `refund_amount` a full clawback the API does not itemise would book verbatim — that is non-positive or above `gross_amount`; a full refund of exactly gross confirms. An itemised `refunds[]` whose entries sum past int64 confirms nothing (`confirmedMidtransRefundAmount`, `midtrans_webhook.go:522`): a partial clawback then refuses as unitemised and a full one falls back to the gross-bounded claim check, instead of booking the wrapped total. Refusal answers `500` `clawback not confirmed` before any grace mutation or revenue adjustment, so the adjustment dedup key is not consumed and a corrected redelivery can still land.
- **Revenue currency is refused, never assumed.** Paddle capture (revenue and adjustments) books only USD: a non-USD or currency-less transaction records nothing, logs the refusal with transaction/event ids, and does not consume the `event_id` dedup key, so a corrected USD redelivery still lands. Beneath that, `saveRevenueEvent`/`saveRevenueAdjustment` accept only USD/IDR (trimmed, uppercased) and error on anything else before booking or dedup — an unknown currency never books a zero-amount row under the key.
- **A Paddle term past ten years falls back, never mints.** `subscriptionTimes` (`paddle_webhook.go:1173`) treats a `current_billing_period.ends_at` more than 10 years out, or a `billing_cycle` frequency past the same bound (day 3653 / week 521 / year 10 / month-or-unknown 120), as a provider anomaly: the stated term is not honoured, the tier-default expiry stands (free +100y, plus/pro/premium +1y, enterprise +3y), a period start inside the bound still stands, and the fallback is logged (`exceeds the 10-year term bound; using tier default expiry`). The period start is bounded the same way: a `current_billing_period.starts_at` more than 10 years out (exactly +10 years stands) or unparseable-and-non-empty falls back to now, logged (`exceeds the 10-year term bound; using now as starts_at`); an empty start stays now silently, past/inside-bound starts stand UTC-normalised, and the webhook is not refused. Pinned by `TestSubscriptionTimesAbsurdBillingPeriodStartFallsBack`. The webhook is not refused — a paying tenant keeps a sane term instead of a millennia-long or overflow-wrapped one. The canceled/paused `grace_until` path (`paddleSetGrace`) is bounded the same way, anchored at now: the grace candidate (`scheduled_change.effective_at`, else the current billing period end) is honoured only when RFC 3339-parseable and no more than 10 years out — an absurd or unparseable candidate is treated as absent (no fall-through from a bad scheduled change to the period end), `grace_until` stays at the record's paid period end, the fallback is logged, and the webhook is not refused; an inside-bound candidate stands even far past expiry or in the past, normalised to UTC. `subscription.past_due` is unchanged (tier grace window off the paid period end).
- **A sync credential must name this terminal.** When the licence server registers a device with the sync service (`registerSyncTerminal`), the response is accepted only if its `terminal_id` is exactly the machine id requested from the sync service (the folded spelling on the desktop-link doors) and its `device_secret` is non-blank; a 200 naming a different (or padded/blank) terminal, or carrying a whitespace-only secret, is refused (`sync service answered without a credential for this terminal`) without echoing the secret — a device never stores another terminal's sync credential.
- **Expired subscriptions are never resurrected by side doors.** Pause refuses a subscription whose `expires_at` is at/before now (409 on both doors), resume credits elapsed pause only when the pause began before expiry, capped at three calendar months from `paused_at` — the longest pause the pause door can write (`pause_months` 1–3) — so a garbled/legacy/imported window (or a missing `paused_until`) cannot credit more unpaid term than a legitimate pause (pinned by `TestResumeSubscription_PauseCreditCappedAtMaxPause`), a period-less Paddle `subscription.resumed` keeps the persisted billing window instead of inventing a fresh cycle, and admin tier-override refuses `expired` and `grace_period` latest subscriptions with 409, and also any row whose `expires_at` is at/before now (active-but-lapsed and missing/zero expiry included) or whose status is unrecognised — renew first, then change tier; renew likewise refuses an unrecognised status instead of forcing it active. Only renew/grant (which move expiry into the future) or a period-bearing provider snapshot revive a lapsed row.
- **Log masks neutralise attacker text.** `maskLicenseKey` keeps only an
  8-rune tail (`***` at ≤16 runes) and renders any non-graphic rune in it —
  controls, U+2028/U+2029, bidi/format runes — as `?`; `maskEmail` keeps
  first local rune plus domain and masks entirely (`***`) on malformed
  shape, any space/non-graphic rune, or invalid UTF-8. Tenant-list/stats
  key masking uses the same function. The same masks cover the enterprise
  approval code in the minted key's stored `notes` and the trial success log
  (generated `ENT-…` codes mask fully to `***`; the notes no longer identify
  which code minted the key), and tenant email in the web
  register/OTP/password-reset, enterprise-trial, and contact log lines (the
  contact forwarded line no longer logs the submitter name; the Discord
  payload is unchanged), tenant email in trial-claim, trial-email/win-back
  scanner, re-activation and activation race-adoption/reload,
  identity-audit, web pause/resume audit-actor, and desktop-link
  delivery-failure log lines, plus the masked emails in the identity error
  returns, the `smtp.Rcpt` rejection error, and the trial
  invalid-recipient error, the superuser/admin email in password-rotation
  hook and scanner log lines, and buyer/tenant email in Paddle and
  Midtrans webhook/checkout log lines (receipt-failure, revenue
  tenant-not-found, Midtrans Snap intent/token failures, and the shared
  webhook tenant upsert — created/concurrent-adopt/phone-backfill, also
  serving trial), plus the masked emails in the upsert save/reload errors
  and the Midtrans `custom_field2` mismatch error. Raw email remains only
  in operator-identification lines pending a ruling — the build-integrity
  scanner (tenant email and alert recipient), the SMTP sender-identity
  probe, and the admin-identity boot warnings — and in the api-key rotation
  notice invalid-recipient error. `safePrefix` (admin reason, PEM-decode error) escapes
  CR/LF literally and renders every other non-graphic rune or invalid UTF-8
  byte as `?`, never splitting a rune.
- **A trial-lock lookup failure is not an absent claim.** Only `sql.ErrNoRows` means no prior claim; any other `trial_registrations` lookup error at mint fails closed (generic 500, nothing minted) instead of degrading to allow.
- **A release-pin lookup failure is not an absent channel.** Only `sql.ErrNoRows` means unpinned; any other query error propagates — the admin GET answers 500 `release channel lookup failed` (not `pinned=false`) and POST rotation refuses instead of creating a duplicate channel row, writing nothing.
- **Field names on the wire are frozen.** A rename is a client break, not a
  cleanup.
- **No secrets in the repository.** Keys come from the environment.

## Related

- [`docs/decisions/2026-07-10-license-server.md`](../../docs/decisions/2026-07-10-license-server.md) — the decision behind it.
- [`docs/decisions/2026-09-21-adr58-online-licence-heartbeat-and-revocation.md`](../../docs/decisions/2026-09-21-adr58-online-licence-heartbeat-and-revocation.md) — heartbeat and revocation.
- [`apps/unified/README.md`](../unified/README.md) — the image that runs it beside the sync server.
