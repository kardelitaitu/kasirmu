# kasirmu-plugin

Plugin discovery, loading and sandboxing. A plugin is a Lua script packaged with
a `plugin.toml` manifest.

- **Package:** `kasirmu-plugin` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Depends on:** `kasirmu-lua` (the sandbox runtime)

## Purpose

Operators extend the POS without changing the core. Plugins are loaded from the
`plugins/` directory at startup and run in a sandboxed Lua environment.

Two things matter more than loading: the plugin cannot reach outside its
namespace, and the manifest says what it is allowed to do.

## Public surface

| Item | What it does |
|---|---|
| `PluginManifest` | `plugin.toml` deserialized. |
| `load_plugins`, `PluginRegistry`, `hash_plugin_set` | Discovery and loading; the hash detects a changed plugin set. |
| `PluginManager` | Runtime manager, holds the Lua sandbox. |
| `PluginDb` | Namespace-isolated SQL access, validated by compiled regexes. |
| `PluginGrants`, `ungranted` | Operator grants for plugin permissions (C2 / D7). |
| `signature` | Plugin signature verification (C2 / D7). |
| `package` | `.kasirpkg` package format handling; case-variant script/migration extensions classify and extract (`Main.LUA`, `x.SQL` — never silently other files, and a case-variant pair flattening to one name refuses like the lowercase pair; pinned by `case_variant_script_and_migration_extensions_classify_and_extract`); ambiguous entry identity (normalised/case-folded duplicates, manifest lookalikes, NFD names, file/directory ancestor pairs) entry names carrying Windows-illegal, control, or bidi-formatting characters, reserved Windows device names (`CONIN$`/`CONOUT$`/`COM0`/`LPT0` and superscript spellings `COM¹`–`COM³`/`LPT¹`–`LPT³` included), entry components over 255 UTF-8 bytes (uncreatable on APFS/ext4/NTFS; exactly 255 stays legal), unsanitised directory names, non-regular unix entry types, and entries over the exact 100× compression-ratio cap are refused at open (limits: 512 entries, 8 MiB compressed / 16 MiB uncompressed per entry, 64 MiB total); a non-regular archive path (FIFO, device, directory) is likewise refused at open instead of blocking. Extraction judges each pre-existing parent component before creating anything beneath it: an escaping, dangling, or non-directory symlink parent refuses naming the entry and creates nothing beneath it, a symlink resolving to a directory inside the destination stays traversable, and a non-directory parent component refuses naming the entry (pinned by `extract_to_creates_nothing_beneath_an_escaping_symlink`). On Unix, extraction likewise refuses a pre-existing multi-link (hard-linked) regular file at an entry's target — judged on the opened handle before truncation, naming the entry, so no other name for that inode is rewritten; a single-link file from a prior extraction is unaffected, and Windows has no equivalent link-count check (pinned by `extract_to_refuses_preexisting_hardlink_at_entry_target`). |
| `PluginError` | Error type. |

## Invariants

