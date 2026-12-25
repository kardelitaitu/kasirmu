# Audit stamps relocated from `AGENTS.md`

Relocated 2026-12-25 (Doc Auditor item 1): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.
One deviation from verbatim: the 2026-10-19 correction block opened with a
malformed `<!- -` delimiter, repaired to `<!--` here. The 2026-12-08 EOF
audit block, which sat after the footer to avoid shifting line citations,
moved with the header stack once the shift happened anyway.

---

<!-- Amendment 2026-12-14 (BK): §2 now names **nine** pre-commit steps. Step 9,
     **Rust compile (affected crates)**, runs `cargo check --all-targets` over the
     crates a commit stages. It was added because `HEAD` sat unbuildable for 207
     commits: `43c81ba43` grew `insert_sale_line`'s signature and missed two call
     sites, and none of steps 1-8 ran `cargo` at all — the repository's one
     `cargo check --workspace` lives in pre-push, and a branch with no upstream
     never pushes. The dated stamps below still describe the hook as it stood on
     their own dates and are left as records; the live count is this one. -->

<!-- Amendment 2026-10-09 (BK): §2 gained an EIGHTH step — **Rust format
     (staged)**, a check-only `rustfmt --check` over the .rs files a commit
     stages. The stamp below formerly named a "seven-step gate count", which was right
     when written and is right no longer: the step was added because the
     workspace-wide `cargo fmt --all -- --check` was red at HEAD almost daily
     from other lanes' hunks, so enforcing it at pre-push failed every
     Rust-touching push for drift it did not introduce (measured 2026-10-08).
     The step never auto-formats — see the hook header for why that matters. -->

<!-- Audit stamp: 2026-09-27 · BK · status: ACCURATE · version lock: 0.0.43
     change: roundtrip-economy rewrite — quick card (§0), economy protocol (§1),
     task playbook folded into §1; chunk-read rule replaced by whole-file reads (E4);
     gate count named explicitly at §2 (eight at the time; nine since 2026-12-14);
     discovery directive gains fallback order. -->

<!-- Correction 2026-09-29 (docs-auditor, round 6): the stamp above claimed ACCURATE
     while §4 named four variables the code does not read — KASIRMU_ADMIN_KEY,
     KASIRMU_API_SECRET, KASIRMU_ENFORCE_PLANS, KASIRMU_LICENSE_PRIVATE_KEY. All four
     have ZERO hits under apps/; the server reads the OZ_ spellings. Setting a KASIRMU_
     name did nothing, and the server fell back to its default — which for
     OZ_ENFORCE_PLANS means plan gating silently off, the worst direction to fail.
     Fixed to the OZ_ names, and §0/§4 headings corrected: there is no single prefix.
     KASIRMU_MASTER_KEY was already right and is unchanged. Names verified against
     apps/cloud-server/src/config.rs and apps/license-server; the OZ_ side became
     visible to check-env-docs.py only after that checker's scope was widened to the
     Rust cloud server in round 5. -->

<!-- Amendment 2026-10-07 (docs-auditor, round 52): §7.4 gains a clause the file
     already implied but did not state — a BULK rename cannot earn `done-`. The rule
     itself was correct and unchanged; what was missing is that nothing said a
     batch classification is not an acceptance, which is how `68cecff21` archived ten
     plan files under one commit subject with an R100 each and no command run. Seven of
     the ten refuse the prefix in their own text. §7.4 now requires an ARCHIVED, NOT
     EARNED note in any file archived that way, and the seven carry one. §0's Plan docs
     row is left as written: "done- is earned only when the file's acceptance command
     ran and passed" remains the whole of the earning rule. Verified with
     `python scripts/verify/verify-agents-mirrors.py` (exit 0, every policed mirror agrees)
     and all eight docs checkers (exit 0). -->

<!-- Audit 2026-10-11 (docs-auditor, full audit): status ACCURATE — 0 findings, no
     edit made to any rule. Every truth anchor re-verified against the tree: §0's version
     lock (Cargo.toml `version = "0.0.41"`, branch `0.0.41` — both readings are now
     `0.0.42`; this stamp records what that pass measured, not the current lock), §2's eight step names
     (exact match to `.githooks/pre-commit`'s eight `# ──` section headings, and
     `scripts/verify/verify-agents-mirrors.py` re-run → exit 0, "every policed mirror (1)
     agrees with the repo"), §4's eleven env-var spellings (each traced to its reader:
     the six KASIRMU_* deploy names, the four OZ_* server knobs in
     apps/cloud-server/src/config.rs, and KASIRMU_MASTER_KEY as
     `crates/kasirmu-crypto/src/lib.rs:122` with `OZ_MASTER_KEY` the legacy alias at
     :125), §5.2's clippy claim (`dev-ci.yml#cargo-clippy` runs
     `cargo clippy --workspace --all-targets -- -D warnings` — no `--all-features`,
     exactly as written), §7.2's eleven accepted commit types (`.githooks/commit-msg:58`
     is the enforced copy and the two agree), and every path the file names, which all
     resolve. §5.2's "Pre-push / final only" list is guidance to the agent, not a claim
     about the hook: `.githooks/pre-push` runs `cargo check --workspace`, `rustfmt --check`
     (diff) and an advisory `cargo fmt --all --check`, and no clippy — which the wording
     does not contradict, so it is left alone. Footer re-dated to this pass. -->

