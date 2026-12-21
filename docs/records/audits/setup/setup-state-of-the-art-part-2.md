## Round 37 — on the tablet: round 34's blocker is closed, and the device found a defect no gate could

The device was connected, so the item every round since 34 deferred — *a terminal completing
first-run against the live server* — was finally measured.

### 1. The deploy works on real hardware

The installed app was `0.0.39`, last updated 2026-09-23 — the pre-deploy artifact from round
34. Rebuilt `0.0.40` as a **debug** build (the wry devtools socket is gated on
`debug_assertions`, so a release APK opens no automation surface at all) and drove it over
`scripts/android-cdp.mjs`.

```
pairing/start  (issued by the TABLET, not from the host)
  badge: "PRAH - FXSF"      qr: true
  wait:  "Waiting for you to claim on your phone"
  err:   ""                 expired: false
```

A live 8-character Crockford code, QR rendered, poll loop running. **Round 34's blocker is
closed on the device it blocked.** A merchant can link an account again.

Four of the five first-run fixes were then read out of the live WebView rather than a test:
the gate explainer, the region disclosure, the version footer, and the tablet opening on **Email
Code** with **QR Pairing:false** — the solo-device default. The wizard button's
`#/mobile-setup` navigation also worked, which is the dead button round 36 fixed.

> **Correction 2026-10-01:** the `#/mobile-setup` destination this round verified working —
> the phone-styled wizard — has since been **retired outright** (`6ad643471`), along with the
> tab that navigated to it. It made no backend calls and could mark a tablet provisioned
> with no store, no owner and no PIN, so the retirement was a repair, not a simplification.
> The measurement above was true when taken; the surface it measured no longer exists. The
> account-linking routes it duplicated live on in `ProvisioningFlow`'s own tabs.

### 2. A defect only a device could find: a message that never loaded

The WebView console, on a fresh install, repeated:

```
[@fluent/react] Error: The id "setup-account-pair-requirement" did not match any messages
```

The message was `= { ' QR pairing needs …' }` — **a value that is nothing but a
placeable**, which the Fluent parser drops. The id then resolved to nothing and every
`<Localized>` using it rendered its children: the English string, on every device, in every
locale, with the Indonesian translation sitting unused in the bundle.

I wrote it that way to keep a leading space, which FTL trims from a plain value. The wizard
audit's own **F5** finding flags this exact anti-pattern — on the file I was editing.

**Four gates passed anyway, and the shape is the point:**

| Gate | What it looks at | Why it passed |
|---|---|---|
| `verify-bundle-parity` | KEY is declared | it was |
| `verify-ftl-orphans` | KEY is referenced | it was |
| `lint-i18n` | parses, asserts named keys | a dropped key is not a named one |
| `i18nBundle` | parses, asserts named keys | same |

All four count or name. None asks whether the corpus *survived parsing*.

Shipped (`931274d29`): the message is plain text with the sentence in its own paragraph, and
`i18nBundle.test.tsx` now asserts **declared-and-parsed** for both `settings` bundles — every
id matched by regex in the source must exist in the bundle the app loads. Proved it fires by
re-injecting the exact original line: *"1 of 950 message(s) declared in settings.ftl (en) did
not survive the Fluent parser … setup-account-pair-requirement"*.

Re-verified on the tablet in the locale it was broken for — Indonesian, set through
`localStorage['kasirmu-locale']`:

```
title: "Siapkan terminal ini"
gate:  "Masih diperlukan sebelum penyiapan selesai:"
qr:    "Pasangkan QR membutuhkan HP kedua yang sudah masuk ke akun Anda."
missing-id warnings: 0
```

### 3. A trap in measuring any of this

**A stale WebView cache masquerades as a build failure.** After reinstalling the fixed APK the
app still served the OLD hashed asset (`index.mobile-DbJU4Zk7.js` against a rebuilt
`QzYPA3PP`) and the Fluent error persisted, which reads exactly like a failed fix. Nothing
was wrong with the build: `adb install -r` keeps app data, and the WebView reused its HTTP
cache. `pm clear` fixed it. The failure mode is convincing precisely because the console
error is real.

### Honest scope

- **Verified, after the follow-up pass:** pairing from the device; **all five** first-run fixes
  (fix 3's auto-refresh was waited out against the server's real 10-minute TTL, not a
  shortened one); the Fluent fix in Indonesian; no console errors; **and the provision
  transaction end to end** — `provisioning-flow` unmounted and the shell routed to login, which
  is only reachable via `onProvisioned()`. Round 33's bounce-back-to-"Create Owner PIN" does
  not reproduce.

