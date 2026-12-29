---
num: 79
area: architecture
title: "ADR-79: Phase 0 gate rulings G5-G8 and ARCH-01 - formats versioned, pilot platform declared"
status: ACCEPTED (2026-12-25) - owner rulings; implementation slices follow, none claimed done here
---

# ADR-79: Phase 0 gate rulings G5-G8 and ARCH-01 - formats versioned, pilot platform declared

**Status:** ACCEPTED (2026-12-25) - owner rulings; implementation slices follow, none claimed done here
**Date:** 2026-12-25
**Owner:** the owner (rulings); implementing lanes own their slices
**Related:** ADR-69 (ARCH-01 cloud drain), `docs/plans/_backlog/plan-arch01-cloud-drain.md`,
`docs/operations/upgrade-and-rollback-procedure.md`, `docs/operations/rls-cutover.md`
**Tags:** phase-0, beta, pilot, credential-envelope, kasirpkg, postgres, updater, platform, plugin-signing

---

## 1. Context

The Phase 0 ruling queue (G5-G8) put eleven format, upgrade, platform and trust
questions to the owner before beta installs accumulate state that makes each
answer a fleet migration instead of a slice. The evidence base, in brief: the
credential envelope is exactly `nonce(12)+payload+tag(16)` with no key-id or
version, so a rewrap sweep is unsurveyable; a backup restored without the
per-install keychain entry leaves credential families unreadable; `kasirpkg`
is `FORMAT_VERSION=2` and refuses other versions, with roles not an exported
arm; PostgreSQL has a single generated init and no incremental migration
series, so a live upgrade is regen/cutover plus manual RLS; the desktop
updater's pre-update snapshot is unreachable (UPDR-01) and naive wiring would
destroy post-update data; the release pipeline can produce unsigned or
Gatekeeper-blocked desktop builds and an optionally-signed Android build;
iOS has no live workflow and no committed `gen/apple/` scaffold; the CLI has
no release artifact; and plugin signature verification is opt-in per install,
so with no `KASIRMU_PLUGIN_PUBLIC_KEY` unsigned plugins load.

ARCH-01 (ADR-69: the cloud owns the drain) left three implementation
questions and the backfill question open. This record answers all of the
above in one place. It is a decision record: **nothing below is implemented
by this ADR**, and each ruling names the timing that makes it blocking.

## 2. Decisions

### G5 - Credential envelope, machine move, kasirpkg

- **G5.1 Envelope v2 (option A).** The credential envelope gains a
  key-id/version prefix now, before beta installs accumulate credentials.
  Readers accept v1 and v2; writers write v2 only. The rewrap of existing
  v1 envelopes is a resumable, surveyable sweep - surveyability is the point
  of the prefix. Keeping v1 and accepting unsurveyable rotation (B) and
  per-family columns (C) are rejected.
- **G5.2 Machine-move recovery (option A).** An exportable recovery bundle:
  the install key wrapped under an operator passphrase, plus a restore
  rehearsal on a different machine. The rehearsal is a pilot-entry
  requirement (Phase 1 exit), not a documentation exercise. Manual
  re-entry of all credentials (B) and cloud escrow (C) are rejected.
- **G5.3 kasirpkg v3 (option A).** `kasirpkg` moves to format v3 carrying
  roles; readers accept v2 and v3, writers write v3, and the PostgreSQL
  twin lands in the same slice. This lands before merchants exchange
  packages or role definitions ship. Staying on v2 with manual roles (B)
  and a v3 that refuses v2 (C) are rejected.

### G6 - PostgreSQL upgrade and updater rollback

- **G6.1 Incremental PG migrations, pilot schema frozen meanwhile
  (option A, with C declared as the interim).** The target is an
  incremental PostgreSQL migration series generated from SQLite registry
  deltas, replacing regen/cutover per schema change. Until that series
  exists, the pilot cloud schema is **declared frozen**: no cloud schema
  change ships to the pilot cohort, because the only upgrade path today is
  a cutover. The incremental series is blocking at the first post-beta
  cloud schema change; the freeze declaration is what makes the pilot
  honest in the meantime. Regen/cutover as the standing mechanism (B) is
  rejected.
#### G6.2 Downgrade guard

