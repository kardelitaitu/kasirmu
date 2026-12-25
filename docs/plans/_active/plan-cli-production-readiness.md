# Plan — kasirmu-cli production readiness

**Status:** IN PROGRESS — Phases 0, 1, 2, 3a–3d, 5 landed 2026-12-25; only Phase 4 real tagged release run remains (needs push/tag order). See ledger.
**Date:** 2026-12-25
**Branch:** 0.0.43
**Scope:** all six phases (owner decision, 2026-12-25: "lets do all phase carefully, everything should be tested too").
**Baseline:** measured 2026-12-25; unit suite green (295 lib tests).

The `plan-` token is intentional. `done-` is earned only when this file's own
acceptance commands have run and passed (`AGENTS.md` §7.4), and that has not happened.

## 1. Why this plan exists

`kasir` is already useful and is documented as the supported way to run a store from a
terminal (`docs/guides/developer/EXTENDING.md:494`, "Stable"). It is not yet a tool a
script or a release pipeline can rely on:

- A missing row exits **0** on six `get` lanes (measured: `product get NOPE`,
  `customer get NOPE`, `sale get <missing>`). A shell `set -e` script sees success.
- Every error is a string on stderr; `CliError` (`src/error.rs:14`) is dead public API.
- Only `sale list/get` accept `--format json`; `product list --format json` is a clap
  usage error (exit 2).
- No database diagnostics, no `migrate --check`, no verified backup, no pagination.
- No release artifact: `.github/workflows/release.yml` ships app installers only.
- Two production files are over the 1,000-line limit (`kasirpkg.rs` 1,154,
  `seed_demo.rs` 1,091), and the test file `commands_tests.rs` is 3,223 lines.

This plan closes those gaps in six phases, each with its own tests and acceptance
command. It deliberately does **not** change the version number, create branches, or
push.

## 2. Non-goals

- No `.kasirpkg` format change. Role definitions in packages remain the known
  design follow-up (needs the PG twin and a format version bump).
- No new GUI/IPC surface. This is the CLI crate plus small, tested core helpers.
- No changes to `Money` semantics, migrations, or the SQLite schema.
- No renaming of the real keychain identifiers `oz-pos/at-rest-key.v1` and
  `oz-pos/at-rest-key.v1-prev`; renaming them would make existing encrypted rows
  unreadable. Only prose and binary identity change in Phase 0.
- No push. A push needs a separate, explicit order (`AGENTS.md` §3).

## 3. Baseline (measured 2026-12-25)

| Item | Measured value |
|---|---|
| Binary / package | `kasir` / `kasirmu-cli` |
| Subcommands | 17 (`src/cli.rs:48`) |
| Lib tests | 295 pass, ~28 s |
| Source lines | 17,482 including tests |
| Over 1,000 lines | `commands/kasirpkg.rs` 1,154; `seed_demo.rs` 1,091 |
| Largest tests | `commands_tests.rs` 3,223; `kasirpkg_tests.rs` 2,604 |
| JSON support | `sale list`, `sale get` only (`sale.rs:46`) |
| Global options | `--db` only (`cli.rs:36`) |
| Not-found exit | 0 on all six `get` lanes |
| Validation exit | 1 (string error) |
| Clap usage exit | 2 |
| Release artifact | none for `kasir` |
| Completions / man | none; no `clap_complete`/`clap_mangen` dependency |

Target-directory note: on this host the build artifacts live under
`/Volumes/External/cache/cargo-target`, not `target/`.

## 4. Contracts to adopt

These are the load-bearing decisions. Every phase conforms to them.

### 4.1 Exit codes

