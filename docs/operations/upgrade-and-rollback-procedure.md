<!-- Audited — full stamp history: docs/records/audits/operations-upgrade-and-rollback-procedure-audit-stamps.md -->

# Desktop and Mobile Upgrade Round-Trip & Rollback Procedure

This document specifies the standard operating procedure for upgrading kasir.mu across releases, verifying installer and update manifest signatures, preserving SQLite databases and settings, and executing an emergency rollback if an upgrade encounters fatal regressions or schema incompatibility.

---

> Scope: this procedure applies once a signed multi-platform release exists. v0.0.43 is macOS-only (unsigned arm64 DMG + checksum), with no updater manifest and no Windows rollback installer.

## 1. Cryptographic Signature & Manifest Verification

All automated updates and versioned/pilot release installers are signed with an Ed25519 Minisign key before distribution. The rolling `dev-builds` prerelease is the sole exception (ADR-79 amendment 2026-12-29): its unsigned desktop installers and Android debug APK carry no updater manifest, are internal test builds only, and are outside this procedure. The public key is embedded at `apps/desktop-tauri/tauri.conf.json` under `plugins.updater.pubkey`.

### 1.1 Local & Pipeline Self-Test

Before triggering or applying updates, run the updater signature self-test:

```bash
node scripts/verify/verify-updater-signature.mjs --self-test
```

**Acceptance criteria:** Must print `self-test: signature verification (incl. tamper rejection) PASSED` and exit with code 0.

### 1.2 Release Manifest Verification

For each release asset, the updater client checks the manifest (`beta.json` first,
then `latest.json` — both configured in `tauri.conf.json`, and `release.yml` copies
`latest.json` to `beta.json` byte-for-byte, so the second is a FALLBACK for a client
whose first request fails rather than a separate channel):

```bash
node scripts/verify/verify-updater-signature.mjs <manifest.json> <platform> <payload-path>
```

The path must be the payload the CLIENT downloads and installs, which is also the
file whose `.sig` the manifest was built from — not the plain installer page
somebody might expect: macOS installs `<productName>.app.tar.gz`, Linux installs
the `.AppImage`, and Windows installs the `.exe` (or `.msi`) itself
(`tauri-plugin-updater-2.10.1/src/updater.rs:968-975` and `:920-930`).

Example for Windows x64:
```bash
node scripts/verify/verify-updater-signature.mjs latest.json windows-x86_64 "kasir.mu_<version>_x64-setup.exe"
```

---

## 2. Upgrade Procedure (v0.0.42 → Next Version)

Upgrades are designed to be non-destructive to user state, settings, and business ledgers.

### Step 1: Pre-Upgrade State & Database Snapshot
1. Locate the active store database:
   - **Windows Desktop:** `%APPDATA%\mu.kasir.app\kasir.db` (or custom path set via `--db`) —
     resolved by `apps/desktop-tauri/src/state.rs:1295` (`resolve_db_path` =
     Tauri `app_data_dir()` + `kasir.db`; `app_data_dir()` is `data_dir()`, which on
     Windows is the ROAMING AppData folder). The one directory migration is from the
     pre-identifier-change `%APPDATA%\com.ozpos.app\oz-pos.db`, copied to the new
     location on first boot when the new database is absent (in `prepare_db_path`, called by `resolve_db_path`). A non-directory app-data path, or a non-regular legacy `oz-pos.db` while `kasir.db` is absent, refuses by name before any copy — fix the path shape rather than retrying the boot. A canonical `kasir.db` that exists but is not a regular file (directory, FIFO, device, broken symlink, or a symlink to one) likewise refuses by name before any copy or open, on desktop and tablet alike; a missing file and a symlink to a regular database are fine.
   - **Android Tablet:** `/data/user/0/mu.kasir.mobile/kasir.db` (Tauri `app_data_dir()`
     resolves to Android's `getDataDir`, which is the package directory itself, not
     its `files/` child). The canonical-path refusal above applies here too — fix the path shape rather than retrying the boot.
2. Ensure active shifts are reconciled or all open transactions committed.
3. Take a manual snapshot of the database before initiating the installer:
   ```bash
   # Desktop CLI snapshot
   kasir --db "%APPDATA%\mu.kasir.app\kasir.db" backup --output "%APPDATA%\mu.kasir.app\pre_upgrade_0.0.42.db"
   ```
   Or via the desktop UI: **Settings** → **Data Management** → **Create Backup**.

