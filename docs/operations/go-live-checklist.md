<!-- Audited — full stamp history: docs/records/audits/operations-go-live-checklist-audit-stamps.md -->

# kasir.mu Go-Live — Northflank Env Checklist

<!-- Superseded audit marker (2026-09-09 · DSH, body kept verbatim) · DSH · status: VERIFIED-TRUE, no content change (1 cross-ref added) · First audit evidence this page ever carried. Nearly every claim on it is checkable, so all of them were. · The fail-fast headline is TRUE and traced, not assumed: the two Paddle variables are not merely request-path errors. paddle_webhook.go:400 verifyPaddleConfig is called at boot from main.go:110 and its own comment at :388 says so; the only other boot Fatals are OZ_LICENSE_PRIVATE_KEY (main.go:71,76,86,91). So the stated apply order - env in Northflank before or with the deploy that ships the image - is correct and load-bearing. health.go:74 keeps /api/health in sync with the same gate, which is why the §0 probe table reads the way it does. · Every OZ_/PADDLE_ name on the page exists in code except two, and both are deliberate: OZ_SMTP_STARTTLS and OZ_SMTP_IMPLICIT_TLS appear here only in the line telling you NOT to set them, so their absence from the binary is the point. My first pass flagged four names as absent from the code, which was my scan scope, not the doc: OZ_HEALTH_SMTP_MAX_FAILS and OZ_HEALTH_PADDLE_MAX_FAILS are real and read by apps/unified/healthcheck.sh:62 and :100, a different app directory. · The one genuine gap was not this page but the coverage it defers to: five variables the server reads were in no document at all (three of them the login lockout). Fixed in apps/license-server/DEPLOY.md section 7.7, and now gated by .agents/skills/docs-auditor/scripts/check-env-docs.py, so the deferral in the next paragraph is enforceable rather than a promise. · §0 probed 2026-08-17 is left exactly as written: a dated observation of a deployed image, not a claim about this tree. The date is already inline, which is what makes it re-readable. -->

