# kasirmu-cli

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE — 0 findings · The body needed no repair; the stamp was rewritten so its coordinates are backticked and can be graded. See the dated section at the end. -->

CLI tool for kasir.mu maintenance — migrations, backup, export, and data CRUD.

## Subcommands

| Command | Description |
|---------|-------------|
| `kasir migrate [--check]` | Apply pending SQL migrations; the closing line names how many were applied (`applied N migration(s)`) and only a run with nothing pending prints `migrations up to date` (CLI-MIGRATE-UP-TO-DATE-LIE-01). `--check` opens the file read-only, never creates it, reports pending ids and exits 1 when anything is pending |
| `kasir db status\|check\|vacuum` | Diagnostics: `status` reports path, file/WAL size, journal mode and applied/pending migrations; `check [--quick]` runs `integrity_check`/`quick_check` plus `foreign_key_check` and exits 1 on findings; `vacuum` is a dry-run until `--confirm`; `status`/`check` open the store read-only and report a damaged page as a finding instead of aborting with no report |
| `kasir init-db [--preset <preset>]` | Seed DB with settings, feature presets (simple-retail, restaurant, full-store, cafe, franchise, custom — any other `--preset` value is refused before anything is written; CLI-INITDB-PRESET-DRIFT-01), 39 currencies, the built-in role presets (`Store::seed_default_roles`), and an admin user, applying pending migrations first when the database is empty (CLI-INIT-DB-NEEDS-MIGRATE-01) |
| `kasir product list\|get\|create\|update\|delete` | Full product CRUD (SKU, name, price in minor units, category, barcode, product type `retail`/`restaurant`/`service`); `create` without `--currency` uses the store's `currency.default` (USD when unset) instead of pinning USD (CLI-PRODUCT-CREATE-CURRENCY-DEFAULT-01) |
| `kasir category list\|get\|create\|delete` | Category CRUD (id, name, hex colour) |
| `kasir inventory get\|adjust` | Stock query by SKU; signed-delta adjustment for retail products only — `adjust` refuses a `service` or `restaurant` product (CLI-INVENTORY-ADJUST-NON-RETAIL-01; a restaurant item's stock is its recipe ingredients), and `get` reports an untracked type instead of `0` (CLI-INVENTORY-GET-NON-RETAIL-01) |
| `kasir sale list\|get [--format text\|json]\|update-status` | Sale listing, detail view, status transitions. Both `list` and `get` accept `--format json`: the listing's entries carry the sale header fields without a `lines` key (the list query never loads lines — CLI-SALE-LIST-JSON-LINES-01), while `get --format json` includes `lines` (CLI-SALE-LIST-FORMAT-01). `update-status … voided` routes through the lifecycle `void_sale` (audit row + KDS cancellation + sync outbox); the other transitions are a maintenance status flip with no lifecycle effects. In the text detail, the `Unit` column names the currency of the line's own `unit_price`, not the sale header's (CLI-SALE-GET-LINE-CURRENCY-MIXED-01 — a legacy/imported mixed-currency line printed the wrong code); the `Total:` and `Currency:` rows stay the sale's |
| `kasir inventory adjust <sku> <delta>` | Records the delta ledger under the named reason `cli-inventory-adjust` and the actor `system` (CLI-INVENTORY-ADJUST-UNATTRIBUTED-01), so a hand adjustment is distinguishable from a register movement |
| `kasir customer list\|get\|create` | Customer CRUD (name, email, phone, notes); a new customer takes the store's `currency.default` as its currency, falling back to USD when unset (CLI-CUSTOMER-CURRENCY-DEFAULT-01) |
| `kasir audit list` | Read-only audit-log listing, newest first: `--since`/`--until` (RFC 3339, normalised to the stored millisecond form), `--actor`, `--action` (substring over action, target and user), `--outcome success\|failure`, `--limit` (1..=200, default 50) and `--offset`; JSON re-emits `details` as parsed JSON |
| `kasir settings list\|get\|set` | Store settings: `list` prints every row but redacts credential and device-bound values (`<redacted>` / `null`); `get` refuses those keys and points at `credential-deltas`; `set` writes only the allow-list `store.name`, `store.address`, `store.tax_id`, `currency.default`, `store.branch`, `store.logo`, `receipt.footer` — an unknown key is a validation error (exit 4), not a new row; `currency.default` is upper-cased and must be three letters |
| `kasir user list\|get\|create\|update\|set-pin` | User CRUD (username, pin_hash, display_name, role_id); `update` changes only the fields named (`--username`, `--display-name`, `--role`, `--active true\|false`) and exits 3 for an unknown id; `set-pin` hashes the PIN with argon2id before storage and never echoes it; `create` validates `--pin-hash` as an argon2 PHC hash the verifier can actually accept — `argon2d`/`argon2i`/`argon2id`, salt and hash output present, version 16/19, params accepted by `argon2::Params` (CLI-USER-CREATE-BOGUS-ARGON2-VARIANT-01). On a migrated-only store (empty `roles` table, what `kasir migrate` alone leaves) the role refusal names the remedy — run `kasir init-db --db <path>` to seed the built-in presets (CLI-USER-CREATE-UNSEEDED-ROLES-01) |
| `kasir backup --output <path> [--verify]` | Online SQLite backup to a file; `--verify` reopens the snapshot read-only, runs the integrity check, keeps the file even on failure, and exits 1 on findings |
| `kasir restore --input <path>` | Restore DB from a backup file (file copy) |
| `kasir export-csv <kind>` | CSV report (`daily-summary` or `sales-by-hour`): today by default, or an inclusive `--from`/`--to` `YYYY-MM-DD` window (both bounds together — a lone bound is exit 4); `--output <path>` writes the file instead of stdout (parent created) and reports `{ok,kind,from,to,output,rows}` in JSON, while stdout mode stays raw CSV; an empty report still carries its header |
| `kasir export --output <path> --password <pw> [--types <kinds>]` | Encrypted `.kasirpkg` export (Argon2id + AES-256-GCM); `--types` selects data kinds (default `all`; `all` must stand alone — `all,products` is refused, CLI-EXPORT-ALL-MIXED-01); `--format json` reports `{ok,output,bytes,types,products,categories,sales,customers,users,settings}` after the file is written; an existing `--output` that is not a regular file (a FIFO/named pipe, device, or directory, or a symlink to one) is refused by name before any data is collected or encrypted, instead of hanging on the FIFO — a nonexistent path is created and a symlink to a regular file is followed and truncated |
| `kasir import --input <path> --password <pw> [--dry-run]` | Import a `.kasirpkg` file; `--dry-run` reads metadata without writing; `--format json` reports one document `{ok,dry_run,store_name,app_version,created_at,types,products,categories,sales,customers,users,settings}` (the committed path adds `records_written`/`sales_skipped`). Both `export` and `import` also accept the legacy `.ozpkg` extension; `--input` must be an existing regular file — a FIFO, device, or directory (or a symlink to one) is refused as `reading <path>: not a regular file`, including a non-regular file swapped in after the initial stat (the opened handle is re-checked without blocking) |
| `kasir seed-demo [--retail\|--restaurant\|--all] [--days <n>]` | Seed demo data for analytics and report development (default 90 days) |
| `kasir credential-deltas [--confirm]` | Report deny-listed credential rows in the `setting_updated` ledger AND in the live `settings` table, form by form; `--confirm` deletes LEDGER rows only and never a settings row. `--format json` reports `{ok,deny_list_keys,ledger:{exact_total,exact[],near_name_total},settings:{total,cleartext_total,encrypted_total,excluded_total,untested_total,by_key[],near_name_total},deleted}` — `deleted` stays `null` without `--confirm`; near-name suffixes are never included; `local_api.lan_tls_key` is reported encrypted or invalid, never legacy-plaintext — it was sealed from birth |
| `kasir stock-variance [--min-difference <n>] [--limit <n>]` | Report (read-only) where `stock_summary` disagrees with the `stock_movements` ledger |
| `kasir rekey [--confirm]` | Rotate the per-install at-rest key and re-encrypt every row sealed under it. A bare run reports what is in scope; `--confirm` performs the rotation. Refuses a non-durable keychain and a `--db` path it would have to create. The sweep covers seven row shapes, including the sealed LAN TLS key row (`local_api.lan_tls_key`; its certificate row is public and untouched) and every `webhook_endpoints_local.secret_ciphertext` row where that table exists |
| `kasir report margin --from <date> --to <date>` | Per-product margin for an inclusive store-local window: quantity, revenue, cost of goods (per-line checkout snapshot first, then the product's current cost) and margin percent, grouped by SKU and currency, most profitable first. Both bounds are required `YYYY-MM-DD`; a lone/inverted/non-ISO bound is exit 4. JSON is a bare array |
| `kasir completions <bash\|zsh\|fish\|powershell\|elvish>` | Print that shell's completion script to stdout; an unknown shell is exit 4 (`field: "shell"`). Opens no database |
| `kasir man` | Print the roff man page to stdout (`clap_mangen`; starts `.ie`/`.el` prelude then `.TH kasir 1`). Opens no database |
| `kasir --version` | Print version |

## Exit codes and machine output

Exit codes are stable: `0` success, `1` runtime failure or a check that found
problems, `2` usage error (clap), `3` target not found, `4` input rejected by
validation, `5` conflict with existing state.

`--format text|json` is global (`--format` may follow the subcommand). In JSON
mode stdout carries exactly one document — a list is an array, an entity an
object, a mutation `{"ok": true, ...}` — and diagnostics stay on stderr. Errors
are one document on stderr, for example
`{"error":{"kind":"not_found","code":3,"message":"Product not found: X","entity":"product","id":"X"}}`,
and stdout stays empty. A clap usage error (unknown flag or subcommand, missing argument)
also renders as one document with `"kind":"usage"` and `"code":2` when JSON was requested;
in text mode clap's own message is printed unchanged. `--quiet` suppresses progress on
stderr only. `rekey` is the one exception: its report and confirmation stay prose under
`--format json` because the OS-keychain flow has no stable machine shape from the CLI yet.

Read lanes with JSON today: `product`, `category`, `customer`, `user`, `sale`,
`inventory get`, `stock-variance`, `report margin`, `credential-deltas`, package
`export`/`import`,
plus `db status|check|vacuum`, `migrate --check` and `backup --verify`. Each prints
exactly one JSON document under `--format json`; their prose moves to stderr.
`export-csv` keeps raw CSV on stdout and reports a JSON summary only with
`--output`. The JSON key sets are frozen by `tests/cli_black_box.rs`; a change is a
CLI contract change.

## Installing (internal tool)

The CLI is **internal-only for beta** (ADR-79 G7.4 + D-CLI): no `kasir`
archive is attached to a published release and none is promised to
merchants. Support/recovery builds are the `internal-cli-<target>`
workflow artifacts of the `cli-package` job in `release.yml`
(collaborator-visible, 30-day retention): download the artifact for the
target (`linux-x86_64` tar.gz, `macos-universal` tar.gz,
`windows-x86_64` zip), verify its `.sha256` sidecar, extract, and run.
The builds are **unsigned** — internal distribution plus checksum is the
trust boundary, which is exactly why they are not published. The Linux
archive is built on Ubuntu 22.04, so it needs glibc 2.35 or newer; macOS
is a universal binary (Apple Silicon + Intel), Windows is x86-64.

`cargo install --path crates/kasirmu-cli --locked` builds from a checkout; it
needs `sccache` on PATH because the workspace sets it as the rustc wrapper.

## Notes

- `product list`, `category list`, `customer list`, `user list` and `sale list`
  accept `--limit` (1..=1000) and `--offset` (>= 0). A page cut by `--limit` prints a truncation note
  on stderr and keeps exit 0; out-of-range values are a validation error (exit 4).
  The bounded queries run in SQL (`LIMIT`/`OFFSET`), not by slicing a full load.
- DB path defaults to `var/kasir.db`; use `--db <path>` (global flag) to override. It used to
  default to `./kasir.db` — the local SQLite default moved under `var/` on 2026-10-01 (`0aba04b35`),
  and this line was stale until now.
- `kasir --db` must name a real file: an empty path, `:memory:`, `file::memory:` or a bare `file:` URI all name a private temporary/in-memory SQLite database that vanishes when the process exits, so `open_db` refuses them before any lane runs (previously `--db '' migrate` printed "migrations up to date" and `--db '' init-db` printed "database initialised successfully" while creating no file). The same guard covers a `file:` URI whose path is empty or `:memory:` or whose query carries `mode=memory` (percent-encoded values decoded), and after opening, `PRAGMA database_list` must report a main database file (CLI-DB-URI-MEMORY-01); a missing parent of a `file:` URI database is created at its real path, not under a literal `file:` directory in the cwd (CLI-DB-URI-PARENT-01).
- `kasir seed-demo` requires a positive history window: `--days 0` is refused before the database is opened (it used to exit 0 with 35 products and zero sales), and a bare run without `--retail`/`--restaurant`/`--all` is refused before anything is created. It also refuses any non-empty SQLite file that is not a kasir.mu store before migrating or seeding it (CLI-SEED-DEMO-FOREIGN-FILE-01) — a foreign file with a `settings` table used to get 131 kasir.mu tables migrated into it and die on `no such column: updated_at` — and the same check covers every `store-*.sqlite` in the database directory (CLI-SEED-DEMO-FOREIGN-PER-STORE-01): a foreign file merely named like a per-store DB used to be migrated with 132 kasir.mu tables and exit 0.
- `kasir migrate` is the same: a SQLite file that already holds tables but is not a kasir.mu store, and carries no `schema_migrations` ledger, is refused before anything is applied (CLI-MIGRATE-FOREIGN-FILE-01) — it used to apply all 84 migrations into a foreign `settings`-table file and fail half-way with `no such column: category_id in CREATE INDEX …` on a foreign `products` table, leaving partial tables behind. A fresh or empty file, a real store, and a store with a ledger (interrupted migration resume) still migrate.
- `kasir init-db` is a first-run provisioner: besides refusing an already-initialised store (setup-complete flag or store name set, CLI-INITDB-RESETS-LIVE-STORE-01), it now refuses any store that already holds data in the tables it does not own — products, categories, customers, sales, payments, inventory, stock ledgers, tables, suppliers, shifts (CLI-INITDB-RESEEDS-DATA-STORE-01). A `seed-demo` store (65 products, 184 IDR sales, `currency.default` IDR, no store name, no setup flag) used to pass the marker guard and `init-db` printed "database initialised successfully" after re-denominating it to USD and renaming it `My Store`. A migrated-only store and a fresh path still seed.
- Only `migrate`, `init-db`, `restore` and `seed-demo` provision a database. Every other lane —
  including `backup` and the read-only reports — refuses a `--db` path that does not exist instead
  of creating a ghost store; a bare `kasir` prints help without opening a database.
- A `--db` path that EXISTS but holds no kasir.mu schema is refused before any lane runs: an
  empty or foreign SQLite file is told to run `kasir migrate --db <path>` (or
  `init-db`, which also seeds the built-in roles and admin user) instead of dying with a raw
  `no such table: ...` chain, and a non-SQLite file is named as such instead of failing at
  `enabling WAL` with `file is not a database` (CLI-READ-UNMIGRATED-LANE-SCHEMA-01). The schema
  probe requires every core store table from the initial migration (settings, products,
  categories, sales, customers, users, roles, stock_movements, setting_updated), so an unrelated
  application's SQLite file that merely has a table named `settings` is refused too
  (CLI-FOREIGN-SETTINGS-TABLE-01); `import` and `init-db` use the same check. `init-db` now also
  refuses any non-empty SQLite file that is not a kasir.mu store before migrating or seeding it
  (CLI-INITDB-FOREIGN-FILE-01).
  `import --dry-run` still opens an existing unmigrated file because it reads the package, not the
  target schema.
- `kasir backup --output` and `kasir export --output` create a missing parent directory for the
  output file, the same way `--db` creates its parent and the GUI export creates its output
  directory; before this, a nested destination failed with `internal error: failed to open backup
  temporary file …` or `No such file or directory` (CLI-BACKUP-EXPORT-OUTPUT-PARENT-01). An
  output whose parent is a file is refused with `creating output directory <dir>`.
- `kasir restore --input` refuses a candidate that contains no tables at all — a zero-byte file
  or an empty SQLite file — as `an empty database, not a backup snapshot of a store`
  (RESTORE-EMPTY-CANDIDATE-01). A pre-migration snapshot that still carries the store's tables
  (no `schema_migrations` yet) stays acceptable and is brought forward by migrations, as
  documented in `crates/kasirmu-core/src/db/recovery.rs`.
- Prices and monetary values are `i64` minor units (e.g. `350` for $3.50).
- `kasir import` writes the decrypted payload (products, categories, sales, customers, users, settings) inside a single transaction (sale imports go through the tx-aware `Store::create_sale_in_tx`); `--dry-run` prints metadata and writes nothing. A fresh import restores a customer's `loyalty_points`, `total_spent_minor` and `currency` from the package; a re-import updates name/email/phone/notes and leaves a live customer's balance and currency untouched. A blank fresh customer currency resolves from the target store's `currency.default` (canonicalised; unset or unparseable reads USD), a carried code lands canonical (trimmed, uppercased), and a non-blank invalid code refuses naming the customer and rolls the whole import back, including on re-import (`CLI-KASIRPKG-CUSTOMER-CURRENCY-01`). A package product carrying a negative price or cost, a package customer carrying negative `loyalty_points` or `total_spent_minor`, or a package sale line carrying a negative unit price is refused by name (SKU/customer/sale id and value) and the whole import rolls back — including on re-import; the unit-price refusal lives in the shared sale validation, so every sale door (checkout, bridge import, CLI import) refuses it, while a zero unit price stays a legitimate comped line; export reads the floored projection, so a negative is necessarily a hand-edited package. A package repeating an identity inside one arm - category id or name, product SKU or id, customer id, sale id, user id or username, or an admitted portable settings key - is likewise refused by name (`duplicate {arm} identity '{identity}' in the import package; each {arm} identity may appear once. Nothing was imported.`, `CLI-IMPORT-DUPLICATE-IDENTITY-01`) and the whole import rolls back, instead of the last row silently winning; non-portable or malformed settings rows are skipped as before and never count as duplicates, and `--dry-run` still prints metadata only without validating identities. The target must already be a migrated and seeded store: the import writes into an existing schema and never creates one, so an empty/other SQLite file is refused BEFORE the transaction opens (naming the path and `kasir init-db --db <path>`, which applies the pending migrations and seeds the built-in roles and admin user) instead of failing with `no such table: categories`. A store created by `kasir migrate` alone has the schema but an empty `roles` table; a package carrying users is refused before the transaction with the same `init-db` remedy (CLI-IMPORT-MIGRATED-ONLY-ROLES-MISSING-01). `--dry-run` stays available on an unmigrated file because it only reads the package. **Settings are filtered, not copied**: every settings row is run through the shared platform-core policy `IngestPolicy::PortablePackage.admits(key)` (reached through `kasirmu_core`), which refuses credential and device-bound keys AND the lifecycle-manager prefixes `local_api.*` / `lan_server.*`, so those are withheld by `export` and SKIPPED by `import` (the count of skipped rows goes to stderr) while ordinary settings such as `store.name` and `currency.default` still travel with their values. An admitted portable settings row must also pass the typed-value gate the local and sync receiving doors apply: its canonical value is stored, and a value the readers cannot use (a negative or non-numeric `credit.max_limit`, a garbage `currency.default`) is skipped with a warning naming the key, never the value, counted with the policy skips rather than as written or failed, so one bad row cannot abort the restore. The policy lives in platform core, not in the CLI, so the desktop and tablet export lanes apply the same rule. This filters `.kasirpkg` settings only — a whole-file `.db` or `.backup.db` snapshot is not filtered and still carries everything.

## Re-verified 2026-12-30

Supersedes the counts below: `pub enum Command` now sits at `crates/kasirmu-cli/src/cli.rs:96`, closes at `:196`, and holds **23** top-level variants, and the subcommand table covers all 23. The plugin-guide parity gate reads only those top-level variants, so sub-action variants documented as top-level commands fail. The 2026-12-09 reading below is kept as the dated record it was.

## Re-verified 2026-12-09

No claim on this page had drifted. Every count and coordinate was re-derived from source, and the
subcommand table still has one row per variant.

**The table matches the enum exactly.** `pub enum Command` at `crates/kasirmu-cli/src/cli.rs:48`
closes at `:117` and holds **17** variants — `Migrate`, `InitDb`, `Product`, `Backup`, `ExportCsv`,
`Category`, `Inventory`, `Sale`, `Customer`, `User`, `Restore`, `Export`, `Import`, `SeedDemo`,
`CredentialDeltas`, `StockVariance`, `Rekey` — and the table carries a row for each, plus the
`kasir --version` row clap adds for free.

**Re-pointed 2026-12-10.** `cli.rs` gained 8 lines above the enum in `68ba905d8` (SC-2 documented
this file's public surface and swapped `#![allow(missing_docs)]` for `#![deny(missing_docs)]`), so
every cli.rs coordinate on this page moved: `:40`→`:48`, `:109`→`:117`, `:74`→`:82`, `:86`→`:94`, and
the `Cli`-field `:33`→`:39` (+6 only — that field sits above the two doc lines added inside the struct).

**Re-pointed 2026-12-22.** `init-db` now seeds roles through the shared
`Store::seed_default_roles` (`db.rs:498`) — six presets from `ROLE_PRESETS`, not
a hand-written three-row table — and the whole init runs in one transaction
(`db.rs:419-424`); `run_init_db` (`crates/kasirmu-cli/src/commands/db.rs:295`) seeds the ISO-4217
currency table in the same transaction. The preset slugs are not four hand-written arms any more:
`run_init_db` asks `preset_registry` for one of SIX (`simple-retail`, `restaurant`, `full-store`,
`cafe`, `franchise`, `custom`) and refuses an unknown one before migrating or writing
(`crates/kasirmu-cli/src/commands/db.rs:310-322`).
(The coordinates moved again when `init-db` became able to provision a fresh
database (`d9c00b6e5`), and once more when it refused to re-seed an already
initialised store (`be3dec251`, +19 lines above them).)

**The two guarded commands still refuse what they promise.**

- `NON_DURABLE_REFUSAL` states the non-durable-keychain refusal before the check
  at `crates/kasirmu-cli/src/commands/rekey.rs:188`.
- `require_rekey_database` refuses a database path it would have to create
  at `crates/kasirmu-cli/src/commands/rekey.rs:891`.
- The keychain line prints `NOT DURABLE` right after `LONG_HELP`
  at `crates/kasirmu-cli/src/commands/rekey.rs:946-955`.
- `credential-deltas` says `LEDGER ONLY` at `crates/kasirmu-cli/src/commands/credential_deltas.rs:107`
and `NOTHING DELETED` at `crates/kasirmu-cli/src/commands/credential_deltas.rs:598`.

**The database default and the legacy extension are both still live.**

- The `Cli` database field is `db`, carrying the `default_value` `var/kasir.db`
  at `crates/kasirmu-cli/src/cli.rs:39`.
- `Export` documents the legacy extension in its help at
  `crates/kasirmu-cli/src/cli.rs:148`.
- `Import` documents it at `crates/kasirmu-cli/src/cli.rs:160`.

**Why this stamp was rewritten rather than extended.** The 2026-10-11 stamp carried every
coordinate as bare `cli.rs:32`-style text with no backticks, and `check-cite-lines.py` only
extracts backticked tokens — so that stamp graded **zero** citations while reading as though it had
verified a dozen. All the coordinates were correct, which is why nobody noticed; the next one to
drift would also have graded zero. Every citation above is backticked and now graded.

**NOT re-measured:** any command against a live database. This host cannot link the binary, so
every claim here was verified from source, not by running it.

### Superseded stamps (evidence, not current)

```
Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (2 minor) · Re-audit; the five-part 2026-07-22/08-31/09-11/09-29 accretion below is merged at the bottom as original evidence. VERIFIED BY RE-DERIVING, not by inheriting: the binary is `kasir` (cargo metadata bin name — the crate is `kasirmu-cli`), the global `--db` flag defaults to `var/kasir.db` (cli.rs:32, with the doc comment on :31), and the `Command` enum holds **17** variants (cli.rs:40-109) each of which has a row in the table. `init-db` seeds **39** currencies (the INSERT block holds 39 `('XXX'` rows), three default roles (owner/manager/staff at db.rs:103-111) and an admin user with a real Argon2 hash; the four presets named (simple-retail, restaurant, full-store, custom) match the `--preset` values in db.rs:38-41. `rekey --confirm` really does refuse a non-durable keychain and a `--db` path it would have to create (rekey.rs:129, :539, :590), and `credential-deltas --confirm` deletes LEDGER rows only, never a settings row (credential_deltas.rs:107, :550). MINOR 1, FIXED: the export/import rows omitted that both commands also accept the legacy `.ozpkg` extension, which the CLI's own `--help` documents on cli.rs:74 and :86 — a reader with an old package would not know it still loads. MINOR 2, FIXED: the rows now show `--types` and `--dry-run` as the optional flags they are rather than implying a bare form. LEFT AS WRITTEN: the `.kasirpkg` settings-filter paragraph (its predicate `is_non_exportable_setting_key` lives in platform core, and the claim that a whole-file `.db` snapshot is unfiltered is the point of the paragraph); the `--db` default history note. NOT re-measured: any command against a live database — this environment cannot link the binary (no MSVC libs), so every claim here was verified from source, not by running it. · Superseded stamp bodies follow as plain quoted text:

Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings) · fully verified against tree: all 13 subcommands present (migrate, init-db/init_db, product/category/inventory/sale/customer/user CRUD, backup, restore, export, export, import, --version); presets simple-retail/restaurant/full-store/custom present; "39 currencies" seed confirmed; --db global flag (default kasir.db) confirmed; i64 minor-units convention noted · RE-AUDITED 2026-08-31 by docs-auditor: 13 subcommands + presets (hyphenated CLI --preset values, distinct from the feature-system's underscored presets) + --version re-confirmed against post-CLI-5 source; FIXED stale claim — import now WRITES the decrypted payload in a single tx (CLI-1 fix via create_sale_in_tx), no longer "dry-run only / write pending" · CORRECTED 2026-09-11 by docs-auditor: that WRITES claim is now half-stale and the Notes bullet above carries the live wording — settings rows are filtered by the SHARED platform-core predicate is_non_exportable_setting_key, withheld on export and skipped on import (count to stderr), so credential and device-bound settings never enter the package or the target DB; ordinary settings still write. Scope is .ozpkg settings only: a .db / .backup.db snapshot is not filtered by anything and remains the plaintext carrier. · CORRECTED 2026-09-29: the "all 13 subcommands present" count above was stale by FOUR — `seed-demo`, `credential-deltas`, `stock-variance` and the newly landed `rekey` were all absent from the table. All four are now listed. The count is deliberately NOT restated here, because it is the number that rotted; read the table, which is the thing an operator uses.
```
> last audited 09-12-26 by docs-auditor