- A refused plugin root installs a degraded manager that fails checkout validation closed; it is not equivalent to an absent manager.
- **A poisoned discount queue is recovered on read-out, not read as empty.** If the pending-discount lock is poisoned, `pending_discounts_snapshot` still returns the queued discounts without clearing them and `drain_pending_discounts` returns and clears them exactly once, so discounts a plugin already queued are not silently dropped. The poison is not healed: queueing a new discount and opening a fresh discount scope still refuse loudly, as do the hook-registry and bridge locks.
- **The loaded set is aggregate-capped.** At most **128 plugins** (`loader::MAX_PLUGINS`) retaining at most **64 MiB of script bytes** in total (`loader::MAX_TOTAL_SCRIPT_BYTES`, on top of the 1 MiB per-script cap). Crossing either cap refuses the whole load as `PluginError::Manifest` — the excess plugin is never silently skipped, since that would disarm its rules while the rest of the set looks healthy; exactly-at-cap loads. The plugins directory itself is also scan-bounded: at most **1,024 entries** (`loader::MAX_PLUGIN_DIR_ENTRIES`, counting junk entries, manifest-less directories, and the grants store, not only loaded plugins); past the cap the whole load refuses as `PluginError::Manifest` before any per-entry stat or signature gate, rather than truncating the scan and silently dropping a plugin. Exactly 1,024 entries loads. Pinned by `plugin_dir_entries_over_cap_refuse_whole_load`, `plugin_dir_entries_at_cap_still_load`, `plugin_count_over_cap_refuses_loudly`, `plugin_count_at_cap_still_loads`, `total_script_bytes_over_cap_refuses_at_cap_loads`.
- **The set fingerprint identifies the set, not its location.** `hash_plugin_set` hashes plugins in id order and names each script by its plugin-relative path (the name the signature digest covers), so the same set under a different install root, or discovered in a different directory order, fingerprints identically across restarts; script declaration order within a plugin is behaviour and does move it, as does renaming a script. It is a change-detection fingerprint, not a digest — signature verification authenticates the bytes. Pinned by `fingerprint_is_stable_across_install_location_and_registry_order`.
- **One script file may be declared only once.** A duplicate `scripts` declaration — exact repeat, symlink alias, or (Unix) hard-link alias of an already-declared file, judged by device/inode since hard links have distinct canonical paths — refuses that plugin as `PluginError::Manifest` naming the script, before its bytes are read or executed; it is not silently deduplicated (a signed plugin's digest covers the declared list), since executing one chunk twice would register its `oz.on` handlers twice. A distinct copy with identical bytes is a second script and loads. Windows has no stable std file identity, so the canonical-path check is the residual there. Pinned by `duplicate_script_declaration_refuses_only_that_plugin`, `script_declared_via_symlink_alias_refuses_the_plugin`, and `script_declared_via_hard_link_alias_refuses_the_plugin`.

- **A plugin cannot reach another plugin's or a core table.** `PluginDb` validates
  SQL through compiled regexes; the regex list is verified at CI time by
  `sql_validation_regexes_compile`. Transaction control is likewise refused: a statement beginning with `BEGIN`/`COMMIT`/`END`/`ROLLBACK`/`SAVEPOINT`/`RELEASE` is permission-denied naming the verb, since it operates on the host-owned connection; the same words as column names, `CASE … END`, or string literals stay legal. Calls to the host-reaching functions `load_extension`/`readfile`/`writefile`/`fts3_tokenizer` (whole identifier plus `(`, case-insensitive) likewise refuse `PermissionDenied` naming the function; the same words as data (column, alias, longer identifier, string literal) stay legal. String-literal content is data for the keyword/DDL/table scans (`'FROM sales'` inside a literal neither refuses nor exempts), the table prefix anchors case-insensitively (`PLUGIN_4_TEST_ITEMS` is plugin `test`'s own table, `SALES` stays core). The prefix is length-prefixed — `plugin_<id_len>_<sanitised_id>_` — so hyphen-extended ids stay disjoint; tables under the former `plugin_<plugin_id>_` prefix are unreachable and need a host/operator rename, as no automatic migration ships and plugin SQL cannot `ALTER TABLE`, and `UPDATE OR IGNORE|REPLACE|ABORT|FAIL|ROLLBACK <table>` is prefix-checked on the real table after the conflict clause.
- **Schema-qualified and BOM-obfuscated targets refuse by their real names.** Schema-qualified targets name both parts at INTO/UPDATE/TABLE positions (`INSERT INTO plugin_4_test_main.sales …` refuses on `sales`, including `UPDATE OR <conflict>` and `TABLE [IF [NOT] EXISTS]` forms; a prefixed table behind a prefixed schema still passes), pinned by `validate_sql_rejects_schema_qualified_targets_behind_a_prefixed_schema`, `validate_sql_still_accepts_prefixed_targets_at_every_door`, and `schema_qualified_target_does_not_reach_an_attached_schema`. A U+FEFF byte-order mark reads as whitespace in the validation copy, as SQLite's tokenizer treats it, so BOM-obfuscated verbs, functions, REFERENCES, and schema dots refuse exactly as their BOM-free spellings; a BOM inside a string literal stays data and a leading BOM on a legitimate statement still passes, pinned by `validate_sql_sees_through_byte_order_marks_like_the_engine`.
- **Plugin SQL is engine-bounded; parenthesis nesting is capped at 512 levels (`MAX_SQL_NESTING_DEPTH`, counted on literal-blanked text so parentheses inside string literals never count) and deeper statements refuse `PermissionDenied` naming the cap instead of overflowing the host stack in the table-operand scan — flatten the statement (pinned by `deeply_parenthesised_table_operand_is_refused_not_a_crash`).** Statement text itself caps at 16 MiB (`MAX_SQL_TEXT_BYTES`, the package-entry ceiling, so no deliverable statement or migration batch changes), refused `PermissionDenied` naming the cap before validation copies the text (pinned by `sql_text_over_cap_is_refused_and_at_cap_still_validates`). `query` results cap at 10,000 rows / 8 MiB encoded JSON (`MAX_QUERY_ROWS`/`MAX_QUERY_RESULT_BYTES`), charged as rows are read, refusing `PermissionDenied` rather than truncating. On the connection itself, `PluginDb::new` caps any value/row at 8 MiB (`MAX_VALUE_BYTES`; only ever lowered, tighter host limits stand), caps statement width at 2,000 columns (`MAX_STATEMENT_COLUMNS`, via `SQLITE_LIMIT_COLUMN`, only ever lowered) across result sets, table definitions, and value rows — exceeding it refuses `PermissionDenied` naming the cap — and budgets every door call — `exec`, `query`, one `execute` batch whole — at 10,000,000 VM operations (`MAX_STATEMENT_VM_OPS`, rusqlite `hooks` progress handler); over-budget statements abort `PermissionDenied`, a single aborted write stores nothing. `exec`/`query` are single-statement doors: a second statement refuses whole as `PermissionDenied` before either statement runs (a trailing semicolon, or one inside a string literal/comment, stays one statement); `execute` remains the batch door. Pinned by `single_statement_doors_refuse_a_second_statement_whole`. Pinned by `write_value_over_cap_is_refused_and_nothing_is_stored`, `statement_column_count_is_capped_whatever_the_host_configured`, and `statement_over_vm_budget_aborts_and_connection_recovers`.
- **The Lua sandbox comes from `kasirmu-lua`, not from here.** No second sandbox.
- **Declared native drivers refuse the plugin.** A non-empty `capabilities.drivers` fails manifest validation as `PluginError::Manifest` naming the drivers — the host loads no native driver and the signature digest does not cover the declaration, so accepting it would imply native code runs when none does.
- **Signing is required for non-bundled plugins** (C2 / D7, G8.1): every
  directory-loaded plugin must verify against `KASIRMU_PLUGIN_PUBLIC_KEY`;
  unsigned loads only under explicit dev mode (`KASIRMU_PLUGIN_DEV_MODE=1`
  or `SigningPolicy::AllowUnsignedDevMode`), and a present-but-bad
  signature is refused even then. An empty plugins dir still loads; a
  dangling symlink at the plugins root, a manifest, the grants file, or a
  signature refuses instead of reading as absent. Verification refuses a configured RSA public key below 2048 bits, even when the signature mathematically verifies; permission names have exactly one spelling (`domain:action`) on every surface — manifest, grants file, signed digest, and serde.
- `#![deny(unsafe_code)]`; there is no `#[allow(unsafe_code)]` anywhere in the
  crate.
- All `unwrap`/`expect` calls are in tests.

## How to test

```bash
cargo test -p kasirmu-plugin
cargo test -p kasirmu-plugin --test signature_roundtrip
```

## Related

- [`crates/kasirmu-lua/README.md`](../kasirmu-lua/README.md) — the sandbox runtime.
- [`docs/guides/developer/plugin-guide.md`](../../docs/guides/developer/plugin-guide.md) — how to write a plugin.
- [`docs/decisions/2026-09-30-adr62-module-seam-taxonomy.md`](../../docs/decisions/2026-09-30-adr62-module-seam-taxonomy.md) — module vs plugin seams.
