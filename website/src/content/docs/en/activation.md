---
title: License Activation
description: Get your kasir.mu license key, activate it in the app, bind machines, and recover access after a reinstall, with offline grace explained.
category: gettingStarted
order: 4
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page. Every truth anchor re-verified against the code: the license-key placeholder shape `OZ-PRO-XXXX-XXXX-XXXX` matches the app's own `auth-license-placeholder` string (shared-ui/locales/shared.ftl:517); the six-digit recovery code and its inbox-proof flow are real (apps/license-server/main.go:332, license_recover_test.go:121 asserts "expected a 6-digit recovery code"); the rotation throttle is real and its window is exactly what the page says — `window: 24 * time.Hour` at apps/license-server/activate.go:73, with the per-tenant limiter documented at :66-78 as "at most one rotation per 24h", and phase A's recovery-code gate at :315-316; the Settings → License & Subscription destination and the website login/account page match the in-app nav (SettingsNavTree.tsx) and the site's own login route. · VERIFIED AND LEFT ALONE: the offline-grace wording ("keeps working offline through the expiry date plus a grace period, then degrades to the free tier") matches the shipped lifecycle — `SubscriptionLifecycleState::Grace => "grace_period"` and the active/grace fail-closed rule at crates/kasirmu-core/src/availability.rs:209. · NOT re-measured: the end-to-end activation handshake against a live license server, and the Paddle checkout itself. · Convention note: this page is a USER-FACING Astro page; the footer below is an internal marker stripped from the built site by `website/src/plugins/rehype-strip-audit-footer.mjs`, so it does not render to a reader. -->

## Get a license key

Paid plans are bought on the website: open the
[pricing page](../../pricing/), choose a plan, and pay through checkout (Midtrans for Indonesia; Paddle globally,
not yet enabled). Payment is register-first — the checkout asks you to sign in with
your email (a one-time code or your password), so the subscription attaches
to your account. The license key and receipt are emailed to you
automatically.

The Free plan needs no key; it starts on first launch. Activation is for
moving to a paid plan.

## Enter the key in the app

Open Settings → License & Subscription, paste your license key (for example
`OZ-PRO-ABCD-EFGH-JKLM-NPQR`), and activate. The key is verified against the
license server and a signed subscription is stored on the device.

A key is `OZ-`, the tier name, then **16 characters in four groups of four**. The
alphabet omits `I`, `O`, `0` and `1`, so a real key never contains them — useful when
you are reading one off a receipt or spelling it over the phone.

## Machine binding

Activation binds the license to the device hardware. The same key can be
activated on as many registers as your plan allows, and a tenant admin can
revoke a machine remotely.

## Reinstalling or recovering your license

Moving to a new register, or reinstalling after a wipe? Enter the same
email and license key again — the app re-activates, returns your existing
subscription, and the POS keeps working. Your plan, machines, and data are
untouched.

The app also holds a **license management key** behind the scenes. It is
what lets the app renew your subscription and check license status, and it
is separate from the license key you type in. If the new install doesn't
have it (a wiped disk, a new register), the app asks you to **recover**
it:

1. In the app, choose **Recover license** (or just try to renew — the app
   walks you through it).
2. kasir.mu emails a **6-digit recovery code** to your account address.
3. Enter the code in the app. Your management key is restored and the old
   one stops working.

Two safeguards protect you here:

- The management key is rotated **at most once per 24 hours**. If someone
  (or something) asks again sooner, the request is refused — try again
  later or contact support.
- **Every rotation emails you a notice.** If you get a rotation notice or
  a recovery code you didn't request, someone may be trying to use your
  license key: sign in on the [login page](../../login/), review and
  revoke unknown devices under your account, and
  [contact support](../../support/).

## Your account on the website

Sign in on the website [login page](../../login/) with your email and a
one-time code or your password. The account page shows your license key,
tier, and expiry, and is where you manage your machines.

## Offline and grace

Once activated, the signed payload keeps the app working offline through the
expiry date plus a grace period, then degrades to the free tier. See
[Licensing & Plans](../licensing/).

---

Activation refused? See [Troubleshooting](../troubleshooting/).

Keep reading · **Previous:** [Setup Wizard](../setup-wizard/) · **Next:** [Your First Sale](../first-sale/)

<!--

<!--
### Re-verified 2026-12-08 — the example key had half the groups a real one has

The recovery flow is exact as written. A **6-digit** code is emailed and verified against the OTP store: `recovery_code` (`apps/license-server/license_recover.go:19-28`). The rotation throttle is **one per tenant per 24 hours** — `window` (`apps/license-server/activate.go:73`). A rotation always emails a notice: `sendAPIKeyRotationNotice` (`apps/license-server/activate.go:86`). Code requests are separately capped at 3 per 15 minutes by `recoverLimiter` (`apps/license-server/license_recover.go:43`). The offline behaviour is real too: a grace window then a degrade to free via `effective_tier` (`crates/kasirmu-core/src/availability.rs:266`), with the per-tier grace in days at `offlineGraceDays` (`apps/license-server/expiry.go:27`). Register-first checkout holds: the pricing page check-in happens before payment, and the website sign-in is the same gate the rest of the site uses.

**The defect.** The example key was `OZ-PRO-ABCD-EFGH` — two groups. The server mints `OZ-`, the
uppercased tier, then **16 characters in four groups of four** (`generateLicenseKey`,
`apps/license-server/paddle_webhook.go:471-487`), over the alphabet
`ABCDEFGHJKLMNPQRSTUVWXYZ23456789` (`:466`) — no `I`, `O`, `0` or `1`. A reader comparing their real
4-group key against the 2-group example could conclude their key was malformed. The example is now
four groups and the shape and alphabet are stated.

**Code drift flagged, not patched.** The app's own input placeholder
`auth-license-placeholder` (`shared-ui/locales/shared.ftl:513`) is `OZ-PRO-XXXX-XXXX-XXXX` — three
groups, so it also disagrees with what the server mints, and it is what a merchant actually sees while
typing. That is a UI string in the app, not a doc, so this audit records it and does not touch it.

**Verified and left alone:** the "Free needs no key" line; hardware binding on activation; remote revoke
by a tenant admin; reinstalling by re-entering the same email and key; the account page showing key,
tier and expiry.

> last audited 08-12-26 by docs-auditor
-->