- **Landed `79cdf0a89`, 2026-12-25.** The forward-migration guard refuses an unknown migration id dated **at or after** this build's newest (not merely after), in both `check_not_forward_migrated` and the `validate_candidate` recovery twin (`NewerThanThisBuild`); a same-day newer release is refused at boot and at restore. Known same-date ids and older/unparseable legacy ids keep tolerance.
- **G6.3 Updater snapshot/rollback (option A).** The pre-update snapshot
  (UPDR-01) is wired with a success discriminator: restore happens only on
  a failed update, never over post-update sales. A rehearsed drill that
  preserves post-update sales is required before the pilot cohort takes
  updates. Manual operator restore as the mechanism (B) and no snapshot
  (C) are rejected.

### G7 - Platform matrix for beta and pilot

- **G7.1 iOS is out for beta (option A).** No iOS/iPad build, TestFlight
  track or support promise exists for the beta. Repository docs that
  promised or implied one are corrected by the commit that lands this ADR;
  the iOS guides remain as revival documentation under an explicit
  out-for-beta banner. Website claims are the website lane's to remove and
  are listed in the landing report, not edited here. Reviving the iOS
  workflow for beta (B) is rejected. This narrows ADR-53's years-1-3
  platform horizon for the beta; it does not rewrite that record.
- **G7.2 Signing is a pilot-entry gate (option A).** Signed and notarized
  Windows/macOS builds and a signed Android build are required before
  pilot installs on merchant machines. An unsigned pilot with documented
  warnings (B) is rejected: a Gatekeeper block or SmartScreen warning on a
  merchant's till is a support incident, not a caveat.
- **G7.3 Android distribution declared (option A).** Pilot Android
  distribution is a signed APK via sideload or a closed track, declared as
  such wherever installation is described. Play Store distribution (B) is
  not a pilot requirement.
- **G7.4 CLI is internal-only for beta (option A).** No CLI release
  artifact is published for the beta and the CLI is not promised
  externally; it remains an internal tool. Shipping an unsigned artifact
  with checksums (B) or a signed artifact (C) is deferred until the CLI is
  promised to anyone outside the project.

### G8 - Plugin signing

- **G8.1 Signing required for non-bundled plugins (option A).** Any plugin
  that is not bundled/first-party must carry a valid signature to load;
  unsigned plugins load only in an explicit dev mode. The slice includes
  the default flip, the dev-mode flag, and signing (or dev-mode-gating) the
  example plugin. Opt-in verification staying as the trust model (B) and a
  registry plus CRL now (C) are rejected; B would only have been acceptable
  with plugins declared first-party/local-only for the pilot, and the owner
  chose the stronger default instead. This is blocking before any
  third-party or merchant-distributed plugin exists.

### ARCH-01 - drain implementation rulings (extends ADR-69)

- **D-A(ii) Enrich the producer.** The queued payload is enriched at the
  producing terminal so the cloud materializer receives everything it
  needs; the materializer does not reconstruct missing sale facts
  server-side.
- **D-B Materialize on PostgreSQL only.** Drain materialization targets
  the cloud PostgreSQL store. No SQLite/local materialization twin is
  built for the pilot.
- **D-C Refund before sale is retryable.** A queued refund/void that
  arrives before its sale has materialized is a retryable outcome - it is
  deferred and retried, never dropped and never permanently refused for
  arriving early.
- **Backfill: none for the pilot.** Historical `offline_queue` rows are
  not backfilled into the revenue tables for the pilot (confirming
  ADR-69 section 5 as a ruling, not an open question). Any later backfill
  is a separate decision with its own double-count evidence.
- **Sequencing:** ARCH-01 slices 2-4 land post-freeze. This record does
  not move them into the freeze window.

## 3. Consequences

- Beta installs may accumulate credentials, packages and queued sales only
  under formats that can be surveyed, exchanged and drained: envelope v2,
  kasirpkg v3 and the ARCH-01 drain are the preconditions, in that order of
  accumulation risk.
- The pilot has a declared shape: signed desktop builds, signed Android
  sideload/closed track, no iOS, no CLI artifact, frozen cloud schema,
  rehearsed machine-move restore and updater rollback drill. Anything
  outside that shape is not a pilot promise and must not be written as one
  in repo docs or on the website.
- Plugin trust flips from opt-in to required for non-bundled code; the
  example plugin and any local plugin workflow need the dev-mode path
  before the flip lands, or they break loudly - which is the intent.