<!-- Correction 2026-10-19 (docs-auditor): the 2026-10-11 audit above reported §4
     "ACCURATE" on the strength of twelve spellings "each traced to its reader". That
     trace was not performed for the deploy half, and those six names have NO reader in
     this repository: `scripts/release/wrangler-deploy.sh:52-53` (the `CLOUDFLARE_API_TOKEN` / `CLOUDFLARE_ACCOUNT_ID` defaults) reads the bare
     CLOUDFLARE_API_TOKEN / CLOUDFLARE_ACCOUNT_ID and exits 1 without them (:67-70);
     `git grep -n 'KASIRMU_CLOUDFLARE_API_TOKEN|KASIRMU_NORTHFLANK_API_TOKEN' --
     scripts apps .github website` returns nothing. The R2 triple and
     KASIRMU_NORTHFLANK_API_TOKEN were worse than useless: nothing reads them at any
     layer, in or out of this repo. §4 now lists the two bare names and the four OZ_
     server knobs. A SECOND falsehood in the same block was corrected with it: "which
     fails open" was asserted of all four OZ_ names, but only OZ_ENFORCE_PLANS fails
     open — OZ_ADMIN_KEY and OZ_API_SECRET return Err from validate_production
     (config.rs:481-497) and OZ_LICENSE_PRIVATE_KEY is a log.Fatal
     (apps/license-server/main.go:75-78), i.e. fail closed. Both defects share a cause
     worth naming: the claim was written from the migration's INTENT (the rename plan
     lists these KASIRMU_ names) rather than from what the tooling reads, and a plan is
     not a reader. The lesson is the file's own E3/F rule in a new place — trace the
     name to its reader, not to the document that proposed it. -->

<!-- Amendment 2026-12-07 (BK): the development host moved to macOS (Apple Silicon),
     so §4 and §5 are re-framed host-first: macOS is the CURRENT machine, Windows is the
     LEGACY dev box and stays in the file because release.yml still builds and ships the
     Windows installers. No rule changed where it is host-neutral; the shell spellings,
     the setup entry points and the WSL warnings gained a host scope. The
     Git-bash-by-full-path rule is NOT deleted — it is true on Windows and false on
     macOS, where bare `bash` is /usr/bin/bash 3.2. Measured on this machine
     2026-12-07: `sccache` at /opt/homebrew/bin/sccache (required, because
     .cargo/config.toml sets `rustc-wrapper = "sccache"`), system `python3` 3.9.6,
     which cannot parse scripts/verify/verify-ipc-parity.py (3.12 f-string rule), and
     `rustup target list --installed` = aarch64-apple-darwin only (no Android target). -->

<!-- Amendment 2026-12-08 (BK): the Android toolchain was installed on the macOS host, so
     §5's Android row no longer says "absent on this machine". The split is deliberate and
     measured: the bulky, disposable parts (SDK 3.1 GiB incl. NDK 30.0.14904198, plus the
     Gradle cache) live on /Volumes/External, while cargo/rustup and the
     aarch64-linux-android target stay on the internal disk so `cargo build` never depends
     on the enclosure. NDK 30.0.14904198 is chosen to match .github/workflows/android.yml:148,
     NOT the kasirmu-mac-patch/README-MAC-SETUP.md pin (30.0.16248370, a different revision).
     Verified by `bash scripts/android/android-preflight.sh` -> exit 0; no APK build was run, so
     the cross-compile itself is unverified. -->

<!-- Audit 2026-12-08 (docs-auditor, full repair pass): status ACCURATE AFTER REPAIR — 70 findings
     repaired across 49 commits (72 files, +944/-251); NO golden rule changed. PLACEMENT: this record sits at EOF,
     after the footer, on purpose — seven `.agents/` records cite AGENTS.md by line
     (:42, :45, :60, :73, :198, :255, :274) and a header insertion would have shifted every one
     of them. · §7.4's 2026-10-07 amendment says "and the seven carry one": measured now, SIX
     files carried the ARCHIVED, NOT EARNED note when that stamp was written and TEN carry it
     today — every file `68cecff21` renamed — so the count was stale by one then and is complete
     now. The rule itself is unchanged. · §5.2's pre-push list now names what the hook itself
     runs (`scripts/run-pre-push.py:431,:184`), which is what the 2026-10-11 stamp said the
     wording did not contradict but a reader could still misread. · §0's Plan docs row and §7.4's
     rename clause were corrected for the 2026-12-07 move of the plan corpus into `docs/plans/`
     (`ded55d5a3`), which had left both clauses pointing at the root. · Re-verified against the
     tree this pass: 0.0.42 in all four manifests, branch 0.0.42, eight pre-commit steps matching
     `.githooks/pre-commit`'s eight banners, 11 commit types, the no-`--all-features` clippy
     carve-out, all 20 named paths, all 8 npm scripts, all 7 env names with readers (and the
     KASIRMU_CLOUDFLARE_*/KASIRMU_NORTHFLANK_* negative claim still true),
     `verify-agents-mirrors.py` exit 0, and §4's fail-direction anchors re-pointed to
     `config.rs:481-497` — `validate_production` moved, and the directions hold unchanged
     (OZ_ADMIN_KEY/OZ_API_SECRET fail CLOSED, OZ_ENFORCE_PLANS fails OPEN). -->

> last audited 25-12-26 by docs-auditor
