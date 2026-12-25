# Audit stamps relocated from `docs/decisions/2026-09-09-adr48-timezone-representation.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 48
area: regional
title: ADR #48: Location Timezone Representation & as_of Semantics
status: Accepted (2026-09-09)
---

<!-- Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE, and the most precisely-anchored ADR this campaign has audited — its citations resolve to the line, not merely to the file. The schema claim is exact: `timezone TEXT NOT NULL DEFAULT 'UTC'` sits at line 803 of `crates/kasirmu-core/migrations/20260813_init.sql`, which is precisely the coordinate the document cites, so the decision's central premise — that storage is already IANA-shaped and needs no migration — is verified rather than assumed. The precedent it names for name-to-instant resolution, `resolve_now_in_timezone`, is live at `crates/kasirmu-core/src/export/email_sender.rs:310`, inside the cited range. The tax resolver's `is_live` is at `crates/kasirmu-core/src/db/tax/scopes.rs:932`; the tax module has since become a directory, which is why the flat `tax.rs:819` coordinate no longer resolves literally, but the function is exactly where the decision said it would be. · THE PART WORTH PRAISING IS ITS OWN CORRECTION OF ITS BRIEF. The decision text does not simply assert that four call sites pass a placeholder `as_of`; it explicitly corrects the task brief that claimed nine, showing the grep and the four production sites that CONSTRUCT the placeholder, and then distinguishing them from the resolver's own signature and consumer sites, which are not placeholders and must not be converted. That is the discipline this campaign has been trying to get from documents: a claim examined, found overstated by its own author, and narrowed in place rather than defended. · THE REASONING IS ALSO WORTH THE RECORD IN ITS OWN RIGHT, because it is a design argument that most timezones do not get. Indonesia spans three IANA zones and has never observed DST, so the temptation is a fixed-offset column; the decision rejects it because a fixed offset fossilises a snapshot and would force a data migration on every political decree, whereas an IANA name absorbs the change through tzdata alone. It then separates the three concerns the brief had bundled — STORAGE as an IANA name, DISPLAY as a derived offset, and the EDITOR as a bounded three-item preset with no free text — precisely so that an admin cannot store an unparseable string the resolver would then have to fall back from. Launch-market pragmatism and future-proofing are reconciled explicitly rather than traded off silently. · Left as written: the pre-restructure crate paths throughout, and the four placeholder call sites listed for conversion. Those four are now at `apps/desktop-tauri/` and `apps/mobile-tauri/`, and the file records the conversion as a follow-up rather than claiming it done. · No stamp existed; this is the first. -->

> last audited 29-09-26 by docs-auditor

## 2026-12-25 — re-derived, Implemented confirmed

Preset list, three write boundaries (UTC sentinel, blank=inherit on regional
axis), business_date_in_zone and all four placeholder conversions verified in
tree. Fixed-offset resolution table recorded as implementation note; dead
oz-core/desktop-client paths repointed; section 5 follow-ups closed with
residuals named. Status remains Implemented.
