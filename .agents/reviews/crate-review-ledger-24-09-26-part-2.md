## 10. kasirmu-notification — reviewed 24-09-26

All 5 production modules (995 lines) and all 5 test files, read in full.

**Verified:** `cargo test -p kasirmu-notification --all-features` → **33 passed, 0
failed** (the 3 "ignored" are the `ignore`-fenced doc examples). `cargo clippy -p
kasirmu-notification --all-targets --all-features` → no `kasirmu-notification`
diagnostics.

**Good:** webhook verification is correct HMAC-SHA256 with a constant-time
`verify_slice`, and it **fails closed** — no app secret configured is a `Config`
error, never a silent `Ok(true)`. The COR-31 bounded HTTP client is real (10 s
connect / 30 s total) and, importantly, does **not** silently fall back to an
unbounded client on builder failure — it logs loudly. The N-1 currency fix carries
a real `currency_code`/`amount_1000` instead of a hardcoded IDR/0 stub, and N-2
honours the `Retry-After` header by capturing it *before* the body consumes the
response. Every handler spawns onto `tokio` so the synchronous event bus is never
blocked on network I/O.

| ID | Sev | Location | Finding |
|---|---|---|---|
| NOT-A | INFO | `src/handlers.rs:46-50` | **`OrderConfirmationHandler`'s doc describes a lookup that does not exist.** It states: "If the sale has a `customer_id`, the handler looks it up via a phone number resolver. Otherwise it uses the `store_phone` fallback or skips." There is no resolver and `customer_id` is never read — the handler uses `store_phone` only. The wiring confirms it: `platform/startup/src/lib.rs:204` passes `WHATSAPP_STORE_PHONE`, so every order confirmation goes to the store, not the customer. |
| NOT-B | INFO | `platform/startup/src/lib.rs:213,222` | **Two of three handlers fall back to a placeholder phone number instead of skipping.** `PaymentReceiptHandler` defaults `WHATSAPP_RECEIPT_PHONE` to the literal `+15550000000`, and `StockLowAlertHandler` does the same for `WHATSAPP_MANAGER_PHONE`. With the feature enabled but those env vars unset, the app builds messages addressed to a hard-coded dummy US number and attempts to send them. `OrderConfirmationHandler` gets this right — its `store_phone` is an `Option`, and it warns and returns `Ok(())` when absent. The inconsistency is the finding: one handler fails closed, two fail open to a fake destination. |
| NOT-C | INFO | `src/whatsapp.rs:158-166` | **`parse_response` reads a field that is probably not in the response it parses, and has zero test coverage.** It sets `accepted` from `body["messages"][0]["message_status"]`. **UNVERIFIED — flagged as such:** I could not confirm the Meta Cloud API success shape in this session (web search is unavailable; its endpoint returned an auth error), so I am not asserting the field is absent. What *is* verifiable is that `parse_response` is reachable only through the two live HTTP paths (`whatsapp.rs:253,301`) and is referenced by no test — so if `message_status` is absent from a real success body, `accepted` is silently `false` on every successful send and nothing would catch it. The correct next step is to capture one real success body as a fixture, not to change the code on suspicion. |
| NOT-D | INFO | `platform/startup/Cargo.toml:57` | **The whole notification surface is inert.** `whatsapp-notifications` is declared only in `platform/startup` (no other crate names it), that crate's `default = []`, and neither `apps/desktop-tauri` nor `apps/mobile-tauri` enables it — both depend on `platform-startup` with no features. Matches the INERT entry at `docs/plans/_active/manager-codebase-review.md:454`. |

**On NOT-C, stated plainly.** This is the one place in this review where I would
have used an external source and could not. The finding is recorded as a *coverage*
gap with a named verification step, not as a defect claim — the code may well be
correct.

**No probe was needed.** Findings are reachability, doc/code-consistency and
feature-gate checks confirmed by reading and `git grep`; no test file was modified
and `git status --porcelain -- crates/kasirmu-notification` is empty.

---

## 11. kasirmu-payment — reviewed 24-09-26

All 13 production modules (2,766 lines) and all 12 test files, read in full.

**Verified:** `cargo test -p kasirmu-payment --all-features` → **266 passed, 0
failed across 9 targets**. `cargo clippy -p kasirmu-payment --all-targets
--all-features` → no `kasirmu-payment` diagnostics.

**Good:** the crate doc is unusually honest — it states outright that nothing in
either Tauri app constructs a `PaymentRequest` yet, and explains *why* that
matters for severity grading, which is exactly the note that stops a latent defect
being read as a live money-path outage. The PAY-2/PAY-3/PAY-4/PAY-5 and COR-31
remediations are real and well-reasoned: `idempotency_key_for` refuses to send a
blank key (a shared `Some("")` would make Stripe reject every charge after the
first), `classify_stripe_error` replaced a `message.contains("card")` heuristic
with a code table, Square's `autocomplete: false` keeps authorize two-phase, and
QRIS's PAY-1 amount parser now hard-errors on sub-Rupiah fractions instead of
`unwrap_or(0)`. Webhook and Paddle are stubs that fail closed.

| ID | Sev | Location | Finding |
|---|---|---|---|
| PAY-A | MEDIUM | `src/drivers/stripe.rs:438-471` | **The Stripe refund path skips the blank-key guard its own charge path documents at length.** `authorize` routes through `idempotency_key_for` (`:242-249`), which maps an absent *or blank* key to `None` and whose comment explains the stakes: "Blank must not be sent: `Some("")` would put every caller who leaves the field empty into one shared key, and Stripe would reject each charge after the first as a conflict — turning the double-charge guard into a way to refuse legitimate payments." `refund` (`:456`) passes the caller's `idempotency_key` **straight through** with no such check. **Reproduced with wiremock:** `refund(.., Some("   "))` sends `Idempotency-Key: ""`, while `authorize(.., idempotency_key: Some("   "))` correctly sends **no** header. The same bug class the charge path closed, still open one method away. Square's refund (`square.rs:439-442`) and QRIS's refund (`qris.rs:689-692`) both *do* blank-check, so Stripe is the odd one out of three. | **CLOSED 2026-09-25 — verified fixed, and the fix predates this correction.** `stripe.rs:463` now reads `let idempotency_key = idempotency_key.filter(|k| !k.trim().is_empty());`, and its comment cites this finding by name. A test pins it: `stripe_refund_omits_a_blank_idempotency_key` (`stripe_tests.rs:21`), which asserts BOTH halves — that `Some("   ")` sends no `Idempotency-Key` header, and that a real key is still forwarded verbatim. So Stripe is no longer the odd one out of three. The finding text below is left verbatim as the dated reading it was; the three-way comparison and the wiremock reproduction were both correct when written. Re-verified by running the test, not by reading the comment. |
| PAY-B | INFO | `src/lib.rs:23-38` | The module doc's wiring warning is accurate but easy to outlive: it correctly records that no client calls `authorize` today, which is what keeps PAY-A prospective rather than live. Worth re-reading (and the doc updating) the moment a client wires a gateway, because several findings here — including PAY-A — become live on that day. |
| PAY-C | INFO | `src/drivers/qris.rs:1-9` | The QRIS file stamp carries **three stacked "fixed" blocks** (25-07 P1, 25-07 P2, 09-09, 09-14) above a findings line that still leads with the pre-fix PAY-1/PAY-2/PAY-3 severity text. The fixes are real and in the code; the header reads as though they were not. Cosmetic, but this is the file a reader consults to judge whether a QRIS amount bug is open. |

