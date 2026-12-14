---
num: 70
area: auth
title: "ADR-70: PIN length is remembered per device, never asked of the server"
status: ACCEPTED — Option D (remember the last verified length per username on this device)
---

# ADR-70: PIN length is remembered per device, never asked of the server

**Status:** ACCEPTED — Option D (remember the last verified length per username on this device)
**Date:** 2026-12-14
**Recorded against:** branch `0.0.42`
**Tags:** auth, staff, pin, ux, security, tablet, desktop-tauri

---

## 1. Context

### 1.1 The two halves disagreed about how long a PIN is

Create-PIN accepts **4 to 8** digits: `ui/src/features/auth/CreatePinScreen.tsx` sets
`maxLength={PIN_MAX_LENGTH}` (8), slices input at 8, and refuses fewer than 4 with
`auth-create-pin-error-pin-length`.

Every surface that **asks** for a PIN hardcoded four and auto-submitted there:

| Surface | Old rule |
|---|---|
| `ui/src/features/auth/StaffLoginScreen.tsx` | `MAX_PIN_LENGTH = 4`, auto-submit at 4 |
| `ui/src/features/auth/SessionLockScreen.tsx` | same |
| `ui/src/components/FastPINOverlay.tsx` | same |
| `ui/src/features/sales/PriceOverrideModal.tsx` | same, constant declared inside the component |

The bridge and the shells enforce only a **minimum** — `crates/kasirmu-bridge/src/auth.rs`
(`if args.pin.len() < 4`) and `apps/mobile-tauri/src/commands/auth.rs` carry the same
check, and `staff_login_args_long_pin` in `crates/kasirmu-bridge/src/auth_tests.rs`
asserts a 20-character PIN type-checks. There is no maximum at any layer.

### 1.2 The consequence was a hard lockout, not a validation error

An operator who set a six-digit PIN could not sign in, unlock the POS, open the
approval overlay, or approve a price override. The pad accepted four digits, submitted
them, and the server rejected a PIN that was never finished — so **each attempt also
spent one against the rate limiter**, and the correct PIN was unreachable by any
sequence of keypresses.

### 1.3 Why "ask the server how long this PIN is" was not available

STAFF-06 forbids learning anything about an account before the PIN verifies:
`checkUsername` returns a uniform `{ proceed: true }` after a randomised 50–200 ms
delay, and no surface may branch on existence or activation. A length oracle is
strictly more revealing than an existence oracle — it narrows the search space before
a single credential is checked — so a server-reported length was rejected outright
rather than weighed against convenience.

## 2. Decision

**The UI remembers the last PIN length that SUCCEEDED for each username on this
device, and auto-submits only at that length.**

- `ui/src/utils/pin-length.ts` holds the one copy of both numbers (`PIN_MIN_LENGTH = 4`,
  `PIN_MAX_LENGTH = 8`), the submit rule (`shouldAutoSubmit`), the dot count
  (`pinDotCount`) and the stale-hint test (`pinOutgrewExpectation`).
- `ui/src/utils/pin-length-memo.ts` stores `username → length` in `localStorage` under
  `kasirmu-pin-lengths` (max 12 entries, LRU; values validated against the range on
  read; a corrupt or absent store degrades to "unknown", never to a guessed number).
  Keys are normalised `trim().toLowerCase()`.
- `ui/src/components/PinConfirmButton.tsx` is the explicit path: visible from the first
  digit, enabled at `PIN_MIN_LENGTH` and below the remembered length, and it is what
  submits whenever the length is unknown.
- A **rejection clears the remembered length** for that surface. This is deliberate: a
  PIN that grew would otherwise be permanent, because the pad would auto-submit at the
  old length before the new digits could be typed. One spent attempt is the price of
  relearning; without it the stale hint is exactly the lockout this decision removes.
- A **success writes the length**, and only a success: `rememberPinLength` is called
  after the credential verified, so a typo's length is never recorded.

Nothing about the rate limiter, the attempt counters, STAFF-06 or the server's
four-digit minimum changed.

## 3. Consequences

- **The reported lockout is gone.** A six-digit operator types six digits on any of the
  four surfaces and is submitted once, whole.
- **A first sign-in on a device costs one tap.** The pad cannot know the length, shows
  the Confirm button, and auto-submits from the next visit onward. On a shared tablet a
  new operator pays that tap; nothing is inferred about their account.
- **A wrong PIN costs one evade-able tap.** After a rejection the pad stops guessing
  until a length is relearned. This is the conservative direction: an extra tap is
  visible and recoverable, whereas an auto-submit at a stale length is neither.
- **The stored length is per-device and non-authoritative.** It is not a credential, it
  is never sent anywhere, and it cannot be used for anything but timing a submit. It is
  nonetheless pinned in `ui/src/__tests__/storageKeyPins.test.ts` so a rename has to be
  a deliberate edit rather than a silent fallback to the Confirm button.
- **Two surfaces had no maximum before and now share one.** `PriceOverrideModal` gated
  on `pin.length === 0` and its Enter handler accepted any length. It now refuses below
  the minimum, like the other three: a truncated PIN can only be rejected and every
  rejection spends an attempt.

## 4. Alternatives considered

| Option | Why not |
|---|---|
| A — a Confirm button only, never auto-submit | Removes the lockout but adds a tap to every unlock on every device, for every operator, forever. The common case (4 digits, remembered) should stay a zero-tap flow. |
| B — submit at 4, keep accepting to 8 | Worst of both: a six-digit operator submits the first four immediately and burns an attempt per login, which is the original defect with a longer pad. |
| C — the server reports the PIN length after the username step | Reopens the existence oracle STAFF-06 closes, and worse: it narrows a PIN's search space before any credential is checked. |
| D — remember the last verified length per device | Chosen. No server change, no new oracle, and it fixes the installed base without a data migration. |
| F — pin every surface to 4 and force a PIN reset | A security downgrade that cannot un-brick an existing install: the six-digit PIN is already stored, and the asker still cannot know it is six. |