- **Verified on a second, deliberate pass** (the first pass was ambiguous — see below): signed
  out through its confirmation dialog, typed `budi`, entered PIN `1234` on the rendered pad,
  and landed on **"Bonjour, Budi Santoso · OWNER"**. That closes the merchant's first real
  action after setup, and subsumes the SQL row read I had failed to pull.

- **Resolved, not a defect:** the `Auth · 3613ms / Sync · 793ms / Pembayaran / Perangkat`
  panel read mid-transition is the shell's post-login system-status readout. It appears
  briefly after login, yields to the workspace picker, and does not reappear on the login
  screen. It is not a dev overlay leaking into a merchant build.

- **Still not verified:** the pairing **claim** leg. `pairing.go:253` also admits an admin key,
  and `OZ_ADMIN_KEY` is in this environment, so it is reachable — but a successful claim
  **writes to production** (it binds a terminal to a tenant), so it is held pending an
  explicit go-ahead rather than assumed.

### Two ways this pass nearly recorded a falsehood

**A submittable form that ignores you.** The first submit tap did nothing — no error, no log,
no re-render. The button sat below the card's scroll fold, so a viewport-relative click landed
on nothing. It reads exactly like a dead submit button; scrolling it into view fixed it.

**A clock I had not measured.** Twice I concluded fix 3 had failed because the pairing code
had not changed after its TTL. It had not — the session was minted at 06:49:30, not the
06:45 I had assumed, so it simply had not expired. Device, host and server clocks were then
measured and agreed to the second, ruling out skew before the timeline was trusted. Both
mistakes share a cause: a conclusion drawn from a partial read.

> **Round 37 ·** on the tablet: round 34's blocker closed, and a defect only hardware found.

---

## Round 38 — a landed change contradicts a decision this document records, and it breaks the tablet specs

Found by bisection, not by reading. The tablet first-run specs started failing; with this audit's
own CSS bands, dev-mock seam and gate all stashed they **still** failed, so the cause is upstream of
everything done here.

### What changed

`185bccb69` (kardelitaitu, 2026-10-01), *"feat(setup): make the provisioning flow a true
three-step wizard"* — +144/−42 in `ProvisioningFlow.tsx`. Each step is now its own screen.

```
provisioning.spec.ts:37  — renders the flow on a terminal that is not provisioned
  Error: element(s) not found
    - waiting for getByTestId('store-type-simple-retail')
```

The store type is no longer rendered on first paint, because a later step's fields no longer
appear until an earlier step is answered.

### Why that is worth stopping on

This audit made the opposite call deliberately and recorded it **above**, at round 30:

> **Deliberately not the store type.** An earlier draft collapsed that too, and the first-run test
> went red because it asserts both store types are offered on load. The test was right and my draft
> was wrong: the store type is a DECISION, and hiding it would mean a merchant cannot see what the
> form is about to ask. Detail can be disclosed progressively; a choice should stay visible. I
> narrowed the change rather than editing the test.

So the draft that was reverted is now the shipped behaviour. A genuine wizard may well be the
better call — but that is a **change of decision**, and nothing records it reversing round 30. The
question left open here was which side moves:

- **keep the wizard** — then the specs must be updated, and the round-30 note must say the decision
  was revisited rather than left standing.
- **restore the decision** — the owner step stays disclosed while the store type stays visible on
  first paint.

**How this settled (2026-10-01, round 26).** The first branch happened, without anyone recording
it as a decision: `980cd6899` updated the specs to walk the wizard through `provision-step-next`,
asserting the store types are *offered* after step 1 rather than *placed* on first paint; and
`4a299f74b` marked the round-30 note SUPERSEDED rather than rewriting it to sound agreed.

So: the wizard stands, the coverage is intact, and the record is now honest about which part of the
old decision survived (**reachability**) and which did not (**placement**). What is still genuinely
open is whether the placement is *intended* — a product call belonging to the flow's owner, which
no commit in this repository claims to have made.


### And the 9.8-minute anomaly, settled

A single spec file was taking **9.8 minutes** where the whole 364-test suite used to take 8. It was
never load: the machine was quiet (CPU 16%, this audit's own build processes killed) and the
slowness survived with this audit's changes removed. It is the failing assertions burning their
full timeout, one after another. The anomaly was this regression, measured.

Round 38's subject, recorded here because the footer below has to stay bare: a landed wizard change
contradicted round 30's store-type decision.

> last audited 30-09-26 by DSH