**Two pre-existing issues verified present, not re-raised as new.** (1) The
`ResilientProcessor` retry loop retries `refund` on `Transient` errors (`resilience.rs:229-237`,
`refund`'s `ErrorClass` for `Timeout`/`Network` is `Transient`), so a refund that
times out and succeeds server-side can be submitted twice — this is the
documented reason the trait doc says callers "MUST supply a unique key per
distinct refund operation", and it is why PAY-A matters. (2) `PaymentError::Network`
is used for genuinely terminal conditions (`classify_stripe_error` maps
`authentication_error`, `invalid_request_error` and `api_error` to `Network` at
`:327-331`), which `classify()` then labels `Transient` — so a bad API key is
retried and can trip the breaker. Both are recorded in the crate's own stamps as
known.

**Unverified in this session.** The gateway wire contracts (Stripe's `idempotency_error`
shape, Square's error-code list, Midtrans's `status_code` strings) could not be
checked against vendor documentation — web search is unavailable here (its endpoint
returned an auth error). Findings above rest on in-repo evidence only; PAY-A is
reproduced locally and does not depend on an external source.

The probe was run by temporarily appending a `wiremock` test to
`src/drivers/stripe_tests.rs` and was reverted; `git status --porcelain --
crates/kasirmu-payment` was empty afterwards and the suite re-run green (266 passed).

---

## 12. kasirmu-plugin — reviewed 24-09-26

All 7 production modules (1,832 lines) and all 7 test files, read in full.

**Verified:** `cargo test -p kasirmu-plugin --all-features` → **183 passed, 0
failed**. `cargo clippy -p kasirmu-plugin --all-targets --all-features` → no
`kasirmu-plugin` diagnostics.

**Good:** `manifest.rs` is genuinely careful — `deny_unknown_fields` on every
section so a typo fails loudly, a typed kebab-case `Permission` enum with a
fail-closed `permission_from_str`, strict SemVer, and the C2 decision to **reject**
a plugin that declares `allow_network`/`allow_filesystem`/`allow_http` because the
host cannot honour them (accepting them would imply a protection that does not
exist). `loader.rs` PLG-02 is sound: structural rejection of absolute/drive/UNC/
`..` *and* a canonical-containment check that defeats symlink escape. `package.rs`
PLG-01/PLG-06 are real defenses (entry-name sanitisation, entry-count/compressed/
uncompressed/total caps, a 100x ratio cap, and a take(cap+1) read so a lying
central directory cannot overrun).

| ID | Sev | Location | Finding |
|---|---|---|---|
| PLG-A | **HIGH** | `src/db.rs:174-194, 322-409` | **The plugin SQL namespace validator is bypassable with an SQL comment, so a plugin can read and write core tables.** Every extraction regex anchors the table name with whitespace (FROM_PATTERN is `(?i)\bFROM\s+([A-Za-z_]…)`, and JOIN, INTO, UPDATE, TABLE, INSERT INTO, DELETE FROM, DROP TABLE have the same shape). A comment between the keyword and the identifier is legal SQLite and matches none of them, so **zero** tables are extracted, the prefix loop at `:245-252` has nothing to reject, and `validate_sql` returns `Ok`. PLG-11 closed the *quoted-identifier* bypass (double-quote, backtick, square-bracket forms) but not this one, which needs no quoting at all. **Reproduced:** `DELETE FROM sales` is correctly rejected, while `DELETE FROM/**/sales`, a line-comment variant, `CREATE TABLE/**/sales (id INT)`, `UPDATE/**/users SET x=1`, `INSERT INTO/**/products VALUES (1)` and `JOIN/**/sales` **all pass validation** (7/7 comment cases bypassed). `PluginDb::exec`, `query` and `execute` all funnel through this one function, so the whole isolation boundary falls together. |
| PLG-B | INFO | `src/db.rs:305-311` | `contains_word` recompiles a fresh `Regex` on every call and **swallows a compile failure as `false`** (`unwrap_or(false)`). The pattern is a word-boundary match over `regex::escape`d input, so it cannot realistically fail — but `false` means "keyword absent", i.e. the fail-open direction on a security check, and it contradicts the deliberate RUST-07 panic-invariant stance taken by its sibling `sql_regex` a few lines above. That comment is about a compile-time constant; this one is built per call, which is how the two ended up inconsistent. |
| PLG-C | INFO | `src/db.rs:214, 240-241` | `validate_sql` is a **denylist plus identifier extraction**, and the blocked-keyword list (ATTACH, VACUUM, REINDEX, CREATE TRIGGER/VIEW/INDEX/VIRTUAL TABLE, …) is matched against the whole statement *including string literals* — so a plugin writing the word "attach" inside a quoted value is refused. The stamp already records the right long-term answer (`sqlite3_set_authorizer`, which enforces policy at the engine rather than by text matching); PLG-A is a concrete reason to prefer it, since an authorizer is immune to comment and whitespace games. |

**Why PLG-A matters even though the plugin runtime is not the money path.** The
module's entire stated purpose is that "plugins cannot accidentally or maliciously
modify core tables (e.g. sales, users, products)" (`db.rs:8-12`). The bypass is one
comment away from any plugin, and plugin scripts are the one Lua surface the host
loads from disk. Severity caveat: I did not trace whether a plugin is ever handed a
`PluginDb` backed by the **main** store connection in production — `PluginDb::new`
accepts any `Connection`, so impact depends on that wiring, which is outside this
crate.

**Also noted, not a finding.** `PluginDb` holds a `rusqlite::Connection` behind
`Arc<Mutex<_>>` but issues **no transactions** of its own (`exec`/`execute` are
single statements or `execute_batch`, which SQLite runs implicitly per statement).
That is consistent with the house rule as written for single statements, and a
plugin script cannot currently compose a multi-statement unit anyway.

The probe was run by temporarily appending a test to `src/db_tests.rs` and was
reverted; `git status --porcelain -- crates/kasirmu-plugin` was empty afterwards
and the suite re-run green (183 passed).

---

## 13. kasirmu-lan — reviewed 24-09-26

All 4 production modules (1,697 lines) and all 4 test files, read in full.

**Verified:** `cargo test -p kasirmu-lan --all-features` → **74 passed, 0
failed**. `cargo clippy -p kasirmu-lan --all-targets --all-features` → no
`kasirmu-lan` diagnostics.

**Good:** the DC-1 fix is real work, not a comment — `noise-psk-v1` runs
`Noise_XXpsk3_25519_ChaChaPoly_SHA256` via `snow` with the PSK mixed into
message 3 so it never crosses the wire, the responder static key is derived
domain-separated from the PSK, and the first-byte transport selector keeps
legacy clients working. Every handshake step is bounded by a timeout, and the
whole handshake runs **inside the spawned task**, so a slow peer cannot block the
accept loop. The replay buffer is bounded twice (1,024/queue, 8,192 total,
drop-oldest with a warn) and device-keyed so a reconnecting tablet's queue is
actually findable. The connection-level `BufReader` fix is correct and the
comment explaining why a transient reader loses pipelined bytes is the kind of
note that stops the bug being reintroduced.

| ID | Sev | Location | Finding |
|---|---|---|---|
| LAN-A | INFO | `src/lib.rs:1-6` (stamp) vs `apps/desktop-tauri/src/lib.rs:756-764` | **"PSK required for external bind" is enforced by the caller with an exact-string match, not by this crate.** The crate stamp claims "safe 127.0.0.1 default with PSK required for external bind", but `LanEventForwarder::new(bind_addr, psk)` accepts any address with `psk = None` and simply skips phase 0 (`lib.rs:572-574`), serving every event in cleartext. The only guard is `if bind == "0.0.0.0" && psk.is_none()` in the desktop app, which falls back to loopback. Any other external bind spelling — `"0.0.0.0:9180"`, `"::"`, a LAN IP, `"localhost"` resolving off-box — would not match and would open an unauthenticated cleartext event stream. **Reachability, stated honestly:** I could not find a production writer that can set `lan_server.bind` to anything — the generic desktop/tablet funnels refuse the `lan_server.` prefix as manager-owned (`platform/core/src/settings/raw.rs:710-736`), `.kasirpkg` import refuses it (pinned by `kasirpkg_import_refuses_machine_id_secret_and_manager_rows`), and there is no LAN settings UI (`git grep` over `ui/src` finds none). So this is a **latent** hazard, not a live exposure — but the doc comment at `platform/core/src/settings/keys.rs:174` already anticipates a dedicated control ("Required when `lan_server.bind` is `0.0.0.0`"), and the moment one lands with any other external-bind value the guard is bypassed. The durable fix is for `kasirmu-lan` to refuse to serve an unauthenticated bind it cannot verify is loopback, rather than trusting the caller's string comparison. |

**Design note, not a finding.** `psk_matches` hashes both inputs under a fixed
HMAC key and compares digests with `verify_slice`. That is a correct
constant-time-comparison technique, though for a value already in memory a direct
constant-time byte compare would be simpler; the doc explains the choice and the
timing rationale is sound.

**No probe was needed.** Findings are reachability and enforcement-boundary checks
confirmed by reading and `git grep`; no test file was modified and
`git status --porcelain -- crates/kasirmu-lan` is empty.

---

## 14. kasirmu-cli — reviewed 24-09-26

All 16 production modules (3,507 lines) and the test files, read in full.

**Verified:** `cargo test -p kasirmu-cli --all-features` → **134 passed, 0
failed across 4 targets**. `cargo clippy -p kasirmu-cli --all-targets
--all-features` → no `kasirmu-cli` diagnostics.

**Good:** the CLI-1..CLI-5 remediations are all real and in the code — the
tx-aware `create_sale_in_tx` inside the import transaction, a genuine argon2 hash
for the seeded admin PIN with a change-it-now warning, PHC-format validation on
`--pin-hash`, WAL checkpoint plus sidecar deletion before a restore, and the
1,290-line `commands.rs` split into per-family modules. `stock_variance.rs` is
exemplary operator-facing design: it refuses a `--db` path it would have to
create (because a report over a freshly created empty file "is not a clean
database — it is a lie about one"), and `bound_note` states plainly when a
report was CAPPED, which is the one failure mode a reconciliation report must not
have. `open_store_for_credential_deltas` / `open_store_for_stock_variance` are
deliberately scoped to their two subcommands so `migrate`/`init-db`/`restore` keep
provisioning on first run.

| ID | Sev | Location | Finding |
|---|---|---|---|
| CLI-A | INFO | `src/commands/kasirpkg.rs:475` | **A failed settings write during import is silently discarded and still counted.** The settings loop does `let _ = Settings::set(&tx, key, value);` and then unconditionally `total += 1`, so a write that fails reports as an imported record and the operator sees "import complete — N records written" with no error. Every other data type in the same function propagates with `?`, and the file's own header comment insists refused rows "write NOTHING" — a row the policy *admits* but whose write then fails is neither refused nor reported. The `let _ =` is the only discarded result in this crate's production code (`git grep 'let _ = '` over `src/` finds it and one benign `let _ = &args` in `seed_demo.rs`). |

**Pre-existing items verified present, not re-raised.** The `--db` footgun that
`Connection::open` creates a missing path is already guarded for the two commands
where a created file would produce a *misleading* answer, and the guards' comments
explain why the shared `open_db` is deliberately left alone. The import's
`if let Ok(...)` per-row deserialisation silently skips malformed rows rather than
failing the batch — consistent with the warn-and-continue ingest policy the file
documents, and it counts only rows that parsed.

**No probe was needed.** Findings are code-reading and `git grep` checks; no test
file was modified and `git status --porcelain -- crates/kasirmu-cli` is empty.

---

## 15. kasirmu-api — reviewed 24-09-26

**Scale:** 8,981 production lines across 23 files (plus 8,166 test lines).
`pg.rs` alone is 2,760 lines. **Read in full:** `lib.rs`, `auth.rs`,
`read_tiers.rs`, `api_audit.rs`, `routes/{tokens,settings,terminals,plans,memos}.rs`.
**Swept across all 23:** the router-vs-`READ_KEY_MAP` comparison and the
public/protected route split. **Not read line-by-line:** `pg.rs` (2,760),
`spec/{paths,schemas}.rs`, and the remaining route modules (`products`,
`sales`, `images`, `tax_rates`, `exchange_rates`, `users`, `categories`,
`health`). Findings below are what this pass established; elsewhere means *not
yet examined*, not *clean*.

**Verified:** `cargo test -p kasirmu-api --all-features` → **330 passed, 0
failed**. `cargo clippy -p kasirmu-api --all-targets --all-features` → no
`kasirmu-api` diagnostics.

**Good:** the API-1 production-secret gate is correct and refuses to boot
(`OZ_PRODUCTION=1` without `OZ_API_SECRET`/`OZ_ADMIN_KEY` is a startup error, so
the hard-coded dev JWT secret is unreachable in production). The JWT cache key
includes the resolved secret, so a process holding two secrets cannot cross-serve
a cached validation. `Validation::default()` plus explicit `validate_exp` is
HS256-only, closing algorithm confusion. Admin-key comparison is constant-time via
HMAC digests. The 401 taxonomy (`token_expired`/`invalid_token`/`missing_token`)
with `WWW-Authenticate: Bearer` is the right shape for a client that must
distinguish "refresh" from "misconfigured". I verified that all four
admin-key-gated routes placed on the **public** router (`tokens`, `terminals`,
`plans` PUT, `settings` GET+PUT) do gate themselves through `admin_key_authorised`
— the public placement is a real trap that is currently avoided.

| ID | Sev | Location | Finding |
|---|---|---|---|
| API-A | MEDIUM | `src/read_tiers.rs:42-115` vs `src/lib.rs:357-364` | **`GET /api/v1/memos/active` is absent from `READ_KEY_MAP`, so a read-scoped token can call it with no permission check.** The route is registered on the protected router (`lib.rs:361-364`) and requires a valid JWT, but the read-gate treats any path not in the map as "sync, public, or write" and **passes it through** (`read_tiers.rs:229-232`). A token minted with the `terminal` preset (products/categories/reference/plan only) therefore reaches the memos endpoint, which returns active memos for a caller-named `?terminal_id=` within the tenant. The handler's own comment confirms the access model it relies on — "An admin-minted token … may query ANY terminal's active memos via `?terminal_id=`" — which is a deliberate choice for admin tokens but not something a narrow preset should inherit. **Verified by reading**, not by running: the gap is a missing map entry, and `READ_KEY_MAP` has no `memos` entry at all. |
| API-B | MEDIUM | `src/read_tiers_tests.rs` (`read_key_map_covers_all_protected_get_routes`) | **The test that exists to catch API-A cannot catch it.** It is named `read_key_map_covers_all_protected_get_routes` and its comment says "Every image + product + reference GET route in the router must have a read-key entry", but the body asserts that a **hand-written `expected_paths` array** is present in `READ_KEY_MAP` — it never consults the router. Adding a route to `lib.rs` without adding it here changes nothing, which is exactly how `/api/v1/memos/active` came to be missing while the suite stayed green. A real guard would build the router and enumerate its routes (or parse `lib.rs`), so the test fails when the two drift. This is the same defect class the repo already names elsewhere: "every test in this repository checks the mechanism; none checks the attachment." |

**Note on the blast radius.** API-A is bounded by the JWT requirement and by
`tenant_id` coming from claims rather than the query, so it is a
least-privilege widening rather than an unauthenticated hole: a legacy token
(`permissions: None`) already reads everything by design, and an admin token is
meant to reach this route. The affected population is exactly the tokens the tier
system was built to narrow.

**No probe was needed.** Both findings are structural (a missing map entry and a
test that does not read its own subject), confirmed by reading the route table and
the map side by side; no test file was modified and `git status --porcelain --
crates/kasirmu-api` is empty.

---

## 16. kasirmu-local-api — reviewed 24-09-26

The whole crate is one 546-line `src/lib.rs` plus its test file — read in full.

**Verified:** `cargo test -p kasirmu-local-api --all-features` → **18 passed, 0
failed**. `cargo clippy -p kasirmu-local-api --all-targets --all-features` →
**1 warning (its own, LAPI-A)**; the `-D warnings` run fails on that plus
`kasirmu-core`'s CORE-C.

**Good:** this is the most carefully-reasoned small crate in the sweep. Two
boundary guards each carry a full argument for their existence:
`reject_foreign_tenant_writes` (C34) explains the brick-the-install hazard — the
shared write routes stamp the request's tenant claim, and a non-default claim
would make the *next launch* fail `check_tenant_integrity` — and correctly gates
writes only, since a read cannot plant the row. `mark_single_tenant` (C39) closes
the other half at the mint. The guard admits exactly two tenant values (`None` and
`"default"`) rather than "not empty", with the reasoning that `Some("")` would
stamp `tenant_id = ''`, which the boot check rejects identically. The per-install
secret is 32 CSPRNG bytes (replacing a two-UUIDv7 construction whose timestamps
added structure without entropy), it is on `SECRET_KEY_DENY_LIST`, and
`local_api.*` is refused on every bulk lane — verified in `kasirmu-cli`,
`kasirmu-bridge` and `platform-core`. `bearer_claims` takes `HeaderMap` rather than
`Request` with an explicit note that `Body` is not `Sync` and would make the future
`!Send` — a real async-correctness detail most code misses. CORS is an empty
allowlist (fail-closed), the admin key and signing secret are the same value, and
terminal client-credentials are disabled on this surface.

| ID | Sev | Location | Finding |
|---|---|---|---|
| LAPI-A | INFO | `src/lib.rs:182-185` | **`cargo clippy -p kasirmu-local-api --all-targets --all-features -- -D warnings` fails on this crate's own code.** `clippy::doc_lazy_continuation` at `:185` — the doc comment on `bearer_claims` wraps to a line beginning with `- it never turns a rejection into a different rejection, only adds one of` followed by `/// its own.`, which clippy reads as a lazily-continued list item. Trivial to fix (indent the continuation), but it means the house rule "clippy must pass" is broken here as well as in `kasirmu-core` (CORE-C). |

**On the C34/C39 guards, one thing worth recording.** They are correct as
written, and the reasoning is unusually complete. The residual I would flag for a
future pass is that both are *additive* boundary layers applied **outside** the
router (`lib.rs:441-456`), which is the right place given the router is shared with
the cloud server — but it also means the protection lives in this crate while the
routes it protects live in `kasirmu-api`. If the shared router gains another tenant-
stamping write route, the guard still covers it (it keys on the method and the
claim, not the path), which is exactly why it was written that way.

**No probe was needed.** Findings are a clippy run and code reading; no test file
was modified and `git status --porcelain -- crates/kasirmu-local-api` is empty.

---

## 17. kasirmu-bridge — reviewed 24-09-26

**Scale, stated honestly.** 33,289 production lines across 70 files (plus 34,075
test lines) — the largest crate in the sweep, and larger than `kasirmu-core`.
**Read in full:** `lib.rs`, `ctx.rs` (597), `topology/revisions.rs`. **Swept
mechanically across all 70 production files:** `unwrap`/`expect`, float usage, and
transaction discipline. **Not read line-by-line:** the remaining ~66 modules
(`pos.rs` 2,149, `staff.rs` 1,607, `auth.rs` 1,363, `settings.rs` 1,336,
`data.rs` 1,188, `topology/commands.rs` 1,117, and the rest). Findings below are
what this pass established; elsewhere means *not yet examined*, not *clean*.

**Verified:** `cargo test -p kasirmu-bridge --all-features` → **1384 passed, 0
failed**. `cargo clippy -p kasirmu-bridge --all-targets --all-features` → no
`kasirmu-bridge` diagnostics.

### House-rule sweeps

| Rule | Result |
|---|---|
| **No production `unwrap`/`expect`** | **Holds — 4 total in 33,289 lines**, and all four are justified: `picker.rs:50` is the RFC 2104 HMAC invariant; `pos.rs:175,2156` are `Percentage::new` calls the preceding lines validate to `0..=100` with a `SAFETY` comment; `audit.rs:260` is inside a doc comment, not code. |
| **Money is `i64`, never float** | **Holds.** All 13 float mentions are image-encode quality (`products_images.rs` `f32`), topology canvas geometry (`topology/model.rs` `f64` x/y with an explicit NaN/Infinity serialisation guard), or a derived `popularity_score`. No float touches a stored amount. |
| **DB writes inside a transaction** | **Holds.** One file flagged (`topology/revisions.rs`, 3 `execute` calls) and it is correct by design — `cleanup_old_topology_revisions` documents exactly why no transaction wraps its per-branch loop: the `diagram IS NOT NULL` guard makes a re-run a no-op, so a partial failure leaves work the next 300 s tick finishes, and holding the global write lock across all branches is the worse trade. The two other `execute` sites there take an explicit `&Transaction<'_>`. |

**Good.** `BridgeCtx` is a careful design: it borrows rather than holding `Arc`s so
a shell that re-assigns `db_manager` is seen by the next call, and it holds no
tauri type so the whole surface is testable headless. The session-account
revalidation window is unusually well-argued — it explains why the *first* resolve
only starts the window (a login already filtered `deleted_at`/`is_active`, so a token
cannot be born revoked), why it uses `try_lock` and not `blocking_lock` (the latter
aborts inside a tokio runtime), and why a busy DB fails **open** with a log rather
than turning a transient hiccup into a mass logout. The side map is keyed by the
identity DB's `Arc` pointer so the same token string against a different database
never inherits another window, and the test hook is a thread-local so a shortened
window cannot leak into a parallel test. Expired-token removal masks the token with
`mask_token` on the way into the log, with the bearer-credential reasoning stated.

**No findings in this pass.** That is a statement about *coverage*, not about the
crate: 66 modules of `pos`, `staff`, `auth`, `settings`, `data`, `sync`, `license`,
`inventory`, `topology` and more were not read. `kasirmu-bridge` deserves the same
second pass `kasirmu-core` does, and for the same reason — it is where the command
bodies actually live.

**No probe was needed.** Findings are three mechanical sweeps plus a full read of
the two files that define the crate's contract; no test file was modified and
`git status --porcelain -- crates/kasirmu-bridge` is empty.
---

## Pass 35 — `license_verification.rs` (1,194) and the memo store-DB guard

**Method:** full module read of `crates/kasirmu-core/src/license_verification.rs`,
then a hypothesis-driven trace of the `store_db_exists` guard in
`crates/kasirmu-bridge/src/memo.rs`.

### Cleared: `license_verification.rs`

| Surface | Verdict |
|---|---|
| `verify_license_signature` | Clean. The `#[cfg(debug_assertions)]` sentinel short-circuit is documented as debug-only; the release policy lives in `TenantSubscription::verify_signature` (`subscription.rs:534`) and honours the sentinel only for `tier_key() == "free", so a sentinel-signed *paid* row falls through to base64 decode and is rejected. |
| `verify_crl_signature` / `_with_pem` | Clean. Real PKCS1v15 + SHA-256 verify against the embedded PEM **before** the payload is parsed — parse-after-verify, not before. |
| `is_revoked_in_crl_payload` | Clean. Tenant, device, and license key by exact value *and* SHA-256 digest. |
| `apply_crl_to_cache` | Clean. Delegates to `refresh_subscription_status_from_server` instead of duplicating the revocation write, so the CRL path and the status path cannot drift. |
| `apply_license_verdict_to_cache` | Clean. Cache write precedes the return by design (section 2.5 ordering), fail-open on write failure, `hardware_verified == Some(false)` folded into `device_revoked`. |
| `store_subscription` | Clean, and the `tenant_subscription.api_key` cleartext window is **already documented** at lines 1004-1024 as parked, with its reason (dropping the column mutates hosted merchant DBs). Not a new finding. |

### Disproved lead: the `store_db_exists` guard in `store_registered_terminals`

**Hypothesis (WRONG).** `crates/kasirmu-bridge/src/memo.rs:254` short-circuits on
`!store_db_exists(store_id)`. I claimed a fresh install's store DB does not exist
when the first memo is published, so a store-registered terminal would be silently
un-mirrored and the memo delivered to nobody.

**How it was tested.** Reproduced the production wiring in a new test: a global DB
carrying the provisioned baseline, plus a `StoreDatabaseManager` over a directory
with **no** `store-a.sqlite`, then ran the real `register_terminal_scoped` and
`publish_memo_scoped`. Measured at publish time:

```
DBG store_id=store-a store_db_exists=true    <- the guard is SATISFIED
DBG foreign_keys=1
DBG recipients-rows=1
DBG global-terminals-AFTER=1
DBG registered-in-global=1                   <- the mirror happened
```

**Why the premise fails.** `register_terminal_scoped` is a *scoped* command: it
calls `open_store`, which **creates** `store-<id>.sqlite` before publish ever runs.
So the 'store DB absent' window cannot survive any terminal registration — and if
no terminal was ever registered there is no terminal to miss, in which case the
zero-recipient fan-out refusal fires correctly. The guard is sound.

**Kept anyway, as pins rather than repros.** Two tests added to `memo_tests.rs`.
They pass against HEAD and are documented as regression pins for a guard that is
easy to invalidate by moving the fan-out off the global table:

- `publish_resolves_the_store_terminals_when_the_store_db_is_not_open_yet`
- `publishing_from_a_store_whose_db_is_absent_still_reaches_global_terminals`

Harness deltas, kept minimal: `mod testing` widened to `pub(crate)` and
`unique_store_dir` to `pub(crate)`, so a test can build the production directory
shape. No `pub` was introduced.

**Lesson (recurring).** A setup command that *exercises the code under test* can
erase the very precondition the test is built on: `register_terminal_scoped`
created the store DB the hypothesis needed to be absent. Probe the precondition
**at the moment of the act**, not at setup.

**Tally:** 19 findings fixed (5 HIGH), 8 leads disproved.

---

## Pass 36 — `modules/reporting` / `loyalty` / `staff`: the write-only projection

### MSL-11 (MEDIUM, FIXED): `SaleCompletedReporter` wrote a table nothing reads

`platform/startup/src/lib.rs` subscribed `modules_reporting::handlers::SaleCompletedReporter`
to the live `sale.completed` topic. Every completed sale appended a row to
`report_sales`. Three independent problems, all verified:

1. **The table has one writer and zero readers.** A whole-workspace grep for
   `report_sales` returns the DDL, the INSERT, and the handler's own tests —
   nothing else. No Rust path, no UI path (`ui/` has **0** hits), and no export
   path ever selects from it. The one apparent exception,
   `custom_report_sales_basic`, is an unrelated export test whose *function name*
   contains the substring.

   The sibling handlers on the same topic are the control group, and they prove
   this is not a convention: `AuditLogHandler` writes `audit_log` (**35** readers),
   `LoyaltyEarnHandler` writes `loyalty_accounts` (read by the loyalty engine), and
   `SaleSyncEnqueuer` writes the sync queue (drained by the sync daemon).
   `report_sales` is the only write-only table of the four.

2. **A lazy `CREATE TABLE IF NOT EXISTS` ran on every sale.** The handler called
   `ensure_table` at the top of `handle`, so every completed sale paid a DDL
   batch prepare on the hot path — the `perf: DDL per event` note the 25-07
   audit already recorded and left.

3. **It discarded `event.store_id`.** `SaleCompleted` carries `store_id`
   (`foundation/src/events.rs:18`), and the handler holds the **global identity**
   DB connection (`open_handler_connection(state.db_path)`, where `db_path` is
   `<app_data_dir>/kasir.db`). So in multi-store mode every store's sales landed
   in one shared table with no store attribution — the exact defect CORE-F fixed
   for `SaleSyncEnqueuer` in this same audit.

**Why removing it is correct rather than a stopgap.** The aggregates it claimed to
serve already exist, correctly, in `crates/kasirmu-core/src/db/reports/revenue.rs`:
`daily_revenue` reads `sales`/`refunds` directly, groups **BY CURRENCY**, applies
the store's UTC offset (REP-03), joins refunds `FULL OUTER` so a refund-only day
still yields a row (REP-04), and validates its date bounds. A projection table can
only ever be a stale duplicate of that.

**What changed.** The handler, its `report_sales` DDL, its 5 tests, and the startup
subscription are gone. `modules/reporting/src/handlers.rs` is kept at the same path
as an intentionally empty module so the crate layout stays stable. Module docs in
`lib.rs`, the subscription site, and `README.md` were corrected — the README had
documented the dead handler as live.

**Regression pin.** `platform/startup/src/startup_tests.rs::report_sales_projection_stays_removed`
walks every `.rs` file in the workspace, **strips line comments**, normalises
whitespace, and asserts no file outside a two-entry allowlist mentions the table.

**The pin was itself a caught evadable guard.** My first version exempted
`platform/startup/src/lib.rs` wholesale. A deliberate probe — `let _probe =
"INSERT INTO report_sales (sale_id) VALUES (?1)";` inserted at that path —
**passed** the pin. That is the fourth instance of this class in the audit (after
`pos_tests`, `data_tests`, `terminals_tests`), with the same root cause every time:
a blanket exemption wider than the thing being exempted. Fixed by matching on
**comment-stripped code** rather than by exempting files, and by dropping every
exempted path that could host a real writer.

Proof the corrected pin bites: with the probe present it FAILS naming
`platform/startup/src/lib.rs`; with the probe removed it passes. A floor
(`scanned >= 200`) stops it passing vacuously if the walk breaks. The pin also
documents that a Windows backslash literal in `ends_with` silently never matches.

### Cleared / recorded

- `modules/loyalty`: `models.rs` is exemplary — the MSL-10 `GiftCard.pin` fix is
  real (`skip_serializing` + `default`) and pinned by a test that also proves a
  legacy payload still deserializes to an empty pin. `earn_multiplier_millionths`
  is fixed-point i64, never a float. The real earn/redeem logic is in
  `kasirmu-core/src/db/loyalty.rs`.
- `modules/loyalty`'s own `LoyaltyRepository`/`LoyaltyService` have **zero
  production callers** — only their own tests. Same for `StaffRepository` and
  `ReportingRepository`.
- **`db/mod.rs:197` is misleading for reporting, and was left as an open note.**
  The ADR-#30 note names `ReportingRepository` among the repositories new code
  should prefer, but its `generate_daily_report` is materially worse than the real
  implementation: it hardcodes `Currency(*b"USD")` instead of parsing the sale
  currency, ignores the store's UTC offset, and counts refunds as revenue. Core's
  own convention is to *parse* the code and fall back to USD (`gift_cards.rs:24`,
  `loyalty.rs:21`, `email_report.rs:748`), so the hardcode is a local deviation,
  not a repo-wide one. Unmoneyed only because both are dead. **Not fixed** —
  out of this pass's scope and a doc/decision call.
- Eight modules export `*Repository`/`*Service` with no callers outside their own
  crate: `staff`, `reporting`, `tax`, `terminal`, `settings`, `sales`, `inventory`,
  `crm`.

**Tally:** 20 findings fixed (5 HIGH), 8 leads disproved, 1 pin hardened after it
was proven evadable.

---

## Pass 37 — `sync_client.rs` (949): a transport error destroyed the offline sale queue

### MSL-12 (HIGH, FIXED): `mark_all_failed` on a transport error made the push queue terminal

`sync_pending`'s error arm called `mark_all_failed`, which writes
`status = 'failed'`. **Nothing in this repository ever writes `status = 'pending'`
again** — a whole-repo grep for `SET status = 'pending'` returns **zero** hits — and
`list_pending_offline` selects `status = 'pending'` only. So a `failed` push item is
**terminal**: the queued sale never reaches the cloud again, silently and permanently.

A transport error was routed into that arm. A dropped connection, a 502 from a
restarting container, or a build with `sync-http` compiled out are all conditions
under which the server **never saw the item** — they are not verdicts on it.

**The divergence that proves the intent.** The SQLite daemon already refuses this
policy on the identical failure: `daemon_tick.rs`'s `Err(e)` arm does
`pushed = 0; sync_error = Some(...)` and never marks anything, and its plan-gate
sibling in the same function keeps items `pending` with the comment "a plan gate is
not a failure". Three shells (`kasirmu-core`, `kasirmu-bridge`, `apps/mobile-tauri`)
each carried their own copy of the destructive arm — five call sites in total — while
the daemon, the one path that runs every 60-120s, had it right.

**Two independent authors had already written the property down without acting on it.**
`sync_client.rs:324` says *"push-side `failed` items have no requeue path, so marking a
successful replay `failed` would strand it permanently"*, and `daemon.rs:236` repeats
*"push-side failed items are terminal (no requeue)"*. Both treat it as a constraint to
route around; neither asked whether the transport arm should be subject to it.

**What changed.** A new shared `sync_client::undelivered_batch(error) -> SyncAttemptResult`
holds the one policy (report the error, touch no rows, carry the plan-gate arm) and all
five call sites route through it, so the shells cannot drift again. `mark_all_failed`
remains for callers holding a genuine per-item verdict and now says so in its doc.

**Test.** `sync_pending_keeps_items_pending_on_a_transport_error` asserts the item is
still returned by `list_pending_offline` after a connection-refused. It was written
FIRST and observed to FAIL against the old code (`left: 0, right: 1` — the item had
been marked and dropped out of the retry set), then pass after the fix.

**Two existing tests pinned the destructive behaviour and were corrected, not deleted.**
`sync_pending_marks_items_synced` asserted `failed == 1` and `status == Failed` for a
missing server — despite its name it never tested syncing. `sync_pending_multiple_items`
asserted `failed == 2`. Both now assert the items stay `pending`, with the reasoning in
the test body and a pointer to the new case.

**Left alone, recorded:** `platform/sync/src/image_push.rs` also calls its own
`mark_all_failed` on a network error, but that is a hash-indexed image drain with its own
`enqueue`/`drain` cycle, not the sale queue — a different lifecycle that does not share
`list_pending_offline`. Its `drain_once_enqueues_and_marks_failed_on_network_error` test
still passes. If the image drain loses retries the same way, that is its own finding.

**Verified:** 52 `sync_client` tests, 9 bridge `offline::` tests, 427 `platform-sync`
tests all pass; clippy clean on the touched crates (`sync.rs:74` is another agent's
committed warning, untouched).

**Tally:** 21 findings fixed (6 HIGH), 8 leads disproved.

---

## Pass 38 — `subscription.rs` (1,215): the grace engine ignored the server's explicit verdict

### MSL-13 (HIGH, FIXED): `status = 'expired'` kept the PAID tier

`TenantSubscription::is_within_grace_period_at` derived its answer from date
arithmetic and carved out only `canceled` and `revoked`. Everything else fell
through to the date test, so a row the **license server had explicitly marked
`expired`** — with an `expires_at` still in the future — was "within grace".

Because `effective_tier_at` is a second reader of that same decision, the row
kept its **paid** tier. The consequence is not cosmetic; `effective_tier` is the
source of truth for:

- `quota_gate::resolve_tier_fail_closed` (:60) — the central quota gate, so an
  expired Enterprise tenant got 99 locations / 99 POS instances;
- `crates/kasirmu-api/src/routes/products.rs:280`;
- `crates/kasirmu-bridge/src/{history,workspaces,topology/commands}.rs`;
- `entitlements::from_subscription` — which publishes **both**
  `tier: effective_tier()` and `state: lifecycle_state()` in one struct, so the
  UI received `tier: Enterprise, state: Expired` side by side.

**How it surfaced.** Not by reading the code — by writing a matrix test that
asserted the module's OWN documented invariant. `lifecycle_state`'s doc claimed
the two engines "mirror exactly so the reported state can never disagree with
`effective_tier`", and no test checked it directly. The matrix walked 7 statuses
× 6 tiers × 6 expiry shapes (252 cells) and named the first disagreeing cell.

**The statuses, measured before the fix** (grace vs lifecycle):

| status | `is_within_grace_period` | `lifecycle_state` | before MSL-13 |
|---|---|---|---|
| `expired` | **true** | `Expired` | paid tier retained — the bug |
| `paused` | **true** | `Paused` | paid tier retained — the bug |
| `canceled` | false | `Canceled` | agreed |
| `revoked` | false | `Revoked` | agreed |
| `grace_period` | false (once dated) | `Grace` | by design, kept |
| unknown | true | `Unavailable` | by design, kept |

`expired` and `paused` are now honoured by both engines: an explicit
server-written verdict beats the date arithmetic, because the date logic DERIVES a
verdict while these statuses ARE the verdict. `grace_period` is deliberately NOT
in that set — it is the server saying the row IS in grace.

**Two design decisions checked rather than assumed.** `pos_read_only`'s own doc
(:1048) says "`Canceled`/`Paused` revert entitlements to Free (Free can still
sell)", which is why `paused` belongs in the never-within-grace family rather
than being a trading state. And I did NOT add `lifecycle_state_for_connection`:
`pos_read_only_for_connection` already supplies the ledger-time path for the
enforcement decision, so a third ledger variant would be a new public surface
with no caller.

**Test.** `server_expired_status_does_not_keep_the_paid_tier` asserts an
Enterprise row with `status = 'expired'` and a future date resolves to Free. It
was written first and observed to FAIL (`left: Enterprise, right: Free`), then
pass. `lifecycle_state_and_grace_period_agree_except_for_the_documented_carve_outs`
replaces my earlier, WRONG version of the same matrix: that one asserted a
usable-set equivalence and failed on `paused`/`canceled` — because *I* had assumed
the two engines agreed on "usable" when the design deliberately has them ask
different questions. The final test bounds the equivalence to the two remaining
documented carve-outs and asserts nothing vacuous.

**A false doc claim corrected.** `lifecycle_state`'s paragraph promised an
equivalence the code never implemented; it now states the real contract and names
the test that measures it.

**Verified:** 136 `subscription::` tests and the full `kasirmu-core` suite pass
with zero failures; clippy clean on core (`kasirmu-bridge`'s `sync.rs:74` is
another agent's committed warning, untouched).

**Tally:** 22 findings fixed (7 HIGH), 8 leads disproved.

---

## Pass 39 — the second-derivation class: one predicate written three times, and two false alarms

This pass started from the method that produced MSL-12 and MSL-13: a decision made
in one place while a second place derives it independently. It found one latent
structural risk and one measured flaky test — and two `as_str` leads that turned out
to be MY test asserting a contract that never existed.

### MSL-15 (LOW, FIXED): `{Active, Grace}` was written out three times

The set of lifecycle states that keep entitlements flowing existed as a literal in
three places: `Entitlements::addon_grant_flows` (`entitlements.rs:118`),
`explain_availability`'s `lifecycle_denies` (`availability.rs:385`), and the verdict
test. All three agreed, so this is LATENT, not live — but three copies of one
predicate are three chances to drift, and `availability_tests.rs:276` already
documents the exact hazard for one variant (`Revoked` was absorbed by the allow-list
with no compile error).

**Fix.** One definition, `SubscriptionLifecycleState::grants_entitlements`, on the
type that owns the vocabulary. Both consumers delegate. `every_lifecycle_state_
declares_whether_it_grants_entitlements` walks all seven variants (named one by one,
so a new variant is a compile error there) and asserts each consumer agrees with the
shared predicate.

### MSL-16 (LOW, FIXED): `mark_push_failure_bumps_attempts` failed ~1 run in 60

**Measured, not reasoned:** 60 consecutive runs produced exactly 1 failure. The cause
is in the TEST, not the code. `mark_push_attempt` uses AWS full-jitter —
`uniform(0, min(30min, 60s * 2^attempts))` — so at `attempts == 0` the draw is
`uniform(0, 60)` seconds. A draw of ZERO schedules the row for NOW, and
`peek_push_batch` selects `datetime(next_attempt_at) <= datetime('now')`, which is
then true. The test asserted an empty batch unconditionally.

**Fix.** The test now pins the guarantee the code actually makes — the row is never
scheduled BEFORE it was enqueued, and `peek` excludes it whenever the draw was
non-zero — asserting the genuine disjunction instead of a promise the jitter does not
make. Re-measured: **0 failures in 40 runs**. A test that fails randomly is worse
than no test, because it teaches the reader to re-run rather than to look.

### Two `as_str` leads pursued and DISPROVED — both were my tests' fault

Worth recording because the reflex (found a failing assertion, reached for a
production edit) was wrong twice in a row.

1. **`every_lifecycle_state_declares...` reported `Entitlements` and the shared
   predicate disagreeing about `Grace`.** My fixture wrote `state.as_str()` into the
   `status` COLUMN, and the reader matches the SERVER's vocabulary — where the
   string is `grace_period`. `Grace.as_str()` is `grace` (the WIRE form), which the
   reader correctly fails closed to `Unavailable`. Fixing the fixture to use the
   column vocabulary made it pass; no production change was warranted.

2. **A round-trip test `lifecycle_state_at(as_str()) == self` failed on `Grace`.**
   I nearly filed this as a defect. It is not: `as_str` and `lifecycle_state_at`
   speak two different vocabularies and only overlap on the five statuses spelled
   identically. Confirmed against the client: `ui/src/api/subscription.ts:14` types
   the union with `'grace'` and `SubscriptionContext.test.tsx` asserts
   `state === 'grace'`, so `as_str`'s value is RIGHT for the wire; the licensing
   layer's `GracePeriod` (camelCase, `kasirmu-bridge/src/license.rs`) is a third
   spelling on a third axis. The test was replaced by one pinning BOTH vocabularies
   and the deliberate non-round-trip between them.

**Lesson.** A failing assertion is evidence about MY test as much as about the code.
Both false alarms came from a fixture that invented a contract — round-tripping two
vocabularies that were never meant to convert. Check the client that consumes the
value before calling the value wrong.

### Cleared

- `crates/kasirmu-core/src/db/tax/scopes.rs` (962) — exemplary. `location_legal_entity`
  derives the entity from the location row specifically so a caller cannot claim one
  its branch lacks; the window's `effective_to` is documented EXCLUSIVE and
  `validate` refuses an empty period; a stored date that does not parse is SKIPPED
  rather than trusted or rewritten; `parse_effective_date` is strict (rejects RFC3339,
  `YYYY-M-D`, trailing space, month 13) and compares as `NaiveDate`, not as text.
  The caller-owns-the-business-date deferral names the open timezone question and
  refuses to invent a policy inside money math.

**Tally:** 24 findings fixed (7 HIGH), 10 leads disproved.

---

## Pass 40 — `topology.rs`, the API spec, and the terminal-secret timing lead

### Disproved lead #11 (the most instructive one): the terminal secret compare is NOT a timing oracle

`crates/kasirmu-api/src/routes/terminals.rs:79` looks up a terminal with
`WHERE terminal_id = ?1 AND secret_hash = ?2` — a plain SQL `=` on a secret digest.
The codebase has a documented, enforced convention of constant-time secret comparison:
`Mac::verify_slice` in `bridge/terminals.rs:129`, `bridge/picker.rs:79`,
`bridge/workspaces.rs:823`, and `api/routes/tokens.rs:133`, where API-2 fixed exactly
this shape and `tokens_tests.rs:257` pins it. So this looked like the missed sibling.

**It is not, and the distinction is the transferable part.** The bridge's own doc
(`bridge/terminals.rs:79-86`) states the criterion: the dangerous shape is
*"re-sign and compare the two hex strings"*, because there the STORED value's bytes are
steerable — they are the HMAC of attacker-influenced input, so a forger can walk the
prefix one hex character at a time. Here:

- the stored value is `SHA-256(secret)` where `secret` is `generate_device_secret()` →
  `Uuid::new_v4().simple()`, **server-generated and never returned to the attacker**
  except once at registration;
- the candidate is hashed too, so BOTH sides of the comparison are uniform 64-char
  digests with no steerable prefix;
- and the row is reached by `terminal_id`, which is the PRIMARY KEY, so an attacker must
  already know the exact id.

A byte-at-a-time oracle needs the attacker to control the bytes being compared. Here
they control neither side's content and cannot even influence the digest. Non-constant
time is fine because there is nothing to learn. **A constant-time comparison is not a
reflex; it is required when an attacker-chosen value is compared against a secret, and
the digest indirection is precisely what removes that property.**

The path is also better tested than I assumed before looking: `terminals_tests.rs`
covers plaintext-never-stored (asserting the hash does not even EMBED the secret, `:236`),
rotation invalidating the old secret, digest stability, and correct-secret-only matching.

### Cleared: `crates/kasirmu-core/src/topology.rs` (832)

Pure semantic-JSON validation — no DB, no money, no authz. Notable for its own rigour:
every gate carries the ADR clause that added it and the defect it closes, including
`duplicate-node` (an `or_insert` that "SILENTLY DROPPED" a node and then validated the
collapsed graph — the one defect no later gate can recover from) and
`multiple-ticket-inputs` (present in the TypeScript validator, absent here). It also
removes a hand-built set with the note *"Two correct copies are still two copies"* — the
same rule this audit has been applying. Direction is deliberately excluded from the
location-wire gate because the frontend treats it as presentation-only.

### Cleared: `crates/kasirmu-api/src/spec/` (1,428)

Hand-written OpenAPI. `spec_tests.rs` verifies the STRUCTURAL properties (every `$ref`
resolves, `x-oz-scope=both` on every base operation with a floor, no cloud-only path
leaked into the shared document, Parameter Objects not parked under `components/schemas`,
pagination refs moved with the objects). The factual claims I spot-checked hold:
"only its SHA-256 hash is persisted" is true (verified at `terminals.rs:156-196`), and
the rotation-without-409 behaviour matches the handler.

### Cleared: `crates/kasirmu-core/src/db/popularity.rs` (832)

Local analytics only (ADR #37), not money. Checked the one thing worth checking — that
the single-SKU path (`recompute_popularity` → `sale_day_counts`, `activity_day_counts`)
and the full pass (`recompute_all_popularity`) bucket days identically. They do: all
three use `strftime('%Y-%m-%d', created_at)` with the same `window_modifier()`. UTC
bucketing is uniform across every reader, and `days_ago` fails out-of-range days to
`i64::MAX` so the formula window drops them rather than scoring them.

**Tally:** 24 findings fixed (7 HIGH), 11 leads disproved.

---

## Pass 41 — `db/audit.rs` (783): the audit trail could be erased through a settings row

### MSL-17 (HIGH, FIXED): every ingest lane could forge the sweep marker

`crates/kasirmu-core/migrations/20260920_audit_retention.sql` replaces the
unconditional `audit_log_immutable_delete` trigger with a sweep-gated one: it raises
UNLESS the `settings` row `audit.retention_sweep_active` exists. The design is sound
as written — the sweep sets and clears the marker inside ONE transaction, so a crash
rolls it back with the deletes and another connection never sees uncommitted state.

**The hole is the policy on that key, not the trigger.** `IngestPolicy::admits`
(`platform/core/src/settings/raw.rs:663`) returned `true` for it in **ALL THREE**
lanes — including the two that carry attacker-authored data. Measured directly:

```
DBG PortablePackage=true RemoteSync=true TrustedLocal=true
```

So a `.kasirpkg` import or a remote-sync payload could write the marker on its own
connection and leave it there. The transaction discipline stops a COINCIDENT write;
it does not stop a deliberate one. With the marker present the trigger no longer
fires, and the audit trail — the record the trigger exists to make immutable — is
deletable.

**Proved end-to-end, in two halves.**

1. `platform-core::settings::raw_tests::the_audit_sweep_marker_is_refused_by_the_untrusted_lanes`
   asserts both untrusted lanes refuse the key and `TrustedLocal` admits it. Written
   FIRST and observed to FAIL on the `PortablePackage` assertion.
2. `kasirmu-core::db::audit::tests::a_forged_sweep_marker_defeats_audit_immutability`
   proves the consequence against the real trigger: baseline DELETE aborts
   (`"audit_log entries are immutable"`), then after an ordinary committed
   `Settings::set` of the marker the same DELETE succeeds (`cleared == 1`) and the row
   is really gone (`audit_count == 0`). It passes, which is the finding.

**Fix.** The marker joins `is_manager_owned_key`, so both untrusted lanes refuse it
while `TrustedLocal` keeps admitting it — the sweep writes it locally. Re-measured:
`PortablePackage=false RemoteSync=false TrustedLocal=true`. The constant now lives once
in `keys::AUDIT_SWEEP_MARKER_KEY`, and the test asserts it equals the string
`kasirmu-core` writes (`Store::SWEEP_MARKER_KEY`), because the two crates cannot share
it — `kasirmu-core` depends on `platform-core`, so the reverse edge would be a cycle.
That cross-crate duplication is the remaining seam and is now pinned by assertion.

**Why the existing tests missed it.** `audit_retention_trigger_still_blocks_direct_delete`
asserts a plain DELETE aborts — correct, but it never writes the marker first, so it
tests the trigger in the one state an attacker is not limited to. The new case adds the
single missing step.

### A self-inflicted error worth recording

My first attempt to append that test matched an anchor (`let conn = fresh();`) that also
occurs inside `audit_retention_bad_now_timestamp_fails_closed`, so the edit spliced the
new test INTO the middle of a live function — the new test then ran zero times (3303
filtered, 0 executed) instead of failing loudly. The repair restored the interrupted
function and appended at the true end of file. **A test that silently does not run is
worse than a failing one**, and the only reason it was noticed is that the run reported
`0 passed` for a filter that should have matched. Always check that a new test is
actually COLLECTED, not merely that the suite is green.

**Tally:** 25 findings fixed (8 HIGH), 11 leads disproved.

---

## Pass 42 — `sales_lifecycle.rs` (793): the pending-sale void left no trace

### MSL-18 (MEDIUM, FIXED): `void_pending_sale` contradicted its own module invariant

The module header states the invariant plainly (`sales_lifecycle.rs:9-11`): *"every
status transition bumps `version` inside a transaction; voiding never adjusts inventory;
**voids write audit entries**."* Its sibling `void_sale` honours it — line 829 writes
`sale.void` with the reason, the user and the total, and that action is what
`audit_integration.rs` asserts on.

`void_pending_sale` (line 620) wrote **no audit row at all** while doing strictly more
reversible work than `void_sale`: it iterates `deduction_locations` and credits stock
back at every original source, cancels KDS tickets in the ghost window, then flips the
row to `voided`. It is reachable from the register UI (`ui/src/api/sales.ts:395`) behind
`SALES_PROCESS`. So an operator asking *who voided this sale?* got an answer for a
completed sale and silence for a pending one — and the pending path is the one the
payment-failure fallback takes.

**Test.** `void_pending_sale_writes_an_audit_entry` drives the real path
(`complete_sale_deduction` → `void_pending_sale`) and counts `sale.void` rows for the
sale. Written FIRST and observed to FAIL (`left: 0, right: 1`), then pass.

**Fix.** The audit row is written through `log_audit`, which JOINS the caller's
transaction rather than opening its own, so it commits or dies with the void — the same
join `void_sale` relies on. The reason is recorded as a
`"reversal": "pending_sale_void"` marker rather than free text, because this method's
two callers (the UI failure path and the stale-pending reaper) pass no user-supplied
reason, and the reaper is not a user at all. The actor is `system` for that reason.

**A duplicated doc block, left alone.** `find_stale_pending_sales`'s doc comment appears
twice (`:717-722` and `:723-732`), the second nearly identical to the first. Harmless —
rustdoc renders the union — and deleting it is a pure cosmetic diff on a line I have no
other reason to touch. Recorded rather than actioned.

### Disproved lead #12: the negative-stock trigger is not the MSL-17 shape

`20261012_stock_summary_qty_nonnegative.sql` permits a negative `stock_summary.qty` when
a `workspace_inventory_locations` binding has `allow_negative_stock = 1` — structurally
the same "security gate keyed on a row another lane can write" shape as MSL-17. It is
NOT the same class:

- `allow_negative_stock` is a **documented shipped feature** (ADR 2026-07-18 §476;
  `LocationPicker.tsx:429` renders the badge), so forging it grants a capability the
  product intends to grant, rather than defeating a guard;
- the binding write is gated on `INVENTORY_LOCATIONS_MANAGE` through a session-resolved
  store-scoped command (`bridge/inventory.rs:277-289`), so the forgery requires the
  stock-policy authority the feature belongs to anyway;
- the trigger is a *backstop* over Layer 1, not the only guard. Verified rather than
  assumed: `adjust.rs:221-236` initialises `allow_negative = false` and can only set it
  from a binding, so a location with no binding is refused by
  `InsufficientStockAtLocation` in Rust before the trigger is consulted. The migration's
  claim that an unbound location has "no opt-out to violate" is accurate.

The migration itself is a model of the genre: it names the `CHECK (qty >= 0)` it rejected
AND the test that would have broken, states what it does not guarantee (ledger/rollup
drift, which the C12 variance report exists to surface), and explains its one refinement
of the literal predicate.

**Tally:** 26 findings fixed (8 HIGH), 12 leads disproved.

---

## Pass 43 — `db/stock_transfers.rs` (765): an empty transfer could be claimed as received

### MSL-19 (MEDIUM, FIXED): zero lines means a false `received` state

`receive_transfer` derives the final status from the transfer's LINES:

```rust
all_received     = COUNT(*) WHERE transfer_id = ? AND received_qty < qty  == 0
has_any_received = COUNT(*) WHERE transfer_id = ? AND received_qty > 0   > 0
final = if all_received { received } else if has_any_received { received_partial } else { in_transit }
```

On a transfer with **zero lines**, `all_received` counts 0 rows and is therefore true,
while `has_any_received` is false. The status resolves to `received`: a completed
transfer that moved nothing. Nothing required a line to exist — `create_transfer` takes
a `lines` slice with no non-empty guard, `add_transfer_line` only checks `status =
'draft'`, and `send_transfer`'s `qty <= 0` guard is **per-line**, so on an empty transfer
the loop body never runs and the guard is vacuous.

**Measured, not reasoned.** `an_empty_transfer_cannot_be_claimed_as_received` created a
transfer with `&[]`, sent it, and received it: it came back `"received"`. Written first,
observed to fail, then fixed.

**Reachability, stated honestly.** The shipped UI guards its own button —
`WarehouseConsole.tsx:164` returns early when `session.isEmpty` — but that is a
client-side check on a payload the API accepts directly, and the bridge validates
locations and terminals while never validating the line set
(`bridge/stock_transfers.rs:158-171`). The empty array is in fact the SHIPPED call shape:
`WarehouseConsole.tsx:173` passes `[]` to `create_stock_transfer_scoped` and then appends
lines one at a time in a loop at `:175-183`. A mid-loop failure leaves a live transfer
with partial lines. So the defect is reachable from the wire even though the happy-path
button is guarded.

**Fix, at the layer that owns the invariant.** `send_transfer` refuses a transfer with no
lines. Refused THERE rather than at `receive_transfer` because that is where the in-transit
state is created: if a transfer can never enter `in_transit` empty, no later step has an
empty one to mishandle. The invariant belongs where the data is written, not where the
button is clicked.

The test now pins three things: the send is refused with `field: "lines"`, the transfer
**stays `draft`** (a refused send must not advance the lifecycle), and the receive door is
therefore unreachable for it.

**One integration fixture was relying on the old behaviour.**
`add_line_to_non_draft_transfer_fails` sent an empty draft to reach `in_transit`; its
subject is the add-line guard on a non-draft transfer, so it now creates the draft with a
real line. Corrected as a fixture, with the reason in the body, not deleted.

### Cleared

The rest of `stock_transfers.rs` is careful work and worth recording as such: every
lifecycle transition claims its status INSIDE the transaction that does the inventory
work (so a concurrent cancel cannot let a receive credit stock on a cancelled transfer),
the per-line-in-transaction idiom `add_transfer_line` uses is documented as C18 P1.11 with
the exact defect it closes, and `receive_transfer` refuses a received quantity that exceeds
the ordered quantity or DECREASES after inventory was already credited.

**Tally:** 27 findings fixed (8 HIGH), 12 leads disproved.

---

## Pass 44 — `db/workspaces_instances.rs`: three dead arms and a retyped id list

### MSL-20 (LOW, FIXED): the owner-bypass compared against seven hand-typed literals

`list_workspaces_inner`'s step-1 bypass listed SEVEN role-id strings. Three of them —
`"admin"`, `"manager"`, `"auditor"` — are **not role ids at all**, and I proved it
rather than inferring it:

- `users.role_id` is `REFERENCES roles(id)` (`20260813_init.sql:29`), so the column can
  only hold a row that exists in `roles`;
- every preset id in `platform_core::rbac::ROLE_PRESETS` is `role-`-prefixed —
  `role-owner`, `role-manager`, `role-staff`, `role-admin`, `role-auditor`, `role-custom`;
- so `admin` / `manager` / `auditor` can never match. Those three arms were unreachable.

The four arms that WERE real retyped constants that already exist in
`platform_core::rbac::builtin_roles`. A hand-written list of ids is the "two correct
copies are still two copies" defect this tree names elsewhere (`topology.rs`), and its
failure mode is silent: a taxonomy change would not be a compile error here.

**Severity is LOW, and I checked that before acting.** The new test
`the_workspace_bypass_ids_are_the_canonical_ones` PASSES against the pre-fix code — so no
live authorisation outcome was wrong; the four real ids behaved correctly and the three
dead arms matched nothing. This is dead code plus a duplication hazard, not a behaviour
bug, and it is recorded as such rather than talked up.

**Fix.** `matches!(role_id, builtin_roles::OWNER | ADMIN | MANAGER | AUDITOR)` — the
taxonomy now owns the set. The test walks all six preset ids and asserts the bypass set is
exactly `{OWNER, ADMIN, MANAGER, AUDITOR}` (STAFF and CUSTOM deliberately fall through to
the assignment and role-type arms), plus that the three bare strings are not builtin role
ids at all.

**Proven behaviour-preserving:** all 74 `db::workspaces` tests pass unchanged, and the
full `kasirmu-core` suite is green with zero failures.

### A tooling failure worth recording (again)

Two mangled edits in this pass came from the SAME cause, and it is mine, not the
tooling's: a helper of the form `const A = (s) => Q + s + A` — where `A` is defined in
terms of itself — injects its own body into every substitution. It corrupted three lines
of the new test (`"default"` became `"default(s) => Q + s + A`). A second, separate slip
consumed the previous test's closing brace because my `old_string` started one line too
late.

Both were caught by the compiler, which is the point of compiling after every edit — but
the recurrence is the lesson: **when building source text in a program, never name the
builder after a value it also substitutes.** The earlier `format!` mistakes
(`assert_eq!` takes its message AS a format string; wrapping it in `format!` is a compile
error) come from the same family: text generation is where I make mistakes, so it gets the
same verify-immediately discipline as production code.

**Tally:** 28 findings fixed (8 HIGH), 12 leads disproved.

---

## Pass 45 — the workspace role bypass: one set, three hand-written copies

### MSL-21 (LOW, FIXED): three copies of an authorization predicate, all with dead arms

MSL-20 fixed ONE copy of this list. Applying the same lens mechanically found the rest:
the "which roles see every workspace" set was written out by hand in **three** places,
two of them live authorization paths —
`db/workspaces_instances.rs::list_workspaces_inner` (the listing), its sibling
`can_access_instance` (the per-instance gate), and
`db/workspaces.rs::list_workspaces_legacy`. Every copy carried the same three non-role
literals (`admin`, `manager`, `auditor`), all dead for the same proven reason:
`users.role_id` is `REFERENCES roles(id)` and every preset id is `role-`-prefixed.

**One definition now.** `platform_core::rbac::role_bypasses_workspace_assignment`, in
`rbac_presets.rs` beside `is_builtin_role_id` and built FROM `builtin_roles`, re-exported
through `rbac`. Both live sites call it. The set cannot fork and a taxonomy change lands
in one place.

**The legacy copy was NOT silently reconciled, and that is the deliberate part.**
`list_workspaces_legacy` also admitted `role-staff`, which the shared predicate excludes.
Rather than change a policy on a dead path, its literals were replaced with the canonical
constants while KEEPING its `role-staff` arm, and the divergence is documented at the
site: the function resolves from the pre-ADR-#4 tables (`user_workspaces`,
`role_workspaces`) and has **no caller outside its own tests** (verified: the only
external user in the tree is `list_all_workspace_types`, a different function). Making a
dead path agree would leave the next reader believing the two are one policy.

**Severity is LOW and checked, not asserted.** Two tests:
`the_workspace_bypass_ids_are_the_canonical_ones` (the listing, every preset id) and
`the_bypass_predicate_admits_exactly_the_management_roles` (the predicate directly, plus
that the three bare literals do not bypass). The first PASSES against the pre-fix code, so
no live authorization outcome was wrong — this is duplication plus dead code, and the
ledger says so rather than inflating it.

**The file had already flagged itself.** `db/workspaces.rs`'s own audit stamp reads
*"hardcoded role-id allowlist (8 variants) is fragile if presets change"* — a correct
diagnosis that sat in a comment while the code kept the shape.

**Verified:** 75 `db::workspaces` tests, 415 `platform-core` tests, and the full
`kasirmu-core` suite all pass; clippy clean on both crates.

**Tally:** 29 findings fixed (8 HIGH), 12 leads disproved.

---

## Pass 46 — `read_tiers.rs`: the one table never checked against the permission registry

### MSL-22 (LOW, PREVENTIVE): `READ_KEY_MAP` keys were unvalidated

Following MSL-20/MSL-21's identifier-hygiene lens to permission keys. The sweep found
`crates/kasirmu-api/src/read_tiers.rs` using bare literals (`"products:read"`,
`"sales:view"`, …) for the route-to-permission table. In a `const` table that is the
idiomatic form — a `const` cannot call a function — so the literals themselves are not
the finding. **The finding is that nothing checked them.**

The gate resolves each key through `permission_registry::is_registered`, which fails
CLOSED: an unregistered key denies. So a typo in this table is not a crash — it is a route
that silently 403s for every token, with nothing in the failure naming the cause. Three
things already validate permission keys, and I checked each:

- `validate_keys` — validates a TOKEN's claims at mint time (`routes/tokens.rs:363`); it
  never sees this table;
- `permission_registry_tests` — covers the permission CONSTANTS and the role PRESETS;
- the drift guards — `read_tiers_tests.rs` (router → map) and `openapi_tests.rs`
  (spec → map) both check that every route HAS an entry; neither checks that the entry's
  KEY is real.

So of the three key tables — permission constants, role presets, read-key map — the map was
the only one never checked against the registry, and it is the one that decides which key
gates which route.

**A guard, not a fix — and I verified that rather than assuming it.** The new test
`every_read_key_map_entry_names_a_registered_permission` PASSES against the current tree,
so all five keys are correct today and no route is mis-gated. To prove the guard has teeth I
temporarily changed one key to `"products:reed"`; it failed and NAMED the offender:

```
READ_KEY_MAP gates these routes with a permission the registry does not know, so they
403 for every token: [("/api/v1/products", "products:reed")]
```

Reverted, so the commit is the test alone (one file, +33). The case carries a floor
(`READ_KEY_MAP.len() >= 5`) so a broken walk cannot make it pass vacuously.

**Severity LOW and stated as such:** nothing is wrong today. This closes the third of three
tables against the registry so a future typo cannot become an invisible denial.

**Verified:** 21 `read_tiers` tests and all 331 `kasirmu-api` tests pass; clippy clean.

**Tally:** 30 findings fixed (8 HIGH), 12 leads disproved. One is a preventive guard rather
than a repair, counted because it closes a real gap in coverage.

---

## Pass 47 — `read_tiers.rs` presets: three grants that open no route

### MSL-23 (LOW, PINNED): the preset tests asserted the key LISTS, never what the keys reach

Continuing the identifier lens onto the preset tables. `read_tiers_tests` covers the preset
CONTENTS exhaustively — `resolve_preset_terminal_binds_read_keys` asserts every key and both
PII exclusions — and `permission_registry_tests` proves every preset key is registered.
**Neither asks whether a preset key gates anything.**

Cross-checking the three presets against `READ_KEY_MAP` (12 entries over 12 paths) found
three grants appearing in **no** map entry:

| preset | grant | routed? |
|---|---|---|
| `dashboard` | `reports:view` | no |
| `dashboard` | `analytics:view` | no |
| `audit` | `audit:view` | no |
| `audit` | `reports:view` | no (same key) |

So an operator who mints an `audit` token gets one carrying two permissions that open
**nothing** — the token can read no route at all. I checked both surfaces before concluding:
neither `kasirmu-api`'s router nor the cloud server exposes a reports/analytics/audit GET;
those surfaces are produced by the cloud server's EMAIL bundle
(`apps/cloud-server/src/email_pg/analytics.rs`), not as read-tier endpoints.

**Severity LOW and stated precisely.** This is over-NARROW, never over-broad: a dead grant
grants nothing, so it is not a security hole. It is also invisible — the preset tests pass,
the registry tests pass, and the token mints successfully carrying permissions that do
nothing.

**Pinned, not "fixed", and the distinction matters.** The right shape is not to delete the
keys (the reports read tier is clearly intended and documented in
`website/.../api-read-tiers.md`), nor to silently allow them. The new test
`preset_keys_that_gate_no_route_are_pinned_explicitly` asserts the dead set is EXACTLY
`{reports:view, analytics:view, audit:view}`, so:

- wiring a `/api/v1/reports*` route and adding map entries makes this test FAIL, telling the
  author to remove that key from `NOT_YET_ROUTED` — the grant now works and the note is
  stale;
- adding any NEW unrouted grant also fails, so a preset cannot quietly accumulate
  permissions that open nothing.

**Verified the guard has teeth** rather than assuming: adding `"nonexistent:read"` to
`AUDIT_PRESET` failed the test with
`left: [analytics:view, audit:view, nonexistent:read, reports:view]`. Reverted, so the commit
is the test alone (+44), carrying a floor on the preset lengths so a broken walk cannot pass
vacuously.

### A process correction

This round I twice reported a test as "not collected" when it was: my filter used `--exact`
with a bare function name, which matches nothing, and a plain filter returning `0 passed` was
reading the wrong run. The test was collected and passing both times. Last round's lesson was
"check that a test is COLLECTED"; the refinement is **check with the right invocation, and
treat `0 passed` as ambiguous between "not collected" and "filter typo" until the run is
inspected.**

**Verified:** 22 `read_tiers` tests and all 332 `kasirmu-api` tests pass; clippy clean.

**Tally:** 31 findings fixed (8 HIGH), 12 leads disproved. Two are preventive pins.

---

## Pass 48 — `kasirmu-api`: the two security warnings bypassed the log stream

### MSL-24 (MEDIUM, FIXED): `eprintln!` on the only signal for a privilege-widening config

Chasing the `read_tiers` thread to the middleware, I checked what happens when the read-gate's
inputs are unusual and found the escape hatches. Then found the real defect: **how they
announce themselves.**

Two security warnings, both guarded by a `std::sync::Once` so they fire once per process:

- `auth::warn_dev_fallback_once` (`auth.rs:105`) — OZ_API_SECRET unset, so every token is
  signed with a **hard-coded constant** and is forgeable by anyone who knows it;
- `routes::tokens::warn_terminal_read_tier_escape_once` (`tokens.rs:382`) —
  `OZ_TERMINAL_READ_TIER=full`, so terminal tokens get `permissions: None` = legacy **full
  read** of every mapped route, defeating the terminal preset by design.

Both wrote with `eprintln!`. **The server does not log through stderr.** `apps/cloud-server`
calls `kasirmu_logging::try_init_json()` / `try_init()`, and that subscriber installs a
**syslog layer** (`crates/kasirmu-logging/src/syslog.rs:104-108` — **the file has since been DELETED**; the crate's `src/` is now `{error,lib,visitor}.rs` and its README records the syslog/eventlog removal. Read this as the reading it was, audited 11-10-26) alongside the fmt layer. So
on a syslog deployment the two messages that matter most — "tokens are forgeable" and
"terminal tokens keep full read" — never reach the log an operator reads. Measured: 2
production `eprintln!` sites against **50** `tracing::` calls in the same crate, and **zero**
after the fix.

**They were also completely untested.** `warn_dev_fallback_once` and
`warn_terminal_read_tier_escape_once` had no test anywhere: dropping either CALL would leave
every suite green while silently removing an operator's only notice.

**Fix.** Both now `tracing::warn!`, keeping the `Once` (one warning per process is the point;
`tracing` has no rate limit of its own). Added
`signing_secret_falls_back_only_when_no_secret_is_supplied`, which pins what IS observable
given the `Once` — the fallback constant's value, that an explicitly supplied secret wins, and
that a BLANK secret is treated as absent rather than becoming the signing key.

**What I deliberately did NOT change.** The escape hatches themselves are a documented product
decision, not a defect: `.env.example:83` labels `OZ_TERMINAL_READ_TIER=full` a *"WIDENING
ESCAPE HATCH — a privilege increase, not a tuning knob"*, spec 0047 records the window, and
the website documents it. The defect was the delivery channel, and that is what I fixed.

### Also checked and cleared on the way

The read gate's fail-open arms (`claims.permissions == None` → pass; route not in the map →
pass) are both documented and deliberate, and the terminal path can only produce `None`
through the escape hatch above. `path_matches` compares segment-by-segment with `{param}`
wildcards, so a template cannot accidentally match a longer path.

**Verified:** all 333 `kasirmu-api` tests pass; clippy clean; no production `eprintln!` remains
in the crate.

**Tally:** 32 findings fixed (8 HIGH), 12 leads disproved. Two are preventive pins.

---

## Pass 49 — `db/recovery.rs`: the restore rollback message could lie

### MSL-25 (MEDIUM, FIXED): a discarded rollback Result emitted "left intact" unconditionally

Chasing the MSL-24 class ("a signal that does not reach its audience") onto discarded
`Result`s. The `Err` arm of `restore_from`'s swap did:

```rust
if had_live {
    let _ = std::fs::copy(&snapshot, db_path);   // <- Result DISCARDED
}
Err(CoreError::Internal(format!(
    "restore rolled back, '{}' left intact: {e}",
)))
```

The message was built **unconditionally**. If the rollback copy failed, the operator was told
their database was *intact* at the exact moment it was destroyed — the worst available untruth
during a restore, because it stops them reaching for the pre-restore snapshot they would need
to recover by hand. The function's own doc over-promised the same thing ("Any failure from
step 4 on restores the live path from the snapshot"), so code and doc agreed on a guarantee
only the happy path met.

**Fix.** The rollback's outcome now decides the message:

- rollback succeeded, there was a live DB → `"restore rolled back, '{}' left intact"`;
- rollback succeeded, there was none → `"...removed as it was before"` (the old wording said
  "left intact" for a database that never existed);
- rollback FAILED → `"restore FAILED and the automatic rollback ALSO failed; '{}' is NOT
  intact. <why>. The original content is in the pre-restore snapshot."` — loud, and it names
  the file the operator must restore by hand.

The no-live-database arm now also treats `NotFound` from the removal as SUCCESS (the goal was
"not there") and reports any other removal error rather than swallowing it.

**The doc was corrected too**, from "restores" to "ATTEMPTS to restore", with the reason
recorded.

**Reachability is stated honestly rather than implied.** The swap-failure arm is not portably
forcible from a test (it needs a rename or re-verify failure that cannot be induced without
platform-specific tricks), so the new test pins the invariant that holds for EVERY failure —
`a_failed_restore_leaves_the_original_database_and_does_not_lie_about_it` drives a refused
candidate and asserts the live file is still there, byte-identical, and that the message does
not claim "left intact" while the file is gone. The swap-arm fix itself is justified by
reading the code, and the ledger says so rather than pretending the test exercises it.

### A self-inflicted error, third occurrence — and it is now the point

The test text was first emitted corrupted: every `"literal"` became
`"literal(s        ) => Q + s + A`. Cause: I wrote a helper named `A` that referenced itself
(`const A = (s) => Q + s + A`), so it injected its own body at every call site. This is the
THIRD round with the same family of mistake (after `format!` inside `assert_eq!`, and `A` used
as both builder and substitution), and it is always in TEST-AUTHORING text generation, never in
production code I hand-write.

Rule now applied without exception: **build Rust source for edits from a plain array of lines
or a backtick template with no self-referential helpers, and compile immediately.** Every
occurrence was caught by `cargo check` within one step, and none reached a commit.

**Verified:** 10 `db::recovery` tests and the full `kasirmu-core` suite pass; clippy clean.

**Tally:** 33 findings fixed (8 HIGH), 12 leads disproved. Two are preventive pins.

---

## Pass 50 — the discarded-`Result` sweep: a lost low-stock alert with no trace

### MSL-26 (LOW, FIXED): the threshold check's failure was dropped, not just non-fatal

Continuing MSL-25's lens onto the remaining `let _ =` sites in the db layer. Most were
justified and are recorded as such:

- `downgrade.rs:126-131` — rollback inside an error path that returns the PRIMARY error;
- `products_images.rs:212`, `refunds.rs:932` — explicit "intentionally unused" bindings;
- `kds_lines.rs:404` / `kds_ops.rs:135` — `let _ = owned;` dropping a guard to control a
  lock's lifetime;
- `mod.rs`, `recovery.rs` temp-file removals — best-effort cleanup of a file nobody reads;
- `stock_counts.rs:166,173` — `ROLLBACK` in a `catch_unwind`-shaped path.

The outlier is `products_stock_adjust/adjust.rs:339`:

```rust
// 4. Synchronous threshold check (ADR-18 §9e-ii).
// Errors are silent — threshold alerts are advisory ...
let _ = self.check_stock_threshold_and_alert_in_tx(tx, ...);
```

Non-fatal is right — an advisory alert must not roll back the caller's stock movement.
**Silent is not.** The function INSERTs/UPDATEs `stock_alert_events`, and
`db/reports/product_sales.rs::active_stock_alerts` reads that table to render the low-stock
list. So a failed check means the operator loses a warning AND gets no log line saying why.
The same function, ten lines above, already `tracing::warn!`s a comparable advisory case
(negative qty not written to the legacy aggregate), so the omission was an inconsistency
rather than a policy.

**Fix.** The error is logged with the product, location and cause, and the comment now says
*non-fatal, not silent* with the reason. Behaviour is unchanged: the adjustment still commits.

**Test, and the premise error I caught in it.**
`a_failing_threshold_check_does_not_block_the_stock_adjustment` blocks every insert into
`stock_alert_events` with a test-only `RAISE(ABORT)` trigger, then asserts the adjustment
still lands. My FIRST version read the quantity with `get_stock` and failed
(`left: 0, right: -3`) — because `get_stock` reads the legacy cross-location `inventory`
aggregate, which is 0 until the first aggregate write, while `seed_everything` populates
`stock_summary`. The premise about the starting quantity was mine, not the code's. Fixed by
reading the canonical per-location surface directly, and the case now proves what it claims:
zero alert rows written, and the deduction applied anyway.

**A splice error, fourth occurrence — all in test authoring.** Inserting the test consumed the
`#[test]` attribute of the following function (`threshold_no_alert_when_above_threshold`),
which clippy caught as an unused function, plus a duplicated attribute on mine. Repaired, and
that test is live again. The recurring shape: my `old_string` anchors land on text that also
occurs inside a neighbouring item. **Mitigation now: anchor on the LAST few lines of the file,
or on a string unique to the target, and re-read the region after inserting.**

**Verified:** 159 `db::products` tests and the full `kasirmu-core` suite pass; clippy clean.

**Tally:** 34 findings fixed (8 HIGH), 12 leads disproved. Two are preventive pins.

---

## Pass 51 — the tax-rate probes: a DB failure reported as "no such rate"

### MSL-27 (MEDIUM, FIXED): `.ok()` collapsed every DB error into the absence case

Extending the dropped-error lens from `let _ =` (MSL-26) to `.ok()`, which discards an error
just as completely. Judged each candidate rather than sweeping:

- `customers.rs` (10 uses) — all on VALIDATORS (`Email::new`, `Phone::new`), where an invalid
  stored value legitimately becomes `None`. Correct, left alone.
- `profile.rs:368` — a decryption collapse that is documented, and whose write path re-derives
  the three states through `StoredCipher` so an unreadable ciphertext is never nulled out.
  **Exemplary**, and the direct opposite of this finding.
- `profile.rs:542` — a read accessor behind `SensitiveWritePolicy`. Correct, left alone.
- `tax/scopes.rs` (10) — the outlier: TEN `.ok()` and ZERO `.optional()` or explicit
  `QueryReturnedNoRows`, in a crate that uses `.optional()` 38 times and the explicit match
  19 times.

**The defect.** `rusqlite::query_row(...).ok()` maps EVERY error to `None`, not just
`QueryReturnedNoRows`. Two sites then turned that `None` into a POSITIVE CLAIM:

- `update_tax_rate_scoped` — a DB failure became `NotFound { entity: "tax_rate" }`, i.e.
  *"this tax rate does not exist"* while the row was present and the database was failing;
- `validate_scope_target` — a DB failure became `Validation { "no {table} {id:?}" }`, *"your
  scope target does not exist"* for a target that did exist.

Both are wrong diagnoses **on the money path**, and both hide the real fault: an operator
acting on either message goes looking for a data problem that is not there.

**Fix.** `.optional()?`, the crate's standard idiom — it maps ONLY `QueryReturnedNoRows` to
`None` and propagates anything else. Added the `OptionalExtension` import. Behaviour is
identical on every non-error path.

**Proven by regression, not asserted.**
`a_db_failure_in_the_rate_probe_is_not_reported_as_not_found` forces a REAL DB error by
renaming `tax_rates` mid-test, then asserts the failure is not `NotFound`. It PASSES with the
fix and, with the fix reverted, FAILS with exactly the predicted diagnosis:

```
a DB failure must not be reported as NotFound ... got
NotFound { entity: "tax_rate", id: "01a0d687-..." }
```

The fix was then restored. That is the strongest evidence available here — the test was
watched catching the bug it describes.

**The other `.ok()` sites in the file were left alone**, deliberately: `tax_rate_window`,
`tax_rate_scope`, `location_legal_entity`, the scope-claim probe and the erase probe all
return `Ok(None)` / `Ok(false)`, where collapsing an error to the absence answer is the
documented read semantic rather than a wrong diagnosis. Only the two that make a CLAIM were
changed.

**Verified:** 135 `db::tax` tests and the full `kasirmu-core` suite pass; clippy clean.

**Tally:** 35 findings fixed (8 HIGH), 12 leads disproved. Two are preventive pins.

---

## Pass 52 — `sales_lifecycle.rs`: a failed recipe read settled the sale without deducting

### MSL-28 (MEDIUM, FIXED): `.unwrap_or_default()` turned a read failure into "no recipe"

Continuing the silent-fallback lens from `.ok()` (MSL-27) onto `unwrap_or_default()` on a
`Result`. One site in the money path stood out, because it has a SIBLING that disagrees:

```rust
// sales_lifecycle.rs:228  (shortfall settlement door)
let recipe = match product_info.as_ref() {
    Some((pid, _)) => self.get_recipe_ingredients(pid).unwrap_or_default(),
    None => vec![],
};

// sales_checkout.rs:259   (checkout door, SAME read)
let recipe = self.get_recipe_ingredients(pid)?;
```

A DB failure in the first becomes an EMPTY recipe, which flips `has_recipe` false, which flips
`needs_stock` false — and the line is never deducted. The sale settles with inventory
under-reported and no error anywhere.

**Narrowing the reachability took two attempts, and the first was wrong.** My initial test used
a `retail` product and PASSED against the unfixed code, so I instrumented it rather than
declaring the lead dead: `result_is_ok=true`, because a retail product has
`tracks_inventory() == true` and deducts regardless of the recipe. Re-reading
`ProductType::tracks_inventory` (`modules/inventory/src/models.rs:132`) showed the only false
case is `service`. So the defect needs a **service product whose stock comes solely from its
recipe** — then `has_recipe` is the only thing making `needs_stock` true.

With that fixture the deviation is measured: the sale returned `Ok` (`result_is_ok=true`) while
the ingredient's stock stayed at **10** (`left: 10, right: 9`). Silent success, no deduction.

**Fix.** `?`, matching the checkout door. After the change the same test shows
`result_is_ok=false` with `database error: no such table: product_recipes` — the real cause,
propagated. The test asserts the error names `product_recipes` and that the ingredient still
holds 10, so it pins both the propagation and the rollback.

**Verified:** 190 `db::sales` tests and the full `kasirmu-core` suite pass; clippy clean.

### A note on an earlier finding converging

Commit `0b480dabb` (another agent) amended a bridge paused-capabilities assertion "to the MSL-13
explicit-verdict rule" — i.e. a sibling suite was reconciled with the semantics MSL-13 changed.
Verified green here (`kasirmu-bridge --lib subscription`: 34 passed). Worth recording that a
cross-crate semantic change can land in a test another lane owns, and the lane notices.

**Tally:** 36 findings fixed (8 HIGH), 12 leads disproved. Two are preventive pins.

---

## Pass 53 — receipts dated in the wrong business day for an IANA-configured store

### MSL-29 (MEDIUM, FIXED): two paths, one stored `timezone`, two different days

Still on the silent-fallback lens, this time on a **fallback that is itself documented**
elsewhere. `db/reports/datetime.rs` states the contract for `locations.timezone`:

*"`'+HH:MM'` / `'-HH:MM'` / `'UTC'` / **an IANA zone name** — the last resolved through
`crate::timezone::offset_for_zone`, so reports and the tax path agree on the business day."*

`parse_utc_offset` implements exactly that, and warns when it cannot resolve. But
`receipt_code.rs::offset_seconds` reimplemented a NARROWER parser — only the numeric forms and
`UTC`/`Z` — so an IANA name was treated as "a value core cannot interpret" and fell to UTC.

**Measured, not reasoned.** 2026-09-18T23:30:00Z is 2026-09-19 06:30 in Jakarta, so:

```
resolve_receipt_date(..."Asia/Jakarta") -> left: "260918"  (UTC)
                                          right: "260919"  (the reports path's day)
```

The consequence is wider than a misprinted day: that date feeds BOTH the printed `yymmdd` and
the `fiscal_year` passed to `claim_receipt_sequence` (`receipt_code.rs:336-337`), so the receipt
can be numbered inside the **wrong fiscal year's** sequence. And `receipt_code.rs` contains
**zero** `tracing::` calls — no signal at all — while its documented mirror `tz_modifier` warns
on precisely this fallback ("silently bucketing a day's revenue in the wrong zone is exactly the
failure this warn exists to surface").

**Fix.** `offset_seconds` now delegates to the same `parse_utc_offset` the reports path uses
(through its `pub(crate)` re-export), normalising `Z` first since that one spelling lives only in
the old parser. The two paths can no longer disagree on one stored value, and an unknown name
still falls back to UTC — `is_known_zone` is what keeps "this store is on UTC" distinguishable
from "unresolvable", which is the property the shared helper already had.

**The pre-existing test had to change, and that is the finding in miniature.**
`resolve_receipt_date_honours_the_location_offset` asserted the OLD behaviour —
`assert_eq!(yymmdd_utc, "260918")` under the comment *"A value core cannot interpret (an IANA
name) falls back to UTC"*. That assertion WAS the divergence, written down as intent. Updated to
the resolved day, with the old value quoted in the comment and a pointer to the new case that
still pins the genuine unknown-name fallback.

**Verified:** 16 `receipt_code` tests and the full `kasirmu-core` suite pass; clippy clean.

### Process note

Two linker failures (`rust-lld.exe`, exit 1) appeared mid-round from concurrent-agent contention
on `target/`; a wait-and-retry cleared it. Separately, my test insertion again split a
neighbouring function's header from its body ("cannot test inner items") — the FIFTH occurrence
of this anchor trap, caught by the compiler each time. The mitigation recorded last round (anchor
on the file's last lines, or a unique string) was not applied here, so it is now promoted from a
note to a rule I state before every append.

**Tally:** 37 findings fixed (8 HIGH), 12 leads disproved. Two are preventive pins.

---

## Pass 54 — `kasirmu-api` routes: the tz-interpolation and idempotency leads, both disproved

A reading round on the API surface, following MSL-29's lens (two places interpreting one value).
Three leads pursued, three disproved — recorded because a negative result that cost real work is
worth keeping.

**1. The `tz_modifier` SQL interpolation is genuinely injection-safe.** Twenty-seven call sites
interpolate the offset into `format!`-built SQL (`format!("DATE(s.created_at, '{tz}')")`, e.g.
`popularity.rs:246-255`). The safety argument is that `tz_modifier` output is validated by
`parse_utc_offset`. Verified at the source rather than trusted: `parse_fixed_offset` returns only
`"+00:00"` (the `UTC` literal arm) or a **6-byte** string whose bytes 1,2,4,5 are ASCII digits and
whose hour/minute are range-checked; the IANA arm returns `FixedOffset`'s `Display`, which is
`±HH:MM` by construction. An unresolvable value never reaches the SQL — `tz_modifier` substitutes
`"+00:00"`. No input can place a quote or a semicolon in that position.

**2. The sales idempotency guard IS fully tested — my first search just missed the file.**
`routes/sales_tests.rs` has 13 cases and none touch `guard_key`/`guard_key_reject`/`claim_sqlite`, so I
started writing a test for the unpinned claims. Grepping for the guard's own identifiers then found
`routes/sales_idempotency_tests.rs`, with dedicated coverage of both load-bearing properties:
`guard_key_absent_or_blank_is_unguarded` (absent, empty AND whitespace-only are all unguarded) and
`guard_key_is_taken_verbatim` (no trimming, no case folding). 10 cases, all green. The "never
normalised" claim is pinned, and a second grep on the FUNCTION NAMES rather than the test-file name is
what found it.

**3. The settings route's tenant scoping is consistent across both engines.** `scoped_key(base,
tenant)` is the isolation primitive; `get_setting_scoped_pg` (Postgres) and the `get_scoped` closure
(SQLite) implement the same resolution order — scoped row first, bare key as fallback — and the doc at
`settings.rs:153-163` explains why it reads the SCOPED row rather than the bare one
(`Store::merged_smtp_password_json` is pinned to the bare key, which is the desktop's single-tenant row;
merging against it "would carry some other tenant's secret into this one"). The F-029 decryption
failure is fail-closed with a logged error. Both branches agree.

**What this round actually bought.** Two of the three checks confirmed a security argument that existed
only as a COMMENT (the injection-safety claim and the tenant-scoping rationale), which is the same class
as MSL-22: a stated guarantee with no mechanical check behind it. I did not add tests for them this
round, because the properties are structural (a 6-byte range-checked shape; two identical closures)
rather than behavioural, and a test asserting `parse_fixed_offset`'s output shape would restate its
implementation. Recording the verification in the ledger is the honest deliverable.

**No findings in this pass**, and that is a statement about what was read: `routes/{sales,settings,
tokens}.rs` and the idempotency guard are clean. `routes/{images,tax_rates,products,exchange_rates,
memos,plans}.rs` remain unread.

**Tally:** 37 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.

---

## Pass 55 — `routes/tax_rates.rs`: a DB failure reported as a tenant mismatch

### MSL-30 (MEDIUM, FIXED): `.unwrap_or(None)` on the scope probe, in a crate whose twin propagates

Reading the unread `kasirmu-api` routes, `tax_rates.rs` (413) — the hub's scoped-rate authoring door,
and the only surface that can write a scoped rate (manager ruling D8).

`check_scope_target_sqlite` (`:178`) refuses a scope target that is not a row of THIS tenant, and its
guard read was:

```rust
let owner: Option<String> = db
    .query_row(&sql, params![target], |row| row.get(0))
    .unwrap_or(None);          // <- every rusqlite error becomes None
if owner.as_deref() != Some(tenant_id) { /* "does not reference an existing {table} of this tenant" */ }
```

`tenant_id` is `TEXT NOT NULL` on both tables, so the `Option` comes from `row.get`'s generic, not from
nullability — meaning `.unwrap_or(None)` maps **every** `rusqlite::Error` to `None`, which then fails the
tenant comparison. A broken query is reported as *"legal_entity_id 'le-1' does not reference an existing
legal_entities of this tenant"*.

**The Postgres twin does it right, one file over.** `pg::scope_target_exists` (`pg.rs:443-447`)
propagates: `.map_err(|e| PgError::Db(e.to_string()))?`. Same check, same purpose, opposite failure
policy — and the swallow produces a *wrong diagnosis* that also hides the fault.

**Proven by a watched regression.**
`a_db_failure_in_the_scope_probe_is_not_reported_as_a_tenant_mismatch` seeds a legal entity that DOES
belong to the tenant, then renames `legal_entities` so the probe's own read fails, and asserts the
response does not carry the tenant-mismatch text. Against the unfixed code it fails with exactly the
predicted body:

```
400 Bad Request {"error":"legal_entity_id 'le-1' does not reference an existing legal_entities of this tenant"}
```

With `.optional()?` it passes. The fix was then reverted, the failure re-observed, and the fix restored —
so the test is known to catch the bug it describes.

**Verified:** 22 `tax_rates` tests and all 334 `kasirmu-api` tests pass; clippy clean.

**Note on the class.** This is the third instance of the same shape in three passes — MSL-27 (`.ok()` on
a tax probe), MSL-28 (`unwrap_or_default()` on a recipe read), MSL-30 (`unwrap_or(None)` on a scope
probe). In all three the giveaway was a SIBLING that handles the same read correctly: `optional()?`,
`?`, `.map_err(Db)?`. **The sibling-divergence lens is now the single most productive method in this
audit** — it produced MSL-25, 27, 28 and 30, and every one was found by comparing two call sites of one
function rather than by reading either in isolation.

**Tally:** 38 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 56 — the swallow shapes, swept workspace-wide: MSL-30 was not alone

MSL-30 was the third instance of one shape in three passes, so this pass stopped reading files and
enumerated the shape instead: every production (non-test) occurrence of `unwrap_or(None)`,
`.ok()`, and `unwrap_or_default()` applied to a `Result`, then judged each by asking *what does a
failed read look like downstream?* Twelve production `unwrap_or(None)` sites in four files. Three of
the twelve were live defects; the rest are recorded below as judged-benign so the next pass does not
re-derive them.

### MSL-31 (MEDIUM, FIXED): the same file, the same probe, the update path

The sweep found `tax_rates.rs:401` — the file from the PREVIOUS pass — carrying the identical
`.unwrap_or(None)` on the **update** path's tenant-ownership probe. `check_scope_target_sqlite`
had been fixed on the create path; `update_tax_rate` reads `tenant_id` to prove the row belongs to
the caller before core's tenant-blind update runs, and swallowed the same way. A failing read
failed `owner.as_deref() != Some(tenant_id)` and answered
`NotFound { entity: "tax_rate" }` — "no such rate" while the rate exists and the database is what is
broken.

Fixed with a `match` rather than `?`, because `update_tax_rate` returns `Response`, not `Result`:
a DB error now returns `store_error_response(CoreError::Db(e))`. Test
`a_db_failure_in_the_update_owner_probe_is_not_reported_as_not_found` creates a rate, renames
`tax_rates` so the probe fails while the row stays present, and asserts the response is not `404`.
Watched failing with `assertion left != right failed: a DB failure must not be answered as NotFound
-- the rate exists`, then restored. 335 `kasirmu-api` tests pass; clippy clean. Commit `a9f05200a`.

**The lesson is about the sweep, not the bug.** I had READ this file end-to-end the pass before and
found only one of the two instances, because I was reading for the *finding* rather than for the
*shape*. The enumeration found the second one in a file I had just declared clean.

### MSL-32 (MEDIUM-HIGH, FIXED): a failed ledger read answered as the wall clock

`subscription.rs:582-593`, `compute_max_ledger_timestamp`: two `MAX(created_at)` reads, both
`.unwrap_or(None)`. The `(None, None)` arm below is *defined* as "no ledger data — use
`Utc::now()`", so **a database that could not answer the query was indistinguishable from an empty
ledger**, and the function returned the system clock.

Every consumer of that value is a clock-tampering defence, and each one is defeated by handing it the
wall clock — confirmed by reading all four callers, not assumed:

- `validate_clock_rollback` (`:620`) compares the result against `Utc::now()`. Given the wall clock
  it compares the clock **against itself** and passes. Its callers are the write gates:
  `workspaces.rs:291,377,544,596,721`, `products.rs:687`, `terminals.rs:475`,
  `topology/commands.rs:705`, `auth.rs:631`.
- `effective_tier_for_connection` (`:944`) is the fail-CLOSED tier resolver — its doc comment says
  "missing/tampered data degrades to Free" — reached from
  `db::quota_gate::Store::resolve_tier_fail_closed`. The wall clock is the one input that makes it
  **over-credit** (a live subscription reads as within grace) instead of degrade.
- `get_license_status` (`bridge/license.rs:770`) reports the failure as `ClockTampered` and puts the
  database's error text in the user-facing `message`: a wrong diagnosis, and the same shape as MSL-30/31.
- `pos_read_only_for_connection` (`:1086`) fails closed to `true` either way, so it is unaffected —
  worth recording, because it is the one caller the bug does NOT change.

Fixed by propagating both reads (`?`). The function already returned `Result<String, CoreError>`, and
all four callers already handle `Err`, so nothing else changed.

**Proven by a watched regression — and my first attempt at the falsification was wrong.**
`a_broken_ledger_read_is_not_reported_as_an_empty_ledger` renames `sales` and `audit_log` away and
asserts `compute_max_ledger_timestamp` errors. I reverted only the `sales` read and re-ran: the test
**passed**. The reason is that the `audit_log` read still had `?` and propagated — so the revert was
incomplete, not the test. A temporary probe confirmed both reads really were failing
(`PROBE sales err = Err(...no such table: sales)`), after which I reverted **both** reads and the test
failed exactly as predicted:

```
a failed ledger read must not be answered as an empty ledger;
  got Ok("2026-09-25T04:14:01.608096200+00:00")
```

Fix restored, probe deleted, 3314 `kasirmu-core` lib tests pass, clippy clean. Commit `cf75e96ca`.

**Process correction.** "Watch the test fail" is only meaningful if the revert restores the ENTIRE
defect. Reverting half of a two-site bug leaves the other site propagating and the test green — a
false pass that would have gone into the ledger as a verified pin. The probe is what caught it; the
rule from here is to re-run the probe *or* revert every site the test claims to cover.

### MSL-33 (MEDIUM, FIXED): a settings read failure answered as `false` on the local-API enable flag

`kasirmu-local-api/src/lib.rs:281,289` — `is_enabled` and `resolve_port` both `.unwrap_or(None)` on
`Settings::get`, which returns `Result<Option<String>, CoreError>`. Both live in a file whose own
siblings make the opposite choice, and state why: `resolve_store_id` (`:135`) uses `.ok().flatten()`
and **documents** the degradation ("silently degrades to primary rather than failing the boot
auto-start"), while `load_or_create_secret` (`:312`) propagates with `.map_err(...)?`.

The two swallow sites are the divergence: no documented rationale, and the failure direction is not
the safe one. `is_enabled` decides whether an **HTTP surface is exposed**; a failed read answered
`false` is silent (the merchant ticked the box and the API simply never came up) and is a
false-negative on a security-relevant surface. `resolve_port` silently substituted `DEFAULT_PORT`.

Fixed by returning `Result` from both, mirroring `load_or_create_secret`:
`is_enabled(&conn) -> Result<bool, String>`, `resolve_port(&conn) -> Result<u16, String>`, with the
read propagated via `.map_err(|e| format!("reading {KEY}: {e}"))?`. The two *value* cases are
unchanged and still pinned by the existing tests — absent / unparseable port falls back to
`DEFAULT_PORT`, `"0"` reads as disabled — because those are stored values this function is specified
to reject, not database faults.

Four call sites updated, each in the direction its own signature already wanted:
`commands/local_api.rs:70` (`prepare`, already `?`-propagating a settings read one line later) and
`build_status` (`:107`, already `Result<LocalApiStatus, AppError>`) now propagate; the two boot
auto-start sites in `apps/desktop-tauri/src/lib.rs:887,907` log a warning and fall back to `false`
rather than aborting the app launch. `cargo check -p kasirmu-app --all-targets` clean.

**Proven by a watched regression.**
`a_failed_read_of_the_enabled_flag_is_not_answered_false` renames `settings` away and asserts both
functions error. Watched failing against the reintroduced swallow with exactly the predicted message
("a failed read must not be answered `false` -- that is indistinguishable from the merchant
disabling it"), then restored. 19 `kasirmu-local-api` tests pass; clippy clean. Commit `d05f5203e`.

### Judged benign, with the reason (so no later pass re-derives them)

- `kasirmu-core/src/db/mod.rs:622-628` — `row.get(...).unwrap_or(None)` for
  `brand`, `rack_location`, `notes`, `unit`, `default_supplier_id`, `image_hash`. These are
  **column** reads, not query reads: the `Result` is `FromSql` conversion for a nullable column, so
  the `Option` is the column's nullability coming through the generic, and the fallback is exactly
  the schema's `NULL`. No failed read is being hidden. Genuinely correct.
- No other production `unwrap_or(None)` sites exist in the workspace (verified by enumeration, not
  sampling).

### The class, restated

Six instances now: MSL-27 (`.ok()` on a tax probe), MSL-28 (`unwrap_or_default()` on a recipe read),
MSL-30 (`unwrap_or(None)` on a scope probe), MSL-31 (its sibling in the same file), MSL-32 (a ledger
read answered as the wall clock), MSL-33 (a settings read answered as `false`). The tell is the same
every time and it is not the operator — it is the **branch the `None`/default lands in**. A default is
safe when it means "absent" and dangerous when the code downstream treats it as an *answer*: a
tenant mismatch, an empty ledger, a disabled flag. Ask what the default lets through, not whether the
operator is spelled `unwrap_or(None)` or `.ok()`.

**Tally:** 41 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 57 — `routes/images.rs` clean, and MSL-34: the one axis with a bare `find_map`

### `images.rs` (517) — no findings, and the swallows are decisions

The largest remaining unread `kasirmu-api` route, and the only one wrapping a filesystem. Read end
to end. It carries **three** swallow-shaped fallbacks, and every one is a documented decision with a
loud warning rather than an oversight — which is the distinction this sweep exists to draw:

- `get_image_pack` (`:423`): a failed `image_ref_exists` reads as "unreferenced" and skips the frame.
  The comment states the direction AND the reason: *"Fail-CLOSED by decision, not by accident: this is
  the content-spine tenancy gate, so an error must read as 'not referenced' … Skipping is recoverable
  … but it is otherwise silent, so name it."* It is named — `tracing::warn!` with the tenant, the hash,
  the operation and the error.
- `get_image_missing` (`:508`, `:525`): both the PG and SQLite legs answer an empty set on error, and
  the comment explains that this endpoint only REORDERS the desktop push queue (the uploaded set comes
  from `image_push.rs::peek_push_batch`, never from this list) — so failing the request would be worse
  than an empty answer. It goes further and names the cost: *"an empty answer is now AMBIGUOUS: it
  means either 'nothing is missing' or 'the lookup failed', and the warning is the only way to tell
  them apart."*
- `process_image` / `store_image_atomic`: the temp+rename race is handled explicitly (a concurrent
  winner is treated as a duplicate, not an error), and a refcount failure rejects the image.

The module header discloses the residual abuse surface without being asked: PUT accepts any tenant JWT
and *"no per-tenant byte quota or rate limit exists: an authenticated tenant can fill the volume by
repeatedly hitting the 32 KB / 512 KB caps."* That is a product decision about a device cohort holding
valid credentials, correctly recorded as accepted rather than left to be rediscovered.

**Judged benign in the same sweep** (so no later pass re-derives them):

- `products.rs:276-283` — `TenantSubscription::load(&db, tenant_id).ok().flatten()` feeding a tier, then
  `.unwrap_or(Free)`. The comment says why: *"An unknown or tampered subscription fails closed at the
  Free cap."* Every arm (`Err`, `None`, bad signature) lands on `Free`, the most restrictive tier. A
  fail-closed default, not a swallow.
- `terminals.rs:134` — `body.label.unwrap_or_default()` is a request-body default, not a read.
- `attestation.rs:361` — `source_for(origin).unwrap_or(OriginSource::Main)` labels an origin that
  already passed `probe_origin_with`. The fallback is a classification tag for the log line, not a
  trust decision, and every rung of the compiled ladder has a `source_for`.

### MSL-34 (MEDIUM, FIXED): `country_code` was the one axis not going through `pick`

`regional.rs` (519) was the largest core module with **zero** ledger coverage. Its `RegionalConfig::resolve`
walks a narrowest-first layer chain taking the first non-blank value per axis. Three of the four axes
call `pick`, which re-checks blankness per layer:

```rust
fn pick(layers, get, default) -> RegionalValue {
    for layer in layers {
        if let Some(value) = get(layer).and_then(|v| blank_to_none(&v)) { … }   // <- the re-check
    }
}
```

and `pick`'s own doc says why the re-check is there rather than trusted from the constructors:
*"`RegionalLayer`'s fields are public, so a caller that builds one directly (the tests do, and so will
the IPC mapping in Slice 2) can put `Some("   ")` in a field. 'Blank means inherit' is the contract of
the whole chain, not of one constructor."*

The fourth axis did not:

```rust
let country_code = layers.iter().find_map(|layer| layer.country_code.clone());   // no blank re-check
```

So a blank market on a **narrow** layer stopped the walk, where a blank locale/timezone/currency would
have been skipped. `Some("")` is not `None`: it is a country-shaped value nothing validates, and the
fiscalisation path carries it as the market. This is the sibling-divergence lens applied *inside one
function* — three arms of one `Self { … }` literal sharing a rule, the fourth not.

**Severity is MEDIUM, not HIGH, and the reason is worth recording.** Every production layer is built by
`RegionalLayer::blank` (`db/regional.rs:92,109`), which applies `blank_to_none` itself, so the shipped
DB path cannot currently produce the shadowing — verified by reading the constructor, not assumed. The
defect is live for the direct-literal construction that `pick`'s doc explicitly anticipates ("so will
the IPC mapping in Slice 2"), which is where it would have shipped. Ranked as a latent wrong-turn on a
path the module documents as imminent, not a wrong answer today.

**Proven by a watched regression.** `a_blank_market_does_not_shadow_a_declared_one` builds a location
layer carrying `Some("")` and an entity layer declaring `"ID"`, and asserts `"ID"` wins; it repeats the
case with `"   "`. Against the unfixed code it fails with exactly the predicted pair:

```
assertion `left == right` failed: a blank market must mean "not set here", so the entity's declared market wins
  left: Some("")
 right: Some("ID")
```

The existing `country_code` tests did not catch it because both build their layers through the test
helper `layer()` — a raw struct literal that bypasses `blank_to_none` — yet only ever pass `None`, never
`Some("")`. The fix reuses `blank_to_none` on the market axis. Fix reverted and the failure re-observed
(41 passed / 1 failed), then restored: 42 `regional` tests pass, 3315 `kasirmu-core` lib tests pass,
clippy clean. Commit `87b60078f`.

### Corrections and closures

- The `bridge` suite that returned no output in pass 56 completed on re-run: **1400 passed, 0 failed**
  (869s). The earlier silent result was a harness artifact, not a failure — the run is now on record.
- `kasirmu-core` clippy caught a `redundant_closure` in my own first fix
  (`.and_then(|v| blank_to_none(v))` → `.and_then(blank_to_none)`). Fixed before commit; the lint is
  why the commit shows the narrower form.

**Tally:** 42 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 58 — MSL-35: a terminal token could skip the memo-write admin key

### The finding, from a sibling divergence on a security gate

`routes/memos.rs` (216) was unread. Its write guard `require_tenant_write` is a documented sibling of
`routes/tokens.rs::require_admin_write`, and the two do not agree:

```rust
// require_admin_write (tokens.rs:158-175) -- TWO defences:
if !admin_key_authorised(headers, configured) { return 401; }
if claims.terminal_id.is_some()               { return 403; }

// require_tenant_write (memos.rs:53) -- documented as mirroring it, but:
if claims.terminal_id.is_none() && !admin_key_authorised(headers, admin_key) { return 401; }
```

The memos condition is **inverted**: the admin-key check only runs when the token has NO
`terminal_id`. So any token carrying a terminal scope skipped the admin key entirely on
`POST /api/v1/memos/sync` — the tenant-wide memo reconciler (upsert + delete-by-omission).

**The giveaway was the comment, not the code.** The sentence directly above the guard said the
exemption applied *"only when the deployment chose to allow terminal credentials at all"* — and the
function never consulted `AppState::allow_terminal_credentials`. Grepping it across the file returns
**zero** hits. The sibling that MINTS terminal tokens does check it (`tokens.rs:198`), so the two
disagreed about when a device credential is legal at all.

### Severity, and why I did not call it HIGH

Reachability was measured, not argued. The desktop local API sets
`allow_terminal_credentials: false` (`kasirmu-local-api/src/lib.rs:434`) and mounts these routes anyway
— `router_with_openapi` is called with that same state, and `/api/v1/memos/sync` is registered in the
shared `router()` (`kasirmu-api/src/lib.rs:357-360`). So the route IS mounted on a surface that
disabled device credentials. What saves it today is the other end: the only production mint of a
terminal-scoped token is `tokens.rs:236`, gated by the same flag at `:198`, returning 400 before it can
reach `create_token_full`. **No terminal token can currently exist on that surface**, which makes this a
latent defence-in-depth divergence rather than a live hole — MEDIUM, with the reachability written down
so the next reader does not have to re-derive it. It becomes live the moment any of the three conditions
changes: the flag flips, the mint gate is relaxed, or the check moves behind a different surface.

### Proven, after my first two attempts at the test were WRONG

The fix makes the guard mirror its sibling: a terminal-scoped token is refused outright (403
`terminal_scope_disabled`) when the embedder disabled device credentials, and the admin key is then
required of every caller that gets past it. The tenant still comes from the claims, never the body, so
cross-tenant isolation never depended on either branch.

**The test was wrong twice, and both times the falsification is what caught it.** First draft asserted
`assert_ne!(resp.status(), OK)`. Disabling the new guard left the test GREEN — a probe showed why: the
request then fell through to the *other* defence (the admin key) and returned 401, which is still "not
200". I then restored the exact pre-fix guard and measured: **503** (`pg_unavailable`) — the request had
walked past the admin-key check entirely and reached the backend branch. So the defect was real and my
assertion simply could not see it.

Rewritten to name the status (`assert_eq!(403)`), the falsification finally bit:

```
left: 503
right: 403
```

which is the pre-fix behaviour stated exactly. Fix restored: 336 `kasirmu-api` lib tests pass (was 335),
clippy clean, `bridge` 1400 pass. Commit `bc7389f8c`.

**Process correction (third of its kind, and the sharpest).** `assert_ne!(x, OK)` on an HTTP status is
not a security assertion — it passes for every unrelated failure the request might hit on its way
through the layers, including the very layer under test. A test that pins an authorization decision must
name the status AND the branch that produced it; where several defences sit in a row, only the exact code
distinguishes "this defence fired" from "a later one did". Both earlier rewrites would have entered the
ledger as verified pins while being blind to the thing they claimed to pin.

### Also read, no findings

- `desktop_link.rs` (506) — PKCE + device-link client. Disciplined throughout: `.map_err` with context on
  every call, an empty `authorizeUrl` rejected explicitly, and the verifier-length constraint documented
  as caught by a test rather than by inspection ("RFC 7636 requires at least 43, so Google rejects the
  shorter value outright").
- `service_health.rs` (362) — `aggregate` returns `Unknown` for an empty set, and `severity_rank` ranks
  `Unknown` BEST, both with the reasoning stated: a rollup should report "the worst thing we actually
  know", not flicker with polling order. Correct and load-bearing in the right direction.
- `memos.rs` read path — every deviation is annotated, including why an admin-minted token may query any
  terminal's memos while a terminal token may not name another.
- A workspace-wide `find_map` census confirms MSL-34 was the ONLY instance of that shape.

**Tally:** 43 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 59 — the authz-gate sweep: no findings, and two of my own false trails

MSL-35 was an authorization-gate divergence, so this pass stopped reading files and enumerated every
gate decision in `kasirmu-api` instead: all 24 production sites of `admin_key_authorised`,
`require_admin_write`, `terminal_id.is_*`, `allow_terminal_credentials` and `SingleTenantSurface`. There
are now four distinct gate shapes in the tree, and the sweep is what makes their relationships
auditable in one view:

| shape | sites | admin key | terminal scope | claims? |
|---|---|---|---|---|
| `require_admin_write` | products x2, tax_rates x2, exchange_rates x2 | yes | deny | yes |
| `users.rs::may_manage_users` + inline key | users | yes | deny | yes |
| `require_tenant_write` | memos::sync | yes | flag-gated (MSL-35) | yes |
| bare `admin_key_authorised` | settings x2, plans x1, terminals x1, tokens x2 | yes | n/a | **no** |

### Why the fourth row is correct, not a gap

The bare-key row looked like the same omission MSL-35 fixed — four handlers checking the admin key with
no terminal-scope test alongside it. It is not, and the reason is checkable rather than arguable:
**those handlers do not take `Extension<ApiTokenClaims>` at all.** `settings.rs` and `terminals.rs`
contain zero references to the claims type; `plans.rs`'s only two references are the import and the
*read* handler's extractor (`:41`), not the write handler at `:89`. With no tenant claim in scope there
is no terminal identity to test, and a device credential can satisfy an admin-key check no better than
any other caller. A terminal-scope denial would have nothing to read.

### Also verified clean

- `users.rs` hand-rolls both defences instead of calling `require_admin_write`, but in the same order and
  with the same status codes (401 then 403, `insufficient_scope`). A duplication worth noting; not a
  divergence.
- `exchange_rates.rs` serves three GETs with no tenant parameter and no auth claims. Verified this is
  correct rather than assuming: `modules/currency` has **zero** references to `tenant_id`, so these rates
  are global reference data, not tenant-scoped rows.
- `read_tiers.rs` + `read_tiers_tests.rs` — the anti-drift test derives the GET route set by parsing the
  router source, after an earlier hand-typed list let `GET /api/v1/memos/active` pass unchecked. It
  guards against its own vacuous pass (`get_routes.len() >= 10`), requires a *reason* per exemption, and
  its failure mode is a missed route rather than a false alarm. I checked the 13 READ_KEY_MAP entries
  against the router by hand: exact cover, no gaps. This is the model the rest of the audit should
  imitate — a structual check that cannot drift.
- `cache.rs` (505) — every Redis error degrades to miss/noop, the fail-safe direction for a cache; the
  B48 fix (`inventory_invalidation_target`) is precise and its reasoning is preserved verbatim.
- `plans.rs:43` / `memos.rs:46` / `images.rs` — `.unwrap_or("default")` on `claims.tenant_id`. Correct:
  `None` is the legacy single-store token shape, and `create_token_full` only omits the claim for it.

### Two false trails of my own, both caught by checking rather than concluding

1. **"`sync_pull.rs` has no tests at all."** I grepped `sync_pull_tests.rs` for `pin_hash|upsert_users`,
   got nothing, and checked the *sibling* test file — concluding the SYNC-06 credential invariant was
   unmechanized. Wrong: the tests live in `sync_client_tests.rs` (the module is wired as a submodule of
   `sync_client`, `sync_client.rs:264`), and all four pass —
   `apply_snapshot_writes_placeholder_pin_hash_for_new_users`,
   `apply_snapshot_preserves_existing_local_pin_hash_on_conflict`,
   `snapshot_user_with_pin_hash_is_rejected`, `snapshot_user_without_pin_hash_deserializes`. The
   invariant's header claims are all backed. **A grep miss inside one file is not evidence about the
   module; the `#[path]` wiring means the test file can live elsewhere entirely.**
2. **"`plans.rs` has no claims on its write path."** True (verified), but I had first concluded it from a
   truncated read of the handler signature; the grep count of 2 made me look again and confirm which
   handler owns them.

**No defects in this pass.** 336 `kasirmu-api` lib tests and 49 `sync_client` tests pass on the
unmodified tree; nothing was committed. The `bridge` suite re-ran green at 1400 for the third time.

**Tally:** 43 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