> One page to take the deployed license server live for the ID-only beta:
> Midtrans billing on, Paddle in declared disabled mode
> (`PADDLE_ENABLED=false`, `885e8d561`). Paddle enablement steps are kept
> below, marked enablement-only — they are not go-live blockers. Companion to [`DEPLOY.md`](https://github.com/kardelitaitu/kasirmu/blob/main/apps/license-server/DEPLOY.md) §7 (which documents
> every variable in full) and [`uptime-monitor.md`](https://github.com/kardelitaitu/kasirmu/blob/main/apps/license-server/uptime-monitor.md) (how to watch the
> gates once they're set).
>
> **Why order matters:** the image **will not boot** without
> `MIDTRANS_SERVER_KEY` + canonical `MIDTRANS_PRICE_TIERS` (and
> `OZ_SMTP_FROM` when `OZ_SMTP_HOST` is set). Paddle is the opposite:
> unset `PADDLE_ENABLED` means *enabled* (code default, preserving
> fail-fast for existing deploys), so the ID-only beta must set
> `PADDLE_ENABLED=false` explicitly — then boot succeeds with no
> `PADDLE_WEBHOOK_SECRET`/`PADDLE_PRICE_TIERS` and no `pri_…` ids are
> needed until enablement. Env must be in Northflank **before or with**
> the deploy — or the rollout fails fast (by design).

---

## 0. Current state (probed 2026-08-17 against `https://license.ozpos.my.id`)

| Endpoint | Result | Meaning |
|---|---|---|
| `GET /api/health` | no `smtp` / `paddle` / `rsa` / `discord` fields | deployed image predates the gate-status payload |
| `POST /api/v1/web/request-otp` | `503 email delivery is not configured` | **no SMTP env** |
| `POST /api/v1/paddle/webhook` | `503 paddle webhook is not configured` | **no Paddle env** |

`OZ_LICENSE_PRIVATE_KEY` is the one required variable already set (the server boots and
the RSA path works).

---

## 1. The three values only a human can copy

These are dashboard-only — no API returns them. Copy each into the Northflank secret
group (see §3), **before** the next deploy.

| # | Variable | Value | Where to copy it from |
|---|---|---|---|
| 1 | `OZ_SMTP_USER` | **THE ONE BLOCKER** — Brevo SMTP **login id**, format `7a5647001@smtp-brevo.com` (NOT your Gmail, NOT the key) | Brevo → **Settings → SMTP & API** → copy the **Login** field |
| 2 | `OZ_SMTP_FROM` | the maintainer verified sender address — but only after it is **verified** | Brevo → **Sender Identity** → verify the email (Brevo sends a confirmation link). Until verified, the relay rejects sends with `550 Sender address is not verified` |
| 3 | `PADDLE_WEBHOOK_SECRET` | (endpoint secret — shown once, never via API) | Paddle (sandbox) → **Developer tools → Notifications** → edit destination `ntfset_01m05htpgfq0qmcvb0er6byrsx` → **Endpoint secret** |

> If the login id is still missing, everything else can be prepared: the remaining
> values below are all known and can be entered now.

---

## 1b. Two Paddle dashboard actions (enablement-only — skip for ID-only beta)

Both are dashboard-only clicks that unblock the Paddle sandbox end-to-end loop — no
API call or code change can do them. They matter only when Paddle is enabled
(`PADDLE_ENABLED` unset/true with real `pri_…` ids); in declared disabled mode
skip this section entirely.

1. **Set the default payment link** — Paddle (sandbox) → **Checkout → Checkout settings →
   Default payment link** heading → enter a URL (the site homepage, e.g.
   `https://kasir.mu`) → Save. This is a **URL input field**,
   NOT a product picker. Without it the checkout service rejects every transaction with
   `transaction_default_checkout_url_not_set` and the overlay dies with
   **"Something went wrong"** before Paddle even opens. `https://localhost/` is also
   accepted for sandbox testing (docs: "If you don't have one, enter https://localhost/").
2. **Webhook destination — DONE (verified 2026-08-17 via the Paddle API):**
   `ntfset_01m05htpgfq0qmcvb0er6byrsx` now posts to
   `https://license.kasir.mu/api/v1/paddle/webhook` (the production custom
   domain for the unified auth+sync service). If it ever regresses: Paddle (sandbox) →
   **Developer tools → Notifications** → edit destination `ntfset_01m05htpgfq0qmcvb0er6byrsx` →
   **Endpoint URL** → the `license.kasir.mu` URL → Save. While in that same edit
   screen, copy the **Endpoint secret** into §1 #3 — it is shown once and never returned by any API.

---

## 2. Full env block (paste-ready)

```ini
# ── Midtrans (Indonesia) — REQUIRED at boot (fail-fast gates) ────────
MIDTRANS_SERVER_KEY=<Mid-server-… production / SB-Mid-server-… sandbox>
# Canonical amounts (yearly = 10x monthly). Checkout refuses a mapped
# amount disagreeing with the published price book (400, fail-safe), so
# a stale map cannot bill the wrong amount. Drop the restaurant_starter
# pair if the bundle is not live.
MIDTRANS_PRICE_TIERS=49000:plus:month,490000:plus:year,75000:plus:month:restaurant_starter,750000:plus:year:restaurant_starter,99000:pro:month,990000:pro:year,399000:premium:month,3990000:premium:year
# MIDTRANS_SNAP_URL=https://app.sandbox.midtrans.com  # sandbox only

# ── Paddle — declared disabled mode for the ID-only beta ─────────────
# Unset PADDLE_ENABLED means ENABLED (boot then requires the secret +
# real pri_… tiers). Set false explicitly; no secret/tiers needed and
# the webhook answers 503 paddle is disabled. A tier map that IS set
# must still parse even when disabled (non-pri_ keys are fatal).
PADDLE_ENABLED=false
# Enablement only (copy real pri_… ids from Catalog → Products → Prices;
# never paste pro_… product ids — the parser rejects them at boot):
# PADDLE_WEBHOOK_SECRET=
# PADDLE_PRICE_TIERS=pri_<plus-monthly>:plus:month,pri_<plus-yearly>:plus:year,pri_<pro-monthly>:pro:month,pri_<pro-yearly>:pro:year,pri_<premium-monthly>:premium:month,pri_<premium-yearly>:premium:year
# PADDLE_API_URL=https://sandbox-api.paddle.com
# PADDLE_API_KEY=

# ── SMTP (Brevo) — required once OZ_SMTP_HOST is set ─────────────────
OZ_SMTP_HOST=smtp-relay.brevo.com
OZ_SMTP_PORT=587            # or 465 (implicit TLS) — both supported
OZ_SMTP_USER=<copy from §1 #1>
OZ_SMTP_PASSWORD=<copy from Brevo → SMTP & API → SMTP key (Master Password)>
OZ_SMTP_FROM=<verified-sender-address>   # must be verified in Brevo Sender Identity first

# ── Optional (defaults are fine) ─────────────────────────────────────
# OZ_DISCORD_WEBHOOK=            # support-contact target (Discord channel webhook); unset → /contact 503s
# OZ_WEB_ALLOWED_ORIGINS=        # unset = defaults already include the deployed site origin
# OZ_WEB_SESSION_TTL=24h         # web session lifetime (Go duration); must be positive and within the 30-day absolute cap — invalid fails boot in production, sliding refresh never extends past 30 days from issuance
# STRIPE_PRO_PRICE_IDS=price_…   # cloud sync Pro grant allowlist (comma-separated price_ ids); empty/unset = fail-closed, Stripe subscription events grant nothing (downgrades still apply); checkout alone never grants
# PADDLE_WEBHOOK_MAX_AGE=5m      # replay window for webhook ts (accepted 1m-1h, otherwise 5m)
# OZ_HEALTH_SMTP_MAX_FAILS=3     # container healthcheck: fail after N consecutive smtp.verified:false
# OZ_HEALTH_PADDLE_MAX_FAILS=3   # container healthcheck: fail after N consecutive paddle.secret_configured:false
```

Notes:
- **Paddle enablement (later):** remove/true `PADDLE_ENABLED`, set the endpoint
  secret, and fill `PADDLE_PRICE_TIERS` with real `pri_…` price ids copied from
  Catalog → Products → Prices (never `pro_…` product ids). Sandbox vs live:
  `PADDLE_API_URL=https://sandbox-api.paddle.com` + sandbox key/ids first, then
  swap to `https://api.paddle.com`, a `pdl_live_…` key, and live `pri_…` ids.
- `OZ_LICENSE_PRIVATE_KEY` is already set — leave it untouched.
- Do **not** set `OZ_SMTP_STARTTLS` / `OZ_SMTP_IMPLICIT_TLS` — they are not read by the
  code; the transport is chosen by `OZ_SMTP_PORT` alone (465, including `0465`/padded
  canonicalised, = implicit TLS; other valid ports = STARTTLS; a non-decimal or
  out-of-range port is refused, and boot fails when `OZ_SMTP_HOST` is set).

---

## 3. Apply order (do this before the next deploy)

1. **Midtrans gates** (unconditional boot requirements): copy
   `MIDTRANS_SERVER_KEY` and the canonical `MIDTRANS_PRICE_TIERS` (§2) into the
   `license-server-secrets` secret group (Northflank → project → **Secrets** →
   `license-server-secrets` → Add secrets). Set the Midtrans webhook
   notification URL to `https://license.kasir.mu/api/v1/midtrans/webhook`.
2. **Paddle disabled mode**: set `PADDLE_ENABLED=false` in the same secret
   group. (§1b dashboard actions and the endpoint secret are enablement-only.)
3. **Verify the Brevo sender** (blocking for SMTP):
   - Brevo → **Sender Identity** → verify the maintainer sender address.
4. **SMTP vars**: add `OZ_SMTP_HOST`, `OZ_SMTP_PORT`, `OZ_SMTP_USER` (§1 #1),
   `OZ_SMTP_PASSWORD`, `OZ_SMTP_FROM` to the same secret group.
5. **Optional extras**: `OZ_DISCORD_WEBHOOK`, session TTL / health max-fails overrides.
   Skip → defaults.
6. **Attach + redeploy**: confirm the secret group is linked to the service, then trigger
   the deploy (or restart) that ships the new image.
7. **Verify** (§4) — do not stop at a green deploy; the gates are *status*, so confirm
   the payload too.

> Env changes take effect on the next service redeploy/restart — there is no hot reload.
> If the deploy fails to boot, `/api/health` will 503 and Northflank will show the
> failing readiness probe; check the container logs for the fail-fast message naming the
> missing variable.

---

## 4. Post-deploy verification

```bash
B=https://license.kasir.mu

# 1. Gate statuses — expect all true (probe is cached ~60s after boot)
curl -sS "$B/api/health"

# 2. SMTP end-to-end — a real OTP email must land (check the inbox; also
#    confirms Brevo accepts the verified sender)
curl -sS -X POST "$B/api/v1/web/request-otp" \
  -H "Content-Type: application/json" -d '{"email":"you@gmail.com"}'

# 3. Paddle webhook — in declared disabled mode this answers
#    503 paddle is disabled (expected, not a failure). When Paddle is
#    enabled, a bogus body instead fails with 401 (signature check),
#    proving PADDLE_WEBHOOK_SECRET is loaded
curl -sS -X POST "$B/api/v1/paddle/webhook" \
  -H "Content-Type: application/json" -d '{}'

# 4. Midtrans health — /api/health midtrans block must report
#    server_key_configured:true, price_tiers_configured:true.
#    (Paddle test notification applies at enablement only, §1b.)
```

| Check | Pass condition |
|---|---|
| `/api/health` | `"smtp":{"configured":true,"verified":true}`, `"midtrans":{"server_key_configured":true,"price_tiers_configured":true,"price_tiers_mappings":8}` (6 without the bundle pair), `"paddle":{"enabled":false,...,"error":""}` in disabled mode, `"rsa":{"configured":true}` |
| `request-otp` | `200` and a real 6-digit code email arrives (not spam) |
| `paddle/webhook` | `503 paddle is disabled` in disabled mode (expected); `401` once enabled — secret loaded, signature verified |
| Midtrans webhook | signed test notification provisions; unsigned answers `401` and creates nothing |

Then wire the alerting from `uptime-monitor.md` (`"verified":false` keyword monitor) so
a broken relay or rotated secret pages someone.

---

## 5. Remaining go-live items outside Northflank (pointers)

- **Website secrets** (enablement-era Paddle items below are not ID-beta
  blockers; GitHub Actions → Settings → Secrets, consumed by `website.yml`
  and baked at build time): `PUBLIC_LICENSE_API_URL` (the `code.run` URL),
  `PUBLIC_PADDLE_CLIENT_TOKEN` — **DONE (2026-08-17): minted via `POST /client-tokens`
  with the sandbox API key and set as a GH secret** (id `ctkn_01m07k8eyefpfbp3e3bf35qzvv`;
  dashboard path if ever regenerated: Paddle (sandbox) → **Developer tools →
  Authentication → Client-side tokens** → New — sandbox tokens start `test_`),
  `PUBLIC_PADDLE_ENVIRONMENT=sandbox`. The runtime override lives in `website/wrangler.toml` → `[vars] LICENSE_API_URL`, but only the canonical origin `https://license.kasir.mu` (optional trailing slash) is honoured. Any other host, scheme, port, path, query, fragment, or userinfo fails closed without fetching; moving the licence host therefore requires a Worker code change, not a variable edit.
- **Paddle sandbox checkout** (enablement only) is unblocked by the **default
  payment link** — checklist step in §1b #1.
- **Domain + SPF/DKIM/DMARC** is the real inbox-not-spam fix for `kasir.mu`
  (see `DEPLOY.md` §7).
- **Auto-deploy wiring — LIVE.** A push to **`main`** deploys via `dev-ci.yml#northflank-deploy` (`dev-ci.yml:2677`): the job is gated (`dev-ci.yml:2767`) on `push`/`workflow_dispatch` to `refs/heads/main` and consumes `secrets.NORTHFLANK_API_TOKEN` (`dev-ci.yml:2780`), with the project/service ids held on the Northflank side (see runbook §8.5). The retired `deploy.yml` ships as `.github/workflows/attic/deploy.yml.bak`. So land code on `main` and the backend ships itself; the Northflank **Redeploy** button is only needed for **env-only** changes (the §2/§3 secret-group vars — no hot reload), as §3 already says.

> last audited 08-12-26 by docs-auditor

- [ ] Pilot schema freeze (ADR-79 G6.1): this deploy carries no cloud PG schema change.
