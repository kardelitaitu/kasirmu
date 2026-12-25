# Engineering Journal - part 12

**Continues [part 11](JOURNAL-part-11.md) from 2026-12-25.** Part 11 was frozen at 1867 lines under the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends on 2026-12-25; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index is [JOURNAL.md](JOURNAL.md).

---

## 2026-12-25 — Journal rotation: part 11 frozen, part 12 opened

**Problem:** Part 11 reached 1867 lines, within 150 of the 2,000-line cap, with lanes appending uncommitted.
**Solution:** Froze part 11 with an explicit sweep of all lanes' finished entries, opened part 12 as the live append surface, updated the journal index. Part 12 is not budget-allowlisted.
**Commits:** rotation commit named in close-out report.

## 2026-12-25 — PR #147 repair round 5 (PR manager lane)
Run 51771879492 Static Gates died at cite-lines (reporting README
startup_tests :535->:547, already fixed by the doc-audit H1 sweep).
Full local pre-clear: all 130 static-gates steps run in order
(123 pass / 4 fail / 3 CI-only skips) plus the 20-step ci-docs-drift job.
Five repairs landed patch-apply + pathspec (staged 7 throughout):
register-hygiene self-test derives baselines from constants; root
allowlist gains README-bahasa.md + SECURITY.md; csp-hashes invokedAsMain
guard; verify-otp cite :769->:863; gate matrix regenerated.
Core/shell/comment-citation/write-transactions budgets held in sequence.
Pushed for verdict; loop until full green.

## 2026-12-25 — Noise transport: truncation no longer reads as clean EOF

**Problem:** `noise.rs` had no sibling test file; `PeerTx::read_line`/`send_line` and `handshake_timeout` were uncovered. Worse, `read_frame` collapsed every EOF into `UnexpectedEof`, so a peer vanishing mid-frame — partial length header or truncated payload — and a zero-length transport frame all surfaced from `PeerTx::read_line` as `Ok(None)`, indistinguishable from a clean disconnect in the peer log. `write_frame` also had no size guard, so the codec could emit a frame its own reader refuses (unreachable from current callers, whose snow output is capped, but the invariant belonged to the codec).
**Solution:** New `crates/kasirmu-lan/src/noise_tests.rs` (42 tests, duplex + loopback only) pinning exact error kinds across the frame codec (exactly-max vs max+1 header refused before payload, zero-length frame, clean vs partial EOF), initiator/responder garbage/EOF/tamper at every handshake step (including the 5s silent-peer `TimedOut`), the bounded plain line (at-cap accepted, cap+1 refused, EOF-partial returned, invalid UTF-8 lossy-pinned), and `PeerTx` over loopback (plaintext cap 65519 ok / 65520 refused, tampered/garbage/short/non-UTF8 frames refused). Six tests failed Red first (partial header, truncated payload, truncated msg1, empty frame, mid-frame EOF, oversized write — the last by blocking, now timeout-guarded). Minimal fix in `noise.rs`: clean EOF before the first header byte stays `UnexpectedEof`; EOF inside a frame, an empty transport frame, and an oversized `write_frame` payload are `InvalidData`. The sole `read_line` caller already branches `Ok(None)` vs `Err` (both disconnect), so behaviour change is confined to the log distinction. Mutation-proved: `len > MAX` → `>=` killed by the exactly-max test; decrypt-failure → `Ok(None)` killed by the tampered-ciphertext test; both reverted hash-identical.
**Commits:** `df8d85cc7` fix(lan): truncated noise frames are not clean EOF (pathspec, `noise.rs` + `noise_tests.rs` only; journal left uncommitted).
**Test counts:** `bash scripts/tests/test-tdd.sh -p crates/kasirmu-lan --test noise_` 57/57 passed (42 new + existing lib/client noise tests), rustfmt check clean, pre-commit hook green. One deliberate 5s test (silent-peer handshake timeout — no seam to shorten the const).
**Remaining risks / follow-ups:** Plain-path invalid UTF-8 is lossy-decoded by design (pinned, not refused) — the JSON layer above rejects the replacement characters. Msg1's ephemeral key is unauthenticated by the XX pattern, so a flipped msg1 byte only fails later at msg2/msg3 MAC checks. Coverage estimate: noise.rs uncovered lines drop from 58 to roughly the unreachable builder-error branches; lan crate roughly +3–4 points toward the 85 target (not re-measured this slice).