- Each ruling is implemented by its own slice with its own tests; this ADR
  closes the decision, not the work. Findings tied to these gates stay open
  until their slice lands and is proven.

## 4. Clarifying decisions (2026-12-25, delegated by owner)

The owner delegated two tensions the documentation audit flagged against this
ADR ("you decide it", 2026-12-25). Decided here, correction-forward; the
rulings above stand as written.

### D-CLI - G7.4 stands; `cli-package` becomes internal-only

G7.4 rejected shipping an unsigned CLI artifact with checksums (option B)
for the beta. The `cli-package` job that landed afterwards did exactly
that: unsigned `kasir` archives attached to the published release, with the
publish inventory hard-requiring 3 archives + 3 checksums. That is
reversed. **No CLI archive is attached to a published release, listed in
release notes, or promised to merchants.** The job is retained only as an
internal recovery-tool build: it uploads `internal-cli-*` workflow
artifacts (collaborator-visible, 30-day retention) so support can reach a
`kasir` binary when a GUI will not start, without a merchant-facing
download. `release-publish` neither needs it nor downloads it, and its
inventory/attached-asset gates now fail if any `kasir-*` archive reaches
the release - the absence is enforced, not conventional. Rationale: an
unsigned binary on the public release page is a merchant promise and a
trust-boundary downgrade beside signed installers, for a tool whose
contract (exit codes, JSON lanes) is still hardening; internal availability
preserves the recovery value at none of that risk. Revisit only when the
CLI is promised externally, with signing (G7.4 option C) decided then.

### D-PLATFORM - pilot platform matrix, canonical

Built, published, supported and pilot-promised are four different verbs;
docs must not conflate them. Canonical matrix for beta/pilot:

| Platform | Built | Published | Pilot-promised | Notes |
|---|---|---|---|---|
| Windows 10/11 desktop | yes | signed installer + updater | **yes** | production-ready; signing is a pilot-entry gate (G7.2) |
| macOS desktop (universal) | yes | signed+notarized installer + updater | **yes** | pilot platform, not "coming soon"; notarization gate G7.2 |
| Android tablet | yes | signed APK, sideload or closed track | **yes** | G7.3; not Play Store, not phone-first |
| Linux desktop | yes | AppImage/.deb + updater keys | **no** | developer/operator platform; published for operators, no pilot installs, no merchant support promise |
| iOS/iPad | no | no | **no** | out for beta (G7.1) |
| `kasir` CLI | yes | **no** (internal workflow artifact only) | **no** | D-CLI above |

Rationale: G7.2/G7.3 already named Windows, macOS and Android as the
signed pilot shape; the "coming soon"/omitted/development labels for macOS
and Android contradicted the signing gates built for them. Linux was never
ruled in or out; it stays built and published because operators and
developers use it and the updater/inventory machinery already carries it,
but it is not promised to pilot merchants - no signing gate, no hardware
validation claim, no support commitment. Any doc or website line implying
Linux or iOS pilot support, or macOS/Android absence, is drift against
this table.

### Amendment 2026-12-29 - narrow G7.2 exception: unsigned dev-builds prerelease

Owner ruling 2026-12-29. G7.2 stands for every versioned and pilot
release: signed (and, on macOS, notarized) installers remain a
pilot-entry gate, and an unsigned pilot build for merchants is still
rejected. One narrow exception is created for testing only: unsigned
kasir.mu desktop app builds and the Android tablet debug APK
(debug-key signed, sideload-only) from the manual, non-mandatory
`desktop-package-dev.yml` workflow (`workflow_dispatch` only, no
pull-request/push trigger, no ruleset required context) may be published
to a single rolling GitHub prerelease tagged `dev-builds`, clearly
labelled unsigned internal test builds, not for merchants or pilot, with
SmartScreen (Windows) and Gatekeeper right-click-open (macOS) warnings
expected, no auto-update, and Linux operator-only. The prerelease is
refreshed only when every platform leg succeeds, and its body names the
built-from commit. This exception does not extend to the `kasir` CLI
(D-CLI unchanged: internal workflow artifact only). The signed Android
APK sideload/closed-track pilot promise (G7.3) is unchanged: the debug
APK is not that APK, is not Play Store distributed, and will not update
over a signed install. Any unsigned desktop installer or debug APK on a
versioned release remains a G7.2/G7.3 violation.