### Step 2: Executing the Binary Upgrade
- **Via In-App Updater:**
  1. Open **Settings** → **System Diagnostics**. The updates card is at the top
     of that page; click **Install update**. (There is no **About** screen —
     `AboutSection` was removed as dead code, and this document kept sending
     operators to it. The banner is the other route: it offers the same
     install without opening Settings at all.)
  2. When prompted with the update banner, click **Install Update**.
  3. Tauri hands the downloaded installer to the OS (`basicUi`: the NSIS `.exe` gets
     `/UPDATE`, the MSI gets `/qb+`) and the plugin exits the process. A per-user NSIS
     install (`bundle.windows.nsis.installMode = "currentUser"`, the default and what
     `install.ps1` runs without `-System`) replaces the binaries in
     `%LOCALAPPDATA%\kasir.mu`; a per-machine MSI install replaces them in
     `%PROGRAMFILES%\kasir.mu`.

  **Windows exits the app; macOS and Linux do not.** The plugin's Windows
  installer calls `std::process::exit(0)` after handing off to NSIS/MSI, but its
  macOS and Linux installers replace the payload in place and return — the old
  process keeps running the old code. Both in-app surfaces therefore end on
  "Update installed: close and reopen the app to start the new version" rather
  than pretending the update finished. There is no automatic relaunch:
  `tauri-plugin-process` is not a dependency, and reloading the webview would
  not start the new binary.
- **Via Manual Installer:**
  1. Download the verified installer `kasir.mu_<version>_x64-setup.exe`.
  2. Run the installer. NSIS automatically detects existing installations, replaces executable files, and preserves `%APPDATA%\mu.kasir.app` untouched.

### Step 3

Local SQLite migrations advancing on upgrade are expected; the **cloud PostgreSQL schema is frozen for the pilot** (ADR-79 G6.1) — no cloud schema change ships to the pilot cohort until incremental PG migrations exist.
: First-Boot Migration & State Preservation
1. Launch the updated application.
2. During initialization, `kasirmu-core` inspects and advances the schema:
   - The migration runner refuses a database recording an unknown migration
     dated at or after this build's newest — including a same-day newer release
     (G6.2); known same-date and older/unparseable legacy ids are tolerated
     (`check_not_forward_migrated`, `platform/core/src/database/migrations.rs:423`).
   - Otherwise it runs pending SQLite migrations forward inside a transaction
     (`crates/kasirmu-core/src/migrations.rs`). `OlderButAcceptable` is not a normal
     boot reading: that verdict comes from `validate_candidate`
     (`crates/kasirmu-core/src/db/recovery.rs`), which only grades a restore
     CANDIDATE before a restore.
3. Settings in the `settings` table (tax rates, terminal ID, store preferences) and SQLite WAL data remain intact.
4. Role presets are repaired by three data-only migrations on existing installs: missing Manager/Admin/Staff/Auditor preset grants are appended, Staff gains `products:read`, and 41 stale Staff grants (including `staff:read_identity`, `staff:read_payroll`, and `sales:void`) are removed. Exact preset rows only are changed; custom roles and malformed permission values are untouched, and replay is idempotent. Verify Staff can perform register product lookup after upgrade and no longer holds the revoked grants.

### Step 4: Post-Upgrade Verification
1. Verify app boots to the POS screen without errors.
2. Confirm the version indicator displays the target version.
3. Verify that the previous sales ledger, product catalog, and audit log hash continuity are intact:
   - `Store::verify_audit_chain` returns `is_valid: true`.

The version indicator has a fourth reading an operator will meet here: **update
status unknown** (a warning-toned pill, not the green up-to-date one). It means
the check did not answer — offline, every configured endpoint failed, or the
release URL does not exist yet — NOT that the upgrade failed and NOT that the
build is current. Click the pill to ask again once the machine has network. A
green "Version up to date" is only shown when the update endpoint actually
answered and named nothing newer.

The app now also re-asks on its own, without a reload: coming back online, or
returning to the app after it has been in the background for five minutes while
the answer was still `unknown`. That last trigger is what a till actually does —
it locks, opens the installer, or loses focus many times a shift — and it is
deliberately event-driven rather than a timer, so an idle tablet makes no
requests. A settled answer is still cached for the session: neither "up to
date" nor "update available" can change while the running build does.

---

## 3. Rollback Procedure (Emergency Reversion to v0.0.42)

If an upgrade fails, causes boot crashes, or introduces fatal defects in the retail lane, follow these numbered steps to rollback cleanly without data corruption.

### Step 1: Terminate the Application Process
1. Stop any running instances of the application to release all SQLite database handles:
   ```powershell
   Stop-Process -Name "kasirmu-app" -Force
   # No -ErrorAction SilentlyContinue on purpose: a silent miss here would let
   # Step 3 restore the database while the old process still holds its SQLite
   # handles. The installer registers the product as `kasir.mu`; the process and
   # binary are `kasirmu-app` (apps/desktop-tauri/Cargo.toml `[[bin]]`).
   ```