## 2026-12-25 — instance-guard coverage: Unusable refusal, volume_dir, storage threshold

**Problem:** platform-instance-guard sat at 58/75 (77.33%) against the 85 platform-API floor, with file_lock.rs (21/33) and storage.rs (32/37) carrying the uncovered lines. The open-error arm of try_lock_exclusive was untested, so nothing pinned Unusable against Held; the live disk-space tests were all working-directory-relative, so a volume_dir that always answered the current directory passed them; and the 500 MiB threshold boundary was untestable without filling a disk. acquire() on non-Windows platforms was accepted as either variant.
**Solution:** Characterization tests, mutation-proven. Unopenable lock paths (a directory, a missing parent, a regular file where a parent would be) now assert Unusable naming the path and the open failure, never Held — swapping the open-error arm to Held fails the test. acquire() is pinned to Acquired under cfg(not(windows)); swapping it to AlreadyRunning fails. volume_dir is asserted directly against a scratch directory (existing dir/file to themselves, missing leaf and nested missing tail to the nearest existing ancestor, empty and bare-missing-relative to the current directory, root to itself); the always-current-directory mutant fails. The low-storage decision was extracted into a pure storage_is_low with semantics preserved exactly, pinning strictly-below-is-low at the threshold boundary; mutating the comparison or the error arm fails. The error arm still reads an unmeasurable volume as not low: that fail-open choice is pinned as current behaviour, explicitly not endorsed, because is_storage_low has no caller outside this crate today and whoever wires it up should decide deliberately whether unmeasurable should warn.
**Commits:** 65bbf2e09 (test(instance-guard): pin Unusable refusal and non-Windows acquire), 4784fa4d8 (test(instance-guard): pin volume_dir resolution and storage threshold). Neither pushed.
**Test counts:** platform-instance-guard 12 tests after the first slice, 15 after the second, all passing via scripts/tests/test-tdd.sh -p platform/instance-guard (filtered runs for unopenable, test_acquire_general, volume_dir, storage_low_decision, empty_path, plus full-crate runs before each commit); rustfmt --check clean on the four touched files. Five mutations run and killed, each reverted hash-identical (sha256 verified before/after): open-error Unusable to Held, non-Windows Acquired to AlreadyRunning, volume_dir always-current-directory, threshold comparison flipped to inclusive, fail-open error arm flipped to true.
**Remaining risks / follow-ups:** Canonical coverage was not re-measured in this lane (the shared llvm-cov protocol is sequential and workspace-wide); the estimated gain is roughly +5 to +7 covered lines, around the +6 needed for 85, and needs a canonical re-measure to confirm. Still uncovered by construction: the flock-failure arm of try_lock_exclusive and the statvfs/CString error arms, which no portable test input reaches now that volume_dir resolves to an existing ancestor. The is_storage_low fail-open question and its dead-API status remain open for whoever wires it up.

## 2026-12-25 — LAN forwarder: blank PSK no longer unlocks a non-loopback bind