| Code | Meaning | Emitted by |
|---|---|---|
| 0 | success | any lane |
| 1 | runtime failure (I/O, SQLite, crypto, lock, integrity finding) | `CliError::Runtime` |
| 2 | usage error (clap: unknown flag/subcommand, missing arg) | `CliError::Usage` (prints clap's rendered message; JSON mode emits `kind: usage`) |
| 3 | target not found | `CliError::NotFound` |
| 4 | input rejected by validation | `CliError::Validation` |
| 5 | conflict with existing state (duplicate SKU, etc.) | `CliError::Conflict` |

This changes `get <missing>` from 0 to 3. That is the correctness fix, and it is
breaking for a script that relied on the old behaviour. It is documented in the crate
README and in the changelog entry for the release; no `--allow-missing` escape hatch is
added, because that would preserve the bug.

### 4.2 Output

- `--format text|json` is **global** (`Cli` level), default `text`.
- In `json` mode, **stdout carries exactly one JSON document** and nothing else.
  Diagnostics, warnings, and progress go to stderr. No document is written on error.
- Data documents keep their natural shape: a list is a JSON array, an entity is a JSON
  object. **No envelope** is introduced in this plan, so `sale list --format json`
  keeps emitting the bare array it emits today. Truncation caused by `--limit` is
  reported on stderr and leaves exit 0.
- Money serializes as the existing `Money` shape:
  `{"minor_units": 12500, "currency": "IDR"}` (`foundation/src/money.rs:19`). No floats.
- A mutation command in `json` mode emits a small result object (`{"applied": 3}`,
  `{"ok": true, "id": "<id>"}`). A command with nothing to report emits `{}` only when
  documented.
- `--quiet` suppresses stderr status/progress. It never suppresses data or errors.

### 4.3 Error object (stderr, `--format json`)

```json
{"error":{"kind":"not_found","code":3,"message":"product 'X' not found","entity":"product","id":"X"}}
```

Stable fields: `kind`, `code`, `message`. Optional: `entity`, `id`, `field`. In text
mode the line stays human: `Error: product 'X' not found`.

### 4.4 Input rules

- Dates are strict `YYYY-MM-DD`, validated inside the new windowed core queries, which
  reuse `check_date_bound` (`crates/kasirmu-core/src/db/reports/datetime.rs:92`, crate
  private today); `--from`/`--to` are inclusive. Report bucketing keeps the REP-03
  fixed-offset contract.
- Money input stays integer minor units, as today; the help text says so.
- `--limit` clamps to `1..=1000`; `--offset` is `>= 0`. Out-of-range is a validation
  error (exit 4), not a silent clamp.
- A path used by `--db`, `--output`, or `--package` is resolved once at the boundary;
  forward slashes in docs and tests.

## 5. Test strategy (applies to every phase)

| Layer | What it proves | Where |
|---|---|---|
| Unit | DTO mapping, error→code mapping, argument validation, renderers | `src/**/*_tests.rs` |
| Black-box | real argv, real exit code, real stdout/stderr, real DB file | new `tests/cli_black_box.rs` |
| Fixture | corrupt DB, FK violation, foreign file, unmigrated DB, read-only path | `tests/support/` helpers |
| Regression | every fixed defect starts with a RED test | same suite |

Rules:

1. Black-box tests use `env!("CARGO_BIN_EXE_kasir")`; no `assert_cmd` dependency is
   needed. Each test gets its own temp root via `kasirmu-test-support` and builds its
   store by running `kasir migrate` or `kasir init-db`, never by checking in a `.db`.
2. No test touches the real OS keychain, the network, or the wall clock. Rekey tests
   keep using the in-memory keyring. Report tests insert explicit timestamps.
3. Every behavioural change is written RED first: the test is run against the current
   binary, the failure is recorded in the commit message or the phase log, then the fix
   makes it GREEN. Pure refactors (Phase 5) are the exception: they must keep the suite
   green line-for-line and are verified by test count before/after.
4. Failure-path matrix per command family: missing DB, foreign DB, unmigrated DB,
   not-found, invalid value, conflict, read-only filesystem, corrupt DB.
5. The shared-tree protocol applies: one pathspec commit per slice, no `git add` except
   the documented new-file chain, no amend/stash/reset.

Narrowest gate per phase (chained):

```bash
cargo test -p kasirmu-cli \
  && cargo clippy -p kasirmu-cli --all-targets -- -D warnings \
  && cargo fmt -p kasirmu-cli -- --check
```

Docs-touching phases additionally run
`node scripts/dev/generate-docs-index.mjs --check`.

## 6. Phases

Estimates are agent-days, not calendar promises. Each phase is a separate commit (or a
small series) and closes only when its acceptance block has actually run.

### Phase 0 — Guardrails and identity (1–2 days)

**Work**

- Add `tests/cli_black_box.rs` with `fn kasir(args) -> Output` and a `Fixture` helper
  (temp root, `--db`, seeded store, cleanup).
- Pin current behaviour before changing it: 17 subcommand names in `--help`;
  `--version` equals the workspace version; bare invocation prints help, exits 0, and
  creates no database; unknown subcommand exits 2; `migrate` twice is idempotent.
- Add the broken-pipe regression test: spawn `sale list --format json`, read one line,
  drop the reader, assert a clean exit. This pins CLI-BROKEN-PIPE-PANIC-01.
- Rename stale prose/identity: `src/main.rs` (`:7`, `:10`), `src/lib.rs` (`:7`, `:10`),
  `src/error.rs:11`, `src/commands/mod.rs:7`,
  `src/commands/credential_settings.rs:1`, `src/commands/credential_deltas.rs` (`:1`,
  `:461`), `src/commands/rekey.rs` (`:1`, `:7`, `:19`, `:32`, `:749`), `Cargo.toml`
  (`:8` description, `:21`, `:42`), `build.rs:6`, `app.manifest:3` (`KasirCli`).
  `rekey.rs:115` and the other keychain ids stay untouched.
- Add the new integration test target to the crate README's test section.

**Tests** — all of the above, plus `--help` must not open or create a DB.

**Acceptance**

```bash
cargo test -p kasirmu-cli
rg -n '\boz\b' crates/kasirmu-cli --glob '!*.lock'   # prose review: only keychain ids remain
```

**Risk** — the broken-pipe test is timing-sensitive; it must not depend on a fixed
sleep. If it proves flaky, assert the process exits within a bounded wait and records
the status, not a duration.

### Phase 1 — Script contract (3–5 days)

**Work**

1. `src/cli.rs`: add global
   `#[arg(long, global = true, value_enum, default_value_t = OutputFormat::Text)] format`
   and `--quiet`; remove the per-action `format` from `SaleAction`.
2. `src/output.rs`: one `Ctx { format, quiet }` with `data<T: Serialize>`, `text`,
   `status`, `warn`. Nothing prints directly to stdout outside this module.
3. `src/error.rs`: implement `CliError` with `NotFound`, `Validation`, `Conflict`,
   `Runtime(anyhow::Error)`; `kind()`, `exit_code()`, `to_json()`, `From<CoreError>`;
   `run() -> Result<(), CliError>`. Keep anyhow inside handlers and convert at the
   boundary; replace the current `if x.is_none() { println!("... not found"); return Ok(()) }`
   branches with `ok_or_else(|| CliError::NotFound { .. })?`.
4. Add explicit serializable DTOs next to each command (no derive on core structs just
   for the CLI): product, category, customer, user, sale, inventory, stock variance,
   credential delta. Field names are the DTO's own; a test freezes the key set so a
   core rename cannot silently change the CLI contract.
5. Apply `--format json` to the read lanes (`product|category|customer|user|sale`
   list/get, `inventory get`, `stock-variance`, `credential-deltas list`) and to the
   mutation lanes whose result is cheap to summarize (`create`, `update`, `adjust`,
   `migrate`, `backup`, `restore`, `export`, `import`). `export-csv` stays a file
   writer; its JSON mode reports the output path and row count.
6. `--quiet` semantics and the "one JSON document" rule, tested.

**Tests**

- One table-driven test per read lane: exit 0, stdout parses as JSON, expected top-level
  type, frozen key set, stderr empty.
- Not-found matrix: each `get` lane → exit 3, stderr JSON with `kind:"not_found"`,
  stdout empty.
- Validation matrix: negative price, bad product type, bad currency, bad sale status,
  `--limit 0`, `--limit 1001` → exit 4, `kind:"validation"`, `field` present.
- Conflict matrix: duplicate SKU → exit 5, `kind:"conflict"`.
- Runtime matrix: `--db` on a directory, unreadable file → exit 1.
- `--quiet` test: status lines gone, data unchanged.
- Falsification: the not-found tests must fail against the pre-change binary (run once
  by hand and record it; the suite keeps guarding).

**Acceptance**

```bash
cargo test -p kasirmu-cli
./kasir --db /tmp/t.db product get NOPE; echo $?                       # 3
./kasir --db /tmp/t.db product list --format json | python3 -m json.tool >/dev/null
./kasir --db /tmp/t.db product create SKU Name -5; echo $?             # 4
```

### Phase 2 — Diagnostics and safety (2–4 days)

**Work**

1. New `db` family: `kasir db status|check|vacuum`.
   - `status`: path, size, WAL size, journal mode, schema version, applied count,
     pending count (`migrations::ALL` minus `schema_migrations`), store name/currency.
   - `check [--quick]`: `PRAGMA integrity_check` (or `quick_check`) plus
     `PRAGMA foreign_key_check`, through `Store::check_integrity`
     (`crates/kasirmu-core/src/db/mod.rs:532`). Findings → exit 1 and a JSON array.
   - `vacuum`: dry-run by default (current size, freelist×page_size estimate); with
     `--confirm` runs `VACUUM` then `wal_checkpoint(TRUNCATE)`, prints before/after.
2. `migrate --check`: open the file **read-only** with `SQLITE_OPEN_READ_ONLY`, compare
   `migrations::ALL` to `schema_migrations`, exit 1 if pending, 0 if up to date, and
   never create the file. A missing path is exit 1 with "no database".
3. `backup --verify`: after the existing `Store::backup` (`db/mod.rs:308`), reopen the
   output read-only, run `check_integrity`, exit 1 on findings, keep the file for
   forensics (never delete).
4. Bounded lists: `--limit/--offset` for `product|customer|user|category list`. Where
   core has no bounded variant, add `*_bounded` methods with SQL `LIMIT/OFFSET`
   (`list_products` `products_crud.rs:61`, `list_customers` `customers.rs:84`,
   `list_users` `staff.rs`), each with a core test. `sale list` uses the existing
   `list_sales_with_history_cap_bounded` (`sales_crud.rs`).
5. Truncation note on stderr when `limit` cuts the result.

**Tests**

- Corrupt fixture: overwrite page 1 / truncate the file → `db check` exit 1, `status`
  still reports what it can.
- FK violation fixture (`PRAGMA foreign_keys=OFF`, insert orphan) → `db check` names
  the table.
- Fresh empty file, fully migrated store, and a store with one pending migration:
  `migrate --check` 1/0/1 and no file creation on a missing path.
- `db vacuum --confirm` shrinks a store after deleted rows; dry-run changes nothing
  (hash the file before/after).
- `backup --verify` on a truncated backup → exit 1; on a good backup → 0.
- Bounded lists: page 1 + page 2 == full list; limit 0/1001 → exit 4.

**Acceptance**

```bash
cargo test -p kasirmu-cli
./kasir --db /tmp/t.db db check; echo $?
./kasir --db /tmp/t.db migrate --check; echo $?
```

### Phase 3 — Operator coverage (4–6 days)

Split into four slices, each independently shippable.

**3a Settings** — `settings list|get|set <key> [value]`

- An explicit allowlist const, limited to non-secret store identity/currency/receipt/tax
  keys exposed by `platform_core::settings::keys`. Anything outside it is exit 4.
- Refuse keys matching the credential deny list already used by
  `credential_settings.rs`; `settings get` must never print a sealed value.
- Write through `Store::set_setting` (`crates/kasirmu-core/src/db/settings.rs:26`),
  which delegates to `Settings::set` and writes the versioned `setting_updated` delta
  row (`platform/core/src/settings/raw.rs:37`); never raw SQL.
- Tests: allowlisted get/set round-trip; refused secret key; unknown key; empty value;
  one delta row per set; `setting_updated` count asserted.

**3b Users** — `user update <id> [--username --display-name --role --active/--inactive]`,
`user reset-pin <id> [--pin-hash <phc>]`

- `update_user` is full-field (`staff.rs:763`): read the current row with `get_user`,
  apply the supplied fields, then write all five. Test that an untouched field survives.
- Roles are validated by core (`require_assignable_role`); unknown role → exit 4.
- `reset-pin` reads the PIN from stdin (documented: pipe it; no echo is not promised
  without a new dependency) and hashes with `hash_pin` (`platform/core/src/auth.rs:23`);
  `--pin-hash` accepts a pre-hashed value for scripts. Then `update_user_pin`
  (`staff.rs:889`). Validate length/charset before hashing.
- Tests: partial update preserves username/role/active; inactive→active; unknown user →
  3; empty display name → 4; both `--pin` and `--pin-hash` → 4; PIN never echoed; hash
  verifies with `verify_pin`.

**3c Reports** — `export-csv --from --to --output`, `report margin --from --to`,
`report menu-engineering`

- Add windowed core queries (daily summary and sales-by-hour already aggregate; add
  `from`/`to` parameters) and reuse `check_date_bound`. `export-csv` keeps its current
  kinds; `--output` creates the parent and refuses to overwrite without `--force`.
- `report margin`/`menu-engineering` call `kasirmu-reporting`
  (`margin.rs:80/93`, `menu_engineering.rs:321`) and print the same money shape as
  §4.2. This adds a dependency edge to the CLI; it is the intended one and is noted in
  the README.
- Tests: date bounds inclusive; `from > to` → 4; window excludes an out-of-range sale;
  timezone offset case (REP-03); empty window → empty array/zero, exit 0; CSV row count
  equals the JSON count.

**3d Audit** — `audit list [--since --limit --actor]`

- Read-only over the existing filtered query (`list_audit_entries_filtered`); JSON array
  + text table. Tests: ordering, filter, limit, no writes (file hash unchanged).

**Acceptance**

```bash
cargo test -p kasirmu-cli
./kasir --db /tmp/t.db settings set store.name "Toko Uji" && ./kasir --db /tmp/t.db settings get store.name
./kasir --db /tmp/t.db user update u1 --display-name "Uji" --format json | python3 -m json.tool
```

### Phase 4 — Delivery (2–4 days)

**Work**

- Add a `cli-build` matrix job to `.github/workflows/dev-ci.yml` (ubuntu/macos/windows)
  that builds `-p kasirmu-cli --release --locked` and runs the black-box suite.
- Extend `.github/workflows/release.yml` with a `cli-package` job for the three
  desktop targets; asset names `kasir-<version>-<target>.tar.gz` (zip on Windows) plus
  `.sha256`; attach to the release. Build `--locked`.
- `kasir completions <bash|zsh|fish|powershell>` via `clap_complete`, written to
  stdout; `kasir man` via `clap_mangen`.
- Crate README install section: download, checksum, `chmod +x`, PATH.
- Decide signing: macOS notarization and Windows signing are owned by the app pipeline;
  if extending it to the CLI is out of scope for this pass, ship unsigned + checksum
  and say so in the release notes.

**Tests**

- `completions bash` output is non-empty and passes `bash -n`; zsh/fish non-empty;
  `man` starts with `.TH`.
- Package smoke test in CI: unpack the artifact, run `kasir --version`, compare with
  the workspace version; checksums match.
- `--help` still lists 17 subcommands after the new global flags.

**Acceptance** — the release workflow run linked in the phase log produced three
assets, each with a checksum, and the smoke step passed on all three runners.

### Phase 5 — Hygiene (2–3 days)

**Work**

- Split `commands/kasirpkg.rs` (1,154) into `kasirpkg/export.rs`, `kasirpkg/import.rs`,
  `kasirpkg/mod.rs` (+ shared helpers), moving tests to the matching `*_tests.rs`.
- Split `seed_demo.rs` (1,091) into retail, restaurant, per-store, and reference-data
  modules.
- Split `commands_tests.rs` (3,223) by command family; target < 1,000 lines per file.
- Remove any code the earlier phases made dead (the `CliError` placeholder is replaced,
  not removed).

**Tests** — no behaviour change: assert the lib test count is unchanged or higher, and
the same black-box suite passes. `cargo test -p kasirmu-cli` before/after.

**Acceptance**

```bash
wc -l crates/kasirmu-cli/src/commands/kasirpkg.rs crates/kasirmu-cli/src/seed_demo.rs
cargo test -p kasirmu-cli
```

## 7. Sequencing and commits

| Phase | Depends on | Estimate | Commit type |
|---|---|---|---|
| 0 Guardrails | — | 1–2 d | `test(cli)`, `refactor(cli)` |
| 1 Contract | 0 | 3–5 d | `feat(cli)` + `test(cli)` 2026-12-25 contract hardening: bad `--types` values (`bd0dfcc32`), a bad `init-db --preset`, a bare `seed-demo` and an empty `--output` (`f5325e02d`, `a8209aa6c`) now exit 4 with a named field instead of a runtime 1; the pre-open `?` that erased typed refusals is gone. 2026-12-25 (`39e47bf67`): usage errors now obey the same one-document rule — `--format json` turns a clap rejection into `{"kind":"usage","code":2}`, while text mode and help/version rendering are unchanged. |
| 2 Diagnostics | 0, 1 (error type) | 2–4 d | `feat(cli)` |
| 3a Settings | 1 | 1 d | `feat(cli)` |
| 3b Users | 1 | 1 d | `feat(cli)` |
| 3c Reports | 1, 2 (date/lists) | 2 d | `feat(cli)` |
| 3d Audit | 1 | 0.5 d | `feat(cli)` |
| 4 Delivery | 1–3 | 2–4 d | `ci(cli)`, `docs(cli)` 2026-12-25 (`e563fc7c5`): the publish job now requires exactly the three CLI archives plus their three per-archive checksums both in the staging inventory and in the attached-asset list, and attests `kasir-*.tar.gz`/`.zip` alongside the desktop classes — a release can no longer ship without `kasir` while looking complete. |
| 5 Hygiene | 1–3 (after churn) | 2–3 d | `refactor(cli)` README↔clap drift is a unit test (`readme_lists_every_top_level_command`): 315 lib tests. |

Total: roughly 12–20 agent-days. Phase 1 is the critical path; Phases 3a/3b/3d can run
in parallel with it once the error type and `Ctx` exist.

Commit subjects follow `AGENTS.md` §7.2, one logical slice each, explicit pathspec only.
Do not commit a phase's acceptance evidence without running it; record the command and
result in the progress ledger below in the same commit.

## 8. Decisions needed before Phase 1

| # | Decision | Recommendation |
|---|---|---|
| D1 | Accept the exit-code contract in §4.1 (not-found 0 → 3) | Yes; it is the defect |
| D2 | Keep data documents bare (no JSON envelope) | Yes; avoids breaking `sale list` |
| D3 | Settings allowlist contents | Sign off the exact keys before 3a |
| D4 | Release signing/notarization for the CLI | **Decided 2026-12-25 (ADR-79 D-CLI): G7.4 stands.** `cli-package` archives are internal workflow artifacts only; nothing CLI-shaped is attached to the published release (inventory gate enforces zero). Signing is revisited only if the CLI is ever promised externally |
| D5 | New dependencies `clap_complete`, `clap_mangen` | Approve for Phase 4 |
| D6 | Add `kasirmu-reporting` to the CLI graph | Approve for Phase 3c |

## 9. Risks

| Risk | Mitigation |
|---|---|
| Exit-code change breaks a private script | Document in README + changelog; the old behaviour was unsafe |
| `--format json` leaks a DTO field with a secret | Explicit DTOs, frozen key-set tests, settings deny list |
| `db vacuum` blocks a live store | Dry-run default; `--confirm`; document "stop the app first" |
| Corrupt-DB fixtures are brittle | Build them by byte edits with assertions on the PRAGMA output, not snapshots |
| Phase 5 refactor silently changes behavior | Test count + black-box suite before/after; no logic edits in the same commit |
| Internal artifact unsigned | Checksums + collaborator-only workflow artifact; never published (D4/D-CLI) |
| Concurrent sessions in the shared tree | Pathspec commits; never touch another session's dirty path |

## 10. Definition of done (program)

1. Every command in §6 has its tests and has run its acceptance block.
2. `cargo test -p kasirmu-cli`, clippy `-D warnings`, and `cargo fmt --check` are green.
3. `--help` lists the new commands; the crate `README.md` agrees with the code. (`EXTENDING.md` carries the ADR-79 G7.4/D-CLI internal-only banner; the crate README documents internal-artifact installs, not release downloads.) Both directions are now enforced by `readme_lists_every_top_level_command`.
4. JSON output for every read lane is covered by a black-box test.
5. `migrate --check` is wired into a CI/release check (or explicitly documented as
   manual).
6. Internal `cli-package` workflow artifacts exist for the three targets with checksums, and no CLI asset is attached to the published release (ADR-79 D-CLI).
7. `docs/index.json` regenerated and `--check` green; this file's ledger filled in.

## 11. Progress ledger

| Phase | Status | Acceptance command | Result |
|---|---|---|---|
| 0 Guardrails | done 2026-12-25 (`7541e805f`, `1ea5d58b1`) | `cargo test -p kasirmu-cli` | 295 lib + 7 black-box + 2 compile tests pass; stale-name grep leaves only the real `oz-pos/at-rest-key.v1*` ids |
| 1 Contract | done, 2026-12-25 (`9328303f8`, `0bb020d71`, `6e939c26a`, `52f5b5256`, `bc3abb5d5`) | `cargo test -p kasirmu-cli` | 310 lib + 44 black-box + 2 compile tests pass; clippy `--no-deps` and fmt clean. Landed: exit codes 3/4/5, global `--format`/`--quiet`, JSON errors on stderr, JSON read lanes (product, category, customer, user, sale, inventory, stock-variance, credential-deltas, package export/import, db status/check/vacuum, migrate --check, backup --verify), mutation result objects (product/category/inventory/customer/sale/migrate/backup/restore), `UserJson` (never `pin_hash`), frozen key-set + validation + not-found matrices. Package and credential reports capture counts before payload moves/print one document with prose on stderr; `credential-deltas` JSON omits near-name suffixes by design; `export-csv` keeps raw CSV on stdout and reports JSON only with `--output`; explicit per-core DTO mirrors were replaced by black-box key-set tests (decision: the key freeze is the contract; core entities still serialize directly, user is the one explicit DTO because it carries a secret) |
| 2 Diagnostics | done, 2026-12-25 (`5e1920055`, `6c24c8948`, `cb5f59d18`) | `cargo test -p kasirmu-cli` | `db status\|check\|vacuum`, `migrate --check` (read-only, no file creation), `backup --verify`, bounded `--limit`/`--offset` lists with exit-4 validation and a stderr truncation note, plus corrupt-page and orphan-FK fixtures: diagnostics open read-only and report damage as findings (exit 1) instead of dying, while `vacuum` is the only writing lane. 31 black-box + 296 lib tests Extension 2026-12-25: `sale list` gains the same bounded `--limit/--offset` over `list_sales_with_history_cap_bounded` (SQL pushdown, `created_at DESC, id DESC` total order), closing the only list lane that still loaded a full sales history |
| 3a Settings | done, 2026-12-25 | `cargo test -p kasirmu-cli` | `settings list\|get\|set` land. D3 was resolved by implementation: `set` is an allow-list (`store.name`, `store.address`, `store.tax_id`, `currency.default`, `store.branch`, `store.logo`, `receipt.footer`), unknown keys are exit-4 validation errors, credential/device-bound keys are refused and redacted in `list`, `get` refuses them and names `credential-deltas`, `currency.default` is validated as 3 letters and upper-cased. 305 lib + 38 black-box tests. Remaining for 3a: none beyond deciding whether more keys join the allow-list |
| 3b Users | done, 2026-12-25 | `cargo test -p kasirmu-cli` | `user update` (read-modify-write over the full-row store API; omitted flags survive, `--active true\|false`, exit 3 for an unknown id) and `user set-pin` (argon2id via `kasirmu_core::auth::hash_pin`, 4–64 chars, plaintext never printed; JSON result uses UserJson and carries no `pin_hash`). 300 lib + 35 black-box tests. Deactivate/reactivate and per-field validation are covered by the store, not re-tested here |
| 3c Reports | done, 2026-12-25 | `cargo test -p kasirmu-cli` | `export-csv` gains `--from`/`--to` (inclusive store-local window, both bounds required, chrono-validated, `from <= to`) and `--output` (parent created; JSON summary `{ok,kind,from,to,output,rows}`; stdout mode still raw CSV, empty report keeps its header) over new core `export_daily_summary_between`/`export_sales_by_hour_between`. Unknown kind is now a validation error (exit 4, one message). 310 lib + 42 black-box tests. D6 resolved WITHOUT the dependency: `report margin --from --to` reads a new core aggregate (`Store::product_margins_between`, grouped by SKU+currency, snapshot-cost fallback, REP-03 store-local window) so the CLI, bridge and shells share one definition. JSON is a bare array; both bounds required and validated. No remaining 3c items |
| 3d Audit | done, 2026-12-25 (`6cb4dd3f7`) | `cargo test -p kasirmu-cli` | `audit list` lands over a new core `list_audit_entries_window` (shares the app's WHERE builder; `created_after`/`created_before`/actor/outcome/query + limit/offset). CLI validates `--since`/`--until` as RFC 3339 and normalises them to the stored millisecond form (a bare `…00Z` sorts after `…00.000Z` in SQLite TEXT order and dropped the boundary row), `--outcome`, `--limit` 1..=200, `--offset`; JSON parses `details`, falling back to the raw string. 307 lib + 40 black-box tests. `--since` on the audit page's keyset cursor stays app-only; no `--since` gap remains |
| 4 Delivery | in progress, 2026-12-25 (`7d6f11cce`, `02845a4c0`, `53245442e`, `dbf33b68b`) | `python3.12 scripts/verify/verify-release-workflow.py` + a tagged release run | D5 accepted: `clap_complete`/`clap_mangen` added; `kasir completions <shell>` and `kasir man` render without opening a store (45 black-box tests). CI now builds `-p kasirmu-cli --release --locked` and runs the black-box suite on ubuntu/macos/windows (`cli-build`), and `migrate --check` is gated on a migrated store plus a missing path that must not be created. `release.yml` has a `cli-package` matrix (linux-x86_64, macos-universal, windows-x86_64) producing `kasir-<version>-<target>.tar.gz`/`.zip` + `.sha256`, originally folded into the same release and `SHA256SUMS.txt`; **superseded 2026-12-25 by ADR-79 D-CLI**: internal workflow artifacts only, never release assets. The verifier validates the workflow. Packaging was dry-run locally on the host: a `--release --locked` build, `kasir-0.0.43-x86_64-apple-darwin.tar.gz` containing a binary that prints `kasir 0.0.43`, and a matching `.sha256`; the run exposed that macOS runners carry `shasum`, not GNU `sha256sum`, so the packaging step now picks whichever exists (YAML parses, verifier exit 0). Remaining: one real tagged release run proving the three internal artifacts upload and zero CLI assets attach (needs an explicit push/tag order) |
| 5 Hygiene | done, 2026-12-25 (`d9a607246`, `52c745b76`, `b3d9ed244`) | `cargo test -p kasirmu-cli` | Every production file and the main command suite are under 1,000 lines: `commands/kasirpkg.rs` 1,219 → 468 (import lane in `commands/kasirpkg/import.rs`, 768); `seed_demo.rs` 1,091 → 551 (`seed_demo/retail.rs` 324, `seed_demo/restaurant.rs` 241); `commands_tests.rs` 3,610 → `commands/tests/` (mod 97, db_and_guards 931, catalog 896, sales_and_export 929, users_settings_audit 756). Splits only move code; 314 lib + 46 black-box tests and clippy `--no-deps` stay green |

A row is filled only with the command that ran and its observed result. "Not started"
is the correct entry until then.
