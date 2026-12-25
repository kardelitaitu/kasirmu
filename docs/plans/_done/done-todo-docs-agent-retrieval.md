# todo-docs-agent-retrieval — make the documentation system cheap for autonomous agents

Status: DONE 2026-12-25 — all phases landed; acceptance commands below ran and passed. Owner: Muse session with Raden Mas Adikara.

## Problem (measured 2026-12-25)

The four-class taxonomy (CLAIMS / IN FLIGHT / RECORDS / GENERATED) and its
gates make autonomous coding *safe*. Retrieval is the cost: 875 markdown
files under `docs/` (569 records, 159 claims, 92 plans, 52 specs), no
machine-readable index, ~753k chars before the first H1 across claim files,
and behavioural claims encoded in ignored tests with no CI home
(`platform/sync/tests/pg_integration.rs`, 3 tests — found drifted from the
transport schema on 2026-12-25 precisely because nothing ran it).

## Phase 1 — machine-readable doc index (additive, do first)

- Generator `scripts/dev/generate-docs-index.mjs` scans `docs/**/*.md`,
  emits `docs/index.json`: path, class, title (first H1, else first
  heading, else filename), headings (H1/H2), line count, lifecycle token
  for plans, audit date when a stamp carries one.
- Deterministic output (sorted paths, stable JSON) so `--check` can gate
  drift in CI, same pattern as `generate-records-index.mjs`.
- AGENTS.md gains one retrieval line: search `docs/index.json` before
  grepping the tree.
- Acceptance: `node scripts/dev/generate-docs-index.mjs --check` exits 0;
  regenerating twice produces identical bytes; index covers every tracked
  `docs/**/*.md`.

## Phase 3 — executable claims (do second)

- Postgres service job in dev-ci running the pg_integration suite,
  path-gated to platform/sync.
- Remaining ~10 ignored tests (keyring, D-Bus, Python crypto, hangs) get
  dated exemptions recorded here, not jobs.
- Acceptance: pg_integration runs in CI on sync changes; zero ignored
  behavioural suites without a job or a dated exemption.

## Phase 2 — stamp compression (only if still needed after re-measure)

- Claim files carry a one-line stamp pointer; full stamp text relocates to
  the audit record. Script-measured candidates, one file per commit,
  dead-refs check after each. Evidence relocated, never deleted.
- Risk: inbound line-pinned citations. Mitigation above; skip if Phase 1
  retrieval makes stamps cheap to skip.

## Explicitly not doing

Rewriting docs, new taxonomy, embeddings/vector DB. Structure is right;
this is retrieval + execution only.

## Rollback

Phase 1: delete generator + index + AGENTS line. Phase 3: remove CI job.

## Completion record (2026-12-25)

- Phase 1: `87df162d6` — generator + `docs/index.json` + AGENTS.md retrieval
  line; deterministic (identical SHA across generations), `--check` green,
  CI freshness step added in `48e85e9fe`.
- Phase 3: `48e85e9fe` — pg_integration runs in cargo-nextest shard 1
  against the Postgres service. Remaining ignored tests are dated
  exemptions, not jobs: macOS keyring (security_tests), D-Bus secret
  service (linux_tests x4), Python cryptography (signature_roundtrip x2),
  child probe (credential_storage_form), TENANT-UNIQUE-01 known-red
  (migrations_tests, owner ruling 2026-12-22), redis connect hang
  (redis_backend_tests). Each carries its reason in the #[ignore] message.
- Phase 2: batches `04b4a82a0`..`2d3f3d04e` — 129 claim files, ~560k chars
  of audit stamps relocated verbatim to `docs/records/audits/*-audit-stamps.md`,
  one-line pointers left behind. Pinned batch recomputed live citations;
  `check-cite-lines.py` green (0 drifted), record pins untouched.
  Verified: zero claim files with >1500 chars before the H1.
- Forward rule: new audit stamps are one-line pointers to a record, never
  multi-paragraph blocks before the H1.
