---
num: 72
area: ui
title: "ADR-72: A licence verdict names where to act, and the shell opens it in the browser"
status: ACCEPTED — the inactive-licence badge, the workspace notice and the Settings empty state all hand off to the merchant web dashboard
---

# ADR-72: A licence verdict names where to act, and the shell opens it in the browser

**Status:** ACCEPTED — the inactive-licence badge, the workspace notice and the Settings empty state all hand off to the merchant web dashboard
**Date:** 2026-12-15
**Recorded against:** branch `0.0.42`
**Tags:** ui, license, activation, desktop-tauri, tablet, browser-handoff

---

## 1. Context

### 1.1 Three surfaces stated a cause, and none of them offered the cure

A released desktop build with no stored licence shows this sentence at the top of
the shell:

> No license found. Please activate.

It is not an FTL string. It is the **backend's**, set on the release-only arm of
`get_license_status`:

```rust
// crates/kasirmu-bridge/src/license.rs — cfg(not(debug_assertions))
message: Some("No license found. Please activate.".to_string()),
```

Debug builds take the other arm (`is_active: true`, `tier: free`, `message: None`),
which is why the sentence exists only in a shipped binary. The UI renders it in a
non-blocking `<Badge>` (`ui/src/app/AppShell.tsx`, `BootStatusBadges`), repeated at
twelve render sites.

Two other surfaces say the same thing in their own words, and neither could act
either:

| Surface | Copy | Rendered by |
|---|---|---|
| Workspace home notice | `workspace-home-licence-unavailable` | `ui/src/features/workspaces/WorkspaceHome.tsx` |
| Settings → License | `settings-license-not-activated` | `ui/src/features/settings/LicenseSettings.tsx` |

Reading all three is an instruction with nowhere to go: "activate" is named, and no
control in the app activates anything.

### 1.2 Why the app cannot activate, so the fix is a hand-off and not a form

Activation binds a licence to the merchant's **account**. The terminal is the thing
being activated *against*, which means the credential that authorises activation
must not originate on the terminal. The licence API is not a browser surface either:
`license.kasir.mu` serves JSON (`POST /api/v1/license/activate`,
`apps/license-server/main.go:331`), so a browser sent there reads an API error.

The merchant web dashboard is the surface that does this. It already renders the
account's licence key and links the activation guide.

### 1.3 The page shape decided the URL, and the site is path-prefixed only

```
https://ozpos.my.id/{locale}/login?next=/{locale}/account
```

- **Not the bare origin.** The site is locale-prefixed only (`/en/…`, `/id/…`); the
  bare origin 404s.
- **Not `/account` directly.** `website/src/components/AccountView.tsx` renders an
  `anon` state with only a "Sign in" link when there is no session, so a browser that
  has never signed in lands on a placeholder — the same dead end in a new place.
  `AuthForm` honours `?next=` (same-origin paths only, `website/src/lib/safe-next.ts`),
  so signing in continues to the account page that carries the key.
- **Not `license.kasir.mu`.** §1.2.
- **Locale-qualified, never `/undefined/`.** A caller with no locale yet (test helper,
  early boot) must get a real path, so the helper falls back to `en`.

## 2. Decision

**Every in-app surface that reports an inactive licence also offers the hand-off to
the merchant web dashboard, and the target is built in one place.**

- `ui/src/api/browser.ts` gains `dashboardActivationUrl(locale, fallbackLocale = 'en')`
  and `openDashboardActivation(locale)`. It reuses `WEBSITE_ORIGIN` rather than a
  second hardcoded origin, matching every existing outbound link in the app.
- The URL is `{origin}/{locale}/login?next=/{locale}/account` — a sign-in that returns
  to the account page, per §1.3.
- The boot badge becomes a control: `<span role="button" tabIndex={0}>` carrying both
  the backend's sentence and the verb, with `onClick` **and** `onKeyDown` for Enter and
  Space. A `role="button"` span gets neither for free, and this row is reachable
  before login.
- It stays a `<Badge>` so the row keeps its shape and `data-testid="boot-badge-…"` is
  unchanged; `Badge` already spreads `...rest` onto its `<span>`.
- The workspace notice gains a real `<button>`, and Settings' empty state gains a
  `<Button>`. Both are buttons rather than `<a href>` because they run inside the
  WebView, where an anchor navigates the **app** away from its own shell.
- **The `unknown` verdict stays inert.** It means the licence was never asked, so
  there is nothing to activate; the dashboard could only report that it does not know
  either.

## 3. Consequences

- **The three sentences stop being dead ends.** Every place the app says "activate"
  now also says where, and takes the operator there.
- **The device never handles the merchant's credentials.** The browser does the
  sign-in; the shell only opens a URL.
- **One target, three call sites.** A change to the dashboard's login shape is one
  edit in `browser.ts`, and the three surfaces cannot drift apart.
- **The tablet is unaffected at the badge.** `TabletAppShell` has no badge row; it
  gates on `LicenseActivationScreen` directly, which is a different flow (in-app
  entry of a licence key) and unchanged here.
- **Residual: an operator with no browser gets no further.** The hand-off assumes one
  is installed and reachable; the fallback path is `window.open`, which a bare shell
  may also refuse. The badge still states the cause, so the sentence degrades exactly
  as it did before.
- **Residual: the copy is the backend's, in English only.** The sentence is not
  localised, so an Indonesian reader sees English followed by Indonesian. Fixing that
  means moving the message to an FTL key and changing
  `license_tests.rs:616,657`, which asserts the exact string; this ADR does not do it.

## 4. Alternatives considered

| Option | Why not |
|---|---|
| A — add an in-app "Activate" form | Activation is bound to the merchant account; a device-held credential that can activate is exactly what the licence model forbids (§1.2). |
| B — link to `/account` directly | A never-signed-in browser gets the `anon` placeholder, so the click ends on another "Sign in" link. `?next=` is what makes it one hop (§1.3). |
| C — link to the bare origin | The site is path-prefixed only; the bare origin 404s. |
| D — point at `license.kasir.mu` | It is the JSON API, not a page (§1.2). |
| E — open an in-app WebView at the dashboard | The tablet's `wry` build has no multi-window support, and an embedded login would put the merchant's password through the app's own renderer for no benefit. |
| F — make all three surfaces a link, keeping the badge a span | An `<a href>` inside the WebView navigates the app away from its own shell; `openExternalUrl` is the sanctioned route out (it already exists for the update banner, marketplace and product-image links). |
| G — one shared component for all three surfaces | Their DOM differs (badge pill, inline notice, centred empty state) and their conditions differ (boot verdict, subscription state, licence payload). Only the URL and the action are shared, and that is what `browser.ts` now holds. |