2. Confirm no locks exist on `kasir.db`, `kasir.db-wal`, or `kasir.db-shm`.

### Step 2: Downgrade Application Binaries
1. Locate the previous installer `kasir.mu_0.0.42_x64-setup.exe` (preserved from the prior release or GitHub Releases).
2. Execute the installer to overwrite the current binaries back to v0.0.42 — in
   `%LOCALAPPDATA%\kasir.mu` for the per-user NSIS installer shipped by default, or in
   `%PROGRAMFILES%\kasir.mu` for the per-machine MSI:
   ```powershell
   Start-Process -FilePath ".\kasir.mu_0.0.42_x64-setup.exe" -ArgumentList "/S" -Wait
   ```

### Step 3: Database Compatibility Check & Restore
1. Evaluate if new schema migrations introduced by the failed version are incompatible with v0.0.42:
   - If the database was migrated by the newer build, the migration runner refuses to
     run (`check_not_forward_migrated` in `platform/core/src/database/migrations.rs:423`)
     and v0.0.42 fails to start rather than run against a schema it does not know.
     (`CandidateVerdict::NewerThanThisBuild` is the same rule for a restore CANDIDATE,
     which is a separate check.)
2. If schema rollback is required, restore the pre-upgrade database snapshot taken in §2 Step 1:
   - **Method A (CLI Direct Restore - Preferred):**
     ```bash
     kasir --db "%APPDATA%\mu.kasir.app\kasir.db" restore --input "%APPDATA%\mu.kasir.app\pre_upgrade_0.0.42.db"
     ```
   - **Method B (Boot Request Swap):**
     Place `<db>.restore-request.json` alongside `kasir.db`:
     ```json
     {
       "candidate_path": "%APPDATA%\\mu.kasir.app\\pre_upgrade_0.0.42.db",
       "requested_at": "2026-12-08T00:00:00.000Z",
       "verdict": "OlderButAcceptable",
       "candidate_schema": null,
       "confirmed_store_name": "Contoh Store",
       "candidate_sha256": "<sha256 of the candidate file, hex>"
     }
     ```
     The writer records all six keys. `verdict`, `candidate_schema` and
     `confirmed_store_name` are what the operator confirmed in the app;
     `candidate_sha256` pins the exact candidate bytes that were
     confirmed. The boot reader re-validates the candidate itself, so a
     stale verdict can never be trusted — but on the **desktop** shell a
     hand-written request carrying `candidate_path` alone is now
     **refused**: the desktop boot path requires a non-empty
     `candidate_sha256` matching the candidate file and rejects an
     unpinned or changed candidate, so Method B by hand must include the
     hash of the snapshot being restored (compute it over the file, do
     not invent it). The mobile boot path verifies the same pin since
     `1851df0bb`, so the hand-written request needs the hash on both
     shells. `confirmed_store_name` must likewise match the
     candidate's carried store name exactly, including any surrounding
     whitespace — it is never trimmed before comparison; blank means
     none recorded and skips the check.
     On launch, the boot supervisor verifies the candidate (`PRAGMA integrity_check`); on both shells it then archives the request (`.restore-request.json.done`, or a unique `.done-<pid>-<nanos>` sibling) **before** creating `<db>.pre-restore.db` and swapping the candidate in, refusing without swapping if the request cannot be retired; on both shells a non-regular candidate or live-database `-wal`/`-journal` sidecar refuses before archiving, leaving the request pending for the next boot.
3. No lock cleanup is needed. `<db>.restore-boot.lock` is claimed through an OS advisory
   lock held on an open handle, so the kernel releases it when the process exits and a lock
   file left by an interrupted boot is inert. Do not delete it to "unblock" a restore: a
   pending request is consumed on the next launch once no other process holds the lock.

### Step 4: Launch and Re-Verify v0.0.42
1. Launch the v0.0.42 desktop application.
2. Verify that:
   - **Settings** → **System Diagnostics** reports version `0.0.42` (the desktop
     status bar's version pill and the update banner read the same probe). There is no
     About page.
   - All catalog products, inventory stock counts, and completed sales match the pre-upgrade state.
   - Sync daemon reconnects to the sync relay server (`/api/sync/status`).
   - Audit hash chain verifies with zero broken links.

> last audited 18-12-26 by docs-auditor

**Credential-envelope check (G5.1):** if the newer build wrote any `kasirmu.v2.…` credential rows (survey `settings.value` for that prefix), a pre-v2 binary cannot read them and must not be run against this database — restore the pre-upgrade snapshot or re-enter/re-activate every affected credential after downgrading. Never run a build older than the licence fail-closed fix against a database holding a v2 `license.api_key`: it would send the sealed value as a plaintext token.