**Problem:** `LanEventForwarder::run()` refused a non-loopback bind only when the PSK was `None`. `Some("")` or a whitespace-only PSK bound externally behind noise keys derived deterministically from the PSK string (`noise_psk_bytes`/`noise_static_secret` are plain SHA-256 of it), so the "secret" was publicly reproducible by anyone on the LAN — contradicting the documented contract that `0.0.0.0` is refused unless a *non-empty* `lan_server.psk` is set (crate README + lib docs). The desktop caller already classified blank as unset via `Settings::lan_psk_state`, so production was mitigated at that one call site; the crate boundary itself — the layer LAN-A deliberately put the bind check in so callers cannot compare wrongly — still accepted the blank. The loopback classifier also granted its exemption on a host prefix: `[::1]garbage` classified as loopback (the subsequent bind would have failed, so no exposure, but the exemption should not be earned by a malformed address).
**Solution:** Extracted the pure predicate `bind_must_be_refused(bind_addr, psk)` and wired `run()` to it: a non-loopback bind now requires a usable PSK — present and non-blank, with blankness mirroring `lan_psk_state` exactly (`trim().is_empty()` counts as unset; a set value is used untrimmed, so `" secret "` still derives the peer's key). Loopback behaviour is deliberately unchanged: no-PSK loopback still serves plain JSON confined to the host, and blank-PSK loopback still runs the peer handshake as before. The classifier fails closed on malformed suffixes/ports (`[::1]garbage`, `[::1]:garbage`, `localhost:garbage`, `localhost.`, leading-space and shorthand forms); `LOCALHOST` and the full 127/8 range (`127.0.0.2`) remain loopback. Red first: both new tests failed on the extracted-but-unfixed predicate/classifier (`0.0.0.0:9180 with psk Some("") must be refused`; `[::1]garbage must NOT count as loopback`). Mutation-proved: reverting the blank gate to `is_some()` and removing the bracket-suffix validation each failed exactly the new test, with hash-identical restore (`f08c124e…`) after each. No test binds a non-loopback address; the refusal seam is the pure predicate.
**Commits:** `d825d0c03` fix(lan): refuse non-loopback bind behind a blank PSK (pathspec: `crates/kasirmu-lan/src/lib.rs`, `crates/kasirmu-lan/src/lib_tests.rs` only; not pushed).
**Test counts:** 3 new tests (`bind_must_be_refused_for_blank_psk_on_non_loopback`, `bind_addr_is_loopback_classifier_edges_fail_closed`, `run_returns_promptly_on_bind_conflict`); `test-tdd.sh -p crates/kasirmu-lan --test bind_` 4/4 pass immediately before commit; rustfmt clean. Coverage not re-measured; estimated lib.rs uncovered 11 → ~5–7 (new predicate/classifier arms and the bind-error arm are covered; the `run()` refusal arm itself remains uncovered by design).
**Remaining risks:** `run()` still returns `()` — refusal and bind-conflict are log-only and unobservable to the caller (the bind-conflict return is now pinned by test). API follow-up, deliberately not done here to avoid breaking callers outside this slice: return a `Result`/status from `run()` (or a fallible constructor) so the desktop shell can surface "LAN forwarder not serving" instead of silently running without it. A blank PSK on loopback still derives known keys, confined to the host by the bind; refusing or normalising it there is a separate behaviour decision.

## 2026-12-25 — LAN client stub-server matrix: bounded plain reads, honest backoff

**Problem:** `client.rs` sat at 121/176 covered lines with the refusal paths untested, and two suspected bugs were real. (1) The plain client read its discovery and steady-state lines with unbounded `read_line` — a peer that never sent a newline grew the buffer without limit, even though the server side already caps plain lines via `read_bounded_line`. (2) Reconnect backoff reset on bare TCP connect, before the Noise handshake, so a refusing or wrong-PSK peer was redialled at a fixed 200 ms forever (measured 8 attempts in 1.6 s against an instantly-refusing stub).
**Solution:** New `crates/kasirmu-lan/tests/client_stub_tests.rs` (19 tests, raw `TcpListener` on `127.0.0.1:0` only, all waits timeout-bounded): plain discovery fields, ping/empty skipping, malformed/event-first/ping-first/empty-first first lines, EOF reconnect + re-discovery, plain uplink trim + async send, bounded uplink queue (256, then `Full`), stop-never-reconnects; Noise refusals (garbage msg2, oversized msg2 header, close after msg1, empty-string PSK still selects Noise) all redial instead of hanging; a full Noise responder stub pins malformed-discovery swallow (unlike plain mode, no raw fallback), ping/empty frame skipping, uplink decrypt, bad-ciphertext and invalid-UTF8 drops; `LanEvent::parse` matrix over all KDS variants, CRDT, malformed/unknown/truncated typed lines falling back to exact-text `RawJson`. Three tests failed Red first (both oversized-line drops, backoff growth). Minimal fix in `client.rs` only: plain reads go through `read_bounded_line` (EOF before discovery is now an immediate `UnexpectedEof`), and backoff resets only once a connection proves itself (discovery answered / steady-state frame seen, conveyed via an out-parameter so established-then-dropped also resets — pinned by its own timing test). Mutation-proved: dropping the plain ping filter and swallowing a malformed discovery line each killed their test; both reverted hash-identical (sha256 `f120139c…`).
**Commits:** `28697261a` fix(lan): bound plain client reads, backoff only resets once established (pathspec, `client.rs` + `client_stub_tests.rs` only; journal left uncommitted).
**Test counts:** `bash scripts/tests/test-tdd.sh -p crates/kasirmu-lan --test client_stub` 19/19 passed; existing `--test lan_client` 3/3; rustfmt check clean on both files; pre-commit hook green. Two timing tests observe the client's own backoff via accept counts (~1.6 s each).
**Remaining risks / follow-ups:** The plain discovery read and the Noise discovery-frame read still have no timeout and do not observe shutdown — a silent-but-connected peer parks the client task past `stop()` until it speaks or drops (pinned indirectly, not fixed: needs a select/timeout decision shared with the handshake timeout const). Empty-string PSK is pinned as Noise-selected, not refused — whether config validation should reject it belongs to the settings layer. Coverage estimate: most of `client.rs`'s 55 uncovered lines are now exercised (refusal, fallback and uplink branches); lan crate gains roughly +2–3 points toward the 85 target (not re-measured this slice).

## 2026-12-25 — LAN sync pure boundaries: zero TTL, empty identity, stale snapshots

**Problem:** The sync modules (`handlers`, `table_sync`, `kds_sync`, `crdt_sync`, `replay`) carried uncovered pure boundaries, and four of them were wrong. A wire-supplied `lease_ttl_ms: 0` returned `Ok` for a lease expired at the grant instant (`expires_at == now`, readers filter `expires_at > now`), so the holder believed it owned the table while peers saw it free. An empty `device_id` was a real identity: `subscription_from_wire` kept `Some("")`, a discover refinement erased the hello identity into `""`, and `ReplayKey::from_subscription` keyed every such peer into one shared `Device("")` offline queue each could drain from the others. A snapshot key baked into the static discovery payload was served as live to an opting peer whenever the matching provider was missing or mismatched. `delta_belongs_to_store` treated `Some("")` as a tenant named empty, refusing legacy batches (both production callers filter empties first, so this was defence-in-depth, not a live refusal).
**Solution:** Red first: seven new tests failed on the unfixed code (zero TTL, empty tenant, empty device in wire/refinement/replay, stale keys, provider mismatch); the pinning tests passed as characterization. Fixes are boundary-local: zero TTL takes `DEFAULT_TABLE_LEASE_TTL_MS` like a missing field; empty tenant counts as unstamped; empty device id is no identity at the wire, refinement, and replay-key boundaries (address-queue fallback); opted-in discovery snapshots strip any baked-in key before injecting, while unrequested snapshots and non-opting peers keep byte-identical legacy payloads. Deliberately pinned, not fixed: `release` of an expired-but-unpruned lease returns `true` — it carries no clock, callers ignore the boolean and broadcast either way, and changing the signature reaches outside this slice. New `handlers_tests.rs` covers all five handle factories, `handler_type`, verbatim `broadcast`, and no-receiver firing; table/kds/crdt/replay tests pin force_release, exact-expiry, renewal, missing-field default, tag/event names, and eviction counts.
**Commits:** `0d49dd61c` test(lan): pin handler factories, broadcast, handler types; `aa13c6b7d` fix(lan): default a zero table-lease TTL; `11d791ce4` fix(lan): treat an empty CRDT tenant as unstamped; `fda8c801f` fix(lan): drop stale discovery snapshots for opting peers; `ceab84cca` fix(lan): empty device id falls back to address replay queue. Pathspec only, not pushed; journal left uncommitted with the other lanes' entries.
**Test counts:** 17 new tests. Module runs immediately before committing, via `bash scripts/tests/test-tdd.sh -p crates/kasirmu-lan --test <module>::tests`: handlers 2/2, table_sync 12/12, crdt_sync 5/5, kds_sync 38/38, replay 12/12. Four mutations across four files each killed exactly its test (zero-TTL condition, tenant filter, stale-key removal, replay empty filter), restored hash-identical (sha256 verified) and re-passed. rustfmt clean on touched files; pre-commit hook green on all five commits.
**Remaining risks:** Coverage not re-measured (canonical llvm-cov is sequential/workspace-wide); estimated gain is most of the handlers 23, table 15, kds 14, crdt 11, and replay 8 uncovered lines at baseline, roughly +55–65 covered lines in the crate. Whitespace-only device ids/tenants are still treated as real values (only empty is normalised, matching the callers' existing `is_empty` filters). A stale snapshot key for an unrequested snapshot remains in the payload by design, as legacy content.

## 2026-12-25 — LAN peer identity/discover matrix: empty device_id binds nothing

**Problem:** `peer.rs` was the lan crate's largest uncovered file (221/332 lines) and its pure decision surface — `uplink_identity_claims`, `dispatch_uplink`, `is_uplink_line`, `DiscoverMsg` — had no direct tests. Writing the matrix exposed an inconsistency: an empty `device_id` already spelled "no claim" in identity claims and "unbound" in dispatch, but subscription building treated `Some("")` as a presented identity. A bare `{"op":"discover","device_id":""}` manufactured a subscription instead of staying legacy, a refinement discover with an empty id erased an identity bound earlier (merge only preserves on `None`), and offline replay keyed by a shared `Device("")` queue that every empty-id peer would drain and fill.
**Solution:** New `crates/kasirmu-lan/src/peer_tests.rs` (24 tests): every claim field alone/all/reversed-wire-order, absent/null/empty vs non-string (number/bool/array/object) per field, non-object/malformed/trailing-garbage lines, nested/case-variant/duplicate-key/whitespace-only claims, CRDT batch items (foreign origin, non-array batch, non-object items, non-string item origin, non-origin fields ignored), dispatch bound/unbound/empty-bound/whitespace-bound across all fields plus batch smuggling and malformed-never-reaches-handler, exact uplink prefixes vs whitespace/key-order/case spellings, and `DiscoverMsg` defaults/full/malformed-field-types/other-op parsing. Two tests failed Red first (empty-id subscription manufactured; bound identity erased to `Some("")`). Minimal fix in `peer.rs` only: both discover branches now build the subscription via `subscription_from_discover`, which normalises an empty `device_id` to `None` at the single ingestion point, so subscription, identity binding and replay key agree. Non-array `batch` and nested claims were pinned as-is: the CRDT wire type rejects a non-array batch downstream, and handlers read the same top-level fields the gate checks.
**Commits:** `3a63c9614` fix(lan): empty discover device_id binds no identity (pathspec, `peer.rs` + `peer_tests.rs` only; journal left uncommitted).
**Test counts:** Red 22 pass / 2 fail (the empty-id pair); Green `bash scripts/tests/test-tdd.sh -p crates/kasirmu-lan --test peer::tests` 24/24. Mutation-proved, both restored hash-identical (`0df7606e…`): empty claim pushing a claim killed by 4 tests; batch items ignored killed by 6 tests. rustfmt check clean; pre-commit hook green. Two earlier test-tdd attempts were blocked by other lanes' in-flight files (untracked integration test, then a `crdt_sync.rs` lifetime error), not by this slice.
**Remaining risks:** Coverage not re-measured this slice; estimate +55–70 covered lines in `peer.rs`, lan roughly 1069→~1130/1375 (~82%, target 85), remaining peer gap mostly the `handle_peer` socket phases. A whitespace-only device id is still a presented identity everywhere (pinned, consistent with claims). `subscription_from_wire`/`ReplayKey::from_subscription` in their own modules still accept `Some("")` if a future caller bypasses the discover ingestion point.

## 2026-12-25 — Final verification: instance-guard and lan both clear 85

**Problem:** The instance-guard and lan coverage batches landed slice by slice without a canonical re-measure, so neither crate's position against the 85 platform-API target was evidence. Baselines: platform-instance-guard 58/75 (77.33%), kasirmu-lan 1069/1375 (77.75%).
**Solution:** Final verification at HEAD `3a63c9614`, serialized under the sync-lane lock, dev profile with `CARGO_PROFILE` unset, crate paths clean (unrelated in-flight files in the license-server, foundation, superseded-docs, and journal paths were left undisturbed). Full suites via `cargo nextest run -p <crate> --all-features`: platform-instance-guard 15 passed / 0 failed / 0 skipped; kasirmu-lan 215 passed / 0 failed / 0 skipped. Canonical measurement (`cargo llvm-cov clean --profraw-only` before each run, `cargo llvm-cov -p <crate> --all-features --json --summary-only`), twice per crate: the first pair read platform-instance-guard 69/109 (63.30%, regions 91/150 = 60.67%) and kasirmu-lan 1293/1471 (87.90%, regions 1916/2214 = 86.54%), identical across both runs. The instance-guard denominator was a stale-object phantom, not a regression: covered lines had risen 58 to 69 while the denominator had grown 75 to 109, storage.rs alone read 36/71 against a 172-line file whose current code accounts for 40 denominator lines, and the full JSON carried a second, older crate hash whose `volume_dir`/`imp::get_disk_space`/`is_storage_low` functions sat at pre-extraction line spans (comment lines included) with count 0. Per the stale-object protocol in `scripts/coverage-floors.json`, a full `cargo llvm-cov clean` was run in a quiet window (no cargo processes running) under the same lock and both crates were re-measured twice: platform-instance-guard 69/78 (88.46%, regions 91/101 = 90.10%, functions 10/11) and kasirmu-lan 1293/1471 (87.90%, regions 1916/2214 = 86.54%, functions 163/188), identical denominators and covered counts in both runs, and covered lines unchanged from the phantom run for both crates — the clean removed 31 stale denominator lines from instance-guard (storage.rs 71 to 40) and none from lan. Both crates clear the 85 target; no further slice is needed for either.
**Commits:** instance-guard `65bbf2e09` test(instance-guard): pin Unusable refusal and non-Windows acquire; `4784fa4d8` test(instance-guard): pin volume_dir resolution and storage threshold. Lan `df8d85cc7` fix(lan): truncated noise frames are not clean EOF; `d825d0c03` fix(lan): refuse non-loopback bind behind a blank PSK; `28697261a` fix(lan): bound plain client reads, backoff only resets once established; `0d49dd61c` test(lan): pin handler factories, broadcast, handler types; `aa13c6b7d` fix(lan): default a zero table-lease TTL; `11d791ce4` fix(lan): treat an empty CRDT tenant as unstamped; `fda8c801f` fix(lan): drop stale discovery snapshots for opting peers; `ceab84cca` fix(lan): empty device id falls back to address replay queue; `3a63c9614` fix(lan): empty discover device_id binds no identity. This verification added no commits; the journal entry is left uncommitted.
**Test counts:** Full suites as above (15/15 and 215/215, 0 skipped); each llvm-cov run also executed its crate suite green (15 and the lan binaries respectively). Per-file uncovered, descending — instance-guard: file_lock.rs 5 (28/33), storage.rs 4 (36/40), single_instance.rs 0 (5/5). Lan: peer.rs 108 (231/339), noise.rs 24 (237/261), client.rs 13 (177/190), kds_sync.rs 10 (187/197), replay.rs 8 (167/175), lib.rs 6 (141/147), table_sync.rs 6 (82/88), handlers.rs 2 (46/48), crdt_sync.rs 1 (25/26).
**Bugs fixed in the batch:** truncated/empty Noise frames and oversized writes no longer read as clean EOF; a blank PSK no longer unlocks a non-loopback bind and the loopback classifier fails closed on malformed suffixes/ports; plain client reads are bounded and reconnect backoff resets only once a connection is established; a zero table-lease TTL defaults instead of granting an already-expired lease; an empty CRDT tenant counts as unstamped; stale baked-in discovery snapshot keys are no longer served as live to opting peers; an empty device id binds no identity at discover ingestion, wire subscription, refinement, or replay keying (no shared empty-id replay queue). Instance-guard was characterization: Unusable vs Held, non-Windows acquire, volume_dir ancestor resolution, and the 500 MiB threshold boundary are pinned, with the storage_is_low extraction preserving semantics exactly.
**Remaining risks:** peer.rs remains the lan crate's largest uncovered file (108 lines, mostly the handle_peer socket phases) and file_lock.rs the instance-guard remainder (the flock-failure arm); both crates clear 85 without them. Whitespace-only device ids/tenants are still presented values everywhere, pinned consistently. The is_storage_low fail-open error arm and the log-only `run()` refusal remain deliberate open decisions for whoever wires those APIs up. The phantom denominator is a reminder that profraw-only cleans do not evict stale objects after code moves: a denominator that grows while covered lines also grow, or per-file denominators implausible against file size, should trigger the full-clean protocol before any floor decision.

## 2026-12-25 — Post-merge doc round + hashless-entry correction

**Problem:** PR #147 merged to main; branch/ruleset doc claims stale, ADR48/18
stale batch owed, advisory accusations 12 with 0 true, 44 hashless Commits
paragraphs across parts 10-12 (not 17; that counted part 11 only).
**Solution:** Post-merge sync 5716ef4df (ruleset required contexts verified
via gh api; counts re-measured; deploy coordinates repointed). ADR48
1f3cf73ff, ADR18 ea66812b5 (FIFO contradiction flagged for owner ruling).
Advisory tuning b5fd2193b: interval + restricted prefix + clause-scope,
accusations 12 to 4, promotion not earned. Plans census 41ea8d380.
**Hashless correction (append-only):** part 10 lines 202/240/323/619/728/
793/817/840/925/1077/1124/1153/1225/1426/1456/1508/1540/1717/1743/1755/
1791/1845/1871/1946/1971 = 2254aa5fb f8d586e98 1fea3e8cc 031edbb6f
932ecdc39 77b903352 db7baf3ee 39ce0e182 f7fd2b706 9f728dda5 d0526265a
(9f728dda5+d0526265a+af0d5fc46) 6086d7649 1205655e3 49a022ff4 65bdd83ef
e04fade5c 3b140261f e4f464788 f97a2a3e4 d93580234 e3cd4cfd5 631c6bc38
6ea6abf87 6668c3427. Part 11 lines 247/375/491/522/554/598/640/687/709/
741/966/988/1009/1030/1250/1404/1513/1853 = 0d3493574 0fc3e4164
f1f8e2847 b41388075 ff3148721 df3e9963d a0f5a63a5 b7dd5c975 e7a05564a
f810f176e 3c5620b88 df8c09a2d e2daa6cfc 2dd3e3917 0a6c471f6 b94c59ea3
a23569562 be13cb255. Part 12 rotation entry = df9aa8bbb.
**Commits:** 5716ef4df, 1f3cf73ff, ea66812b5, b5fd2193b, 41ea8d380.
Nothing pushed from this lane.

## 2026-12-25 — kasirmu-hal coverage batch: 81.85 to 90.22, clears 85

**Ranking update:** The standing coverage ranking around this lane,
with the hal result from this entry folded in, is:

| Crate / group | Coverage | Target | Gap | Notes |
| --- | ---: | ---: | ---: | --- |
| platform-core | 82.39% | 85 | 2.61 | below target; next named candidate |
| kasirmu-hal | 90.22% (3193/3539) | 85 | above by 5.22 | this lane; baseline 81.85% |
| platform-kernel | above target | 85 | — | already over target |
| kasirmu-local-api | above target | 85 | — | already over target |
| kasirmu-media | exactly 80% | 80 | 0.00 | at target, no margin |
| modules-* | above target | 80 | — | already over target |

**Problem / why hal:** At baseline kasirmu-hal measured 2544/3108 =
81.85% against the 85 platform-API target (gap 3.15 points, 564
uncovered lines, 98 covered lines short at the baseline denominator),
while platform-kernel and kasirmu-local-api were already above 85 and
the modules group was above its 80 target. Hal was chosen because a
large share of its uncovered lines sat in reachable pure logic —
loopback/EDC codec and authorisation, TCP/serial transport bounds,
scanner/HID decoding, ESC/POS, receipt and KDS-chit rendering — where
fail-closed fixes plus pins could move the number, rather than only in
hardware-bound paths. platform-core at 82.39% (gap 2.61) is the
remaining named below-target crate in the table above.
**Solution:** Eighteen hal commits landed on 2026-12-25, grouped by
slice. Loopback/EDC: `4a9f7655a` codec decode fails closed on
malformed frames, `f9d90bfd3` codec encode refuses injectable or
oversize fields, `bd17d1b9c` authorize never fabricates a capturable
id, `75ebd62b8` unknown loopback address fails closed offline,
`09fb67564` resilient EDC stale completions and zero config.
Transport/scanner: `a053fb0cd` TCP printer retry reports the first
failure, `8a611dac0` TCP address normalisation and resume bounds,
`1594fb404` serial write join failures report Io and drop the port,
`6c9aa065f` serial display drops dead port and sanitizes lines,
`3cd1d4d70` empty scanner frames rejected and multi-key HID decoded,
`bc5e21900` dead first-key HID helper dropped. Identity/types:
`5749a3de4` fake-port write-path pins for the serial printer,
`f44e89636` drawer pin table and refusal kinds, `f3c02f24f`
HalError kind/clone table and empty identity types, `312fa6c04`
bootstrap and discovery device identity normalised. Receipt/render:
`f68f5e522` ESC/POS text filtering and empty/oversize QR/barcode,
`9c82369a9` grouped no-decimal money and blank receipt fields,
`67455f5a9` KDS chit sanitises text and omits blank fields. Across
the range the crate changed 35 files (+5221/-429; production sources
+1320/-384), the rest being sibling tests.
**Verification:** Final check at HEAD `67455f5a9`, serialised under
the sync-lane lock, hal paths clean (unrelated in-flight files in the
license-server, foundation, superseded-docs and journal paths left
undisturbed). Full suite `cargo nextest run -p kasirmu-hal
--all-features`: 643 passed / 0 failed / 0 skipped. Canonical
measurement twice (`cargo llvm-cov clean --profraw-only` before each
run, then `cargo llvm-cov -p kasirmu-hal --all-features --json
--summary-only` to /tmp, dev profile with CARGO_PROFILE unset): both
runs read lines 3193/3539 = 90.22%, regions 4791/5427 = 88.28%,
functions 496/556 = 89.21%, with identical denominators and identical
per-file covered/total pairs; each llvm-cov run also executed the
643-test suite green. Phantom sanity clean, so no full-clean
remeasure was needed: the 3539 denominator sits against 9169 lines
across the 34 measured production files, no per-file denominator
exceeds its file size, and denominator growth from the 3108 baseline
(+431) is explained by the production additions above while covered
lines rose 2544 to 3193 (+649) and uncovered lines fell 564 to 346.
Against the 85 target the crate now clears by 5.22 points (184 covered
lines above the 3009 needed at the current denominator). No floor was
edited in this lane and nothing was pushed; this journal append is
left uncommitted for the multi-lane batch.
**Test counts:** 643 passed / 0 skipped (nextest, all-features), plus
643/643 inside each of the two canonical llvm-cov runs. Remaining
uncovered lines by file, descending: transport/usb.rs 74 (168/242),
drivers/usb_printer.rs 55 (75/130), registry.rs 45 (293/338),
drivers/usb_scanner.rs 32 (108/140), drivers/receipt.rs 24 (643/667),
transport/serial.rs 22 (54/76); every other measured file is at 17 or
fewer uncovered, and 17 files are at 100%.
**Remaining risks / follow-ups:** platform-core (82.39%, gap 2.61) is
the next named crate below its 85 target. kasirmu-media sits exactly
at 80 with no margin, so any denominator growth there drops it below
target. The hal remainder concentrates in USB transport/printer/
scanner paths that need real or faked hardware seams to reach further;
the crate is comfortably above target, so that is optional hardening,
not a target risk. A floor ratchet for hal, if wanted, is a separate
decision from this measurement and was not taken here.

### Website 10-hour plan (2026-12-25 evening)

- Perf raster/SVGO/image budget, refunds + multi-branch guide pairs (20), devices retry, parity, schema OS truth, WebKit 11, CSP promotion staged behind flag.
- Deep audit majors fixed: privileged worker admin authorization, legacy cookie expiry, CSP-report cap, frame protection, gate population floors, honest EDC/KDS/multi-store claims.
- Verified check 0, 1,914 unit, e2e 131/131, sitemap 132. Release flip and linux baselines gated on publish/push. Nothing pushed by website lane.

## 2026-12-25 — PR #156 repair round 1 (PR manager lane)
Opened early for CI signal at 61 commits. Reds: clippy lan lifetime
(+17 masked err_expect in noise tests), citation-drift reports cite
past EOF after specta shrink, website sizes (worker.ts + its test),
latent linux download visual baselines stale after wordmark fix.
Repairs landed patch-apply + pathspec (staged 7 throughout): lifetime
elided, cite :330->:218, worker responses deduped under ratchet
(66157->63404 B, test split 86->86), linux download-1280 pair
regenerated via workflow and eyeballed. No baseline weakened.
Pushed for verdict.

## 2026-12-25 — PR #156 repair round 2 (PR manager lane)
Round 1 verdict 23 pass / 3 fail (website+visual green, aggregator
artifact). Reds: clippy needless_range_loop x2 in hal resilient tests,
comment-citations 2 blank-line cites. Repairs landed patch-apply +
pathspec (staged 7): enumerate OP_NAMES, cites ctx :607->:612
(lock_global) and edc :141/:128->:137/:123. Workspace clippy as CI
pre-cleared exit 0; comment-citations/citation-drift/cite-lines exit 0,
unresolvable 115 unchanged. Pushed; loop until full green.
