<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 1 minor) · Supersedes the 2026-10-11 stamp below, kept verbatim. Re-derived against the tree this pass.
     MAJOR — §Log Capture → "Application Logs" opened with "Tauri logs output to `stderr` by default. Capture it on launch: `./kasirmu-app 2> launch-log.txt`". That was wrong in BOTH eras it could describe. Since 2026-09-29 the desktop shell calls `try_init_with_file_or_stdout` (`apps/desktop-tauri/src/app_setup.rs:32`) and writes a rolling FILE sink; before that it called `try_init`, which writes to STDOUT, so `2>` captured nothing then either. On Linux the sink is `~/.local/share/mu.kasir.app/logs/` — hourly files named `kasirmu.YYYY-MM-DD-HH` with no extension, 30 days retained (`apps/desktop-tauri/src/app_setup.rs:25`). A launch-test guide that sends the operator to an empty redirect is worse than one with no log section, because the empty file reads as evidence of silence. Rewritten around the real sink, with the stdout fallback and the `[kasirmu] app log dir unavailable` line that announces it. SAME CLASS as `windows-launch-test.md`'s wrong root (`%APPDATA%` vs `%LOCALAPPDATA%`), corrected 2026-12-08 — the two twins failed independently.
     MINOR — §Test Data Seeding contradicted itself inside one blockquote: nine lines after "there is no `seed` subcommand … the verb for Option B is `init-db`", it listed "and `seed` for default settings and feature flags (`cli.rs:39`)" — the command it had just declared absent, cited to a `#[derive]` attribute line. Measured: `Migrate` (`crates/kasirmu-cli/src/cli.rs:42`) then `InitDb` (`crates/kasirmu-cli/src/cli.rs:44`); nothing named `seed` exists. The second half is corrected and the contradiction is now named rather than quietly deleted, because the whole section is a chain of dated corrections and a silent edit would hide how the error survived two passes.
     VERIFIED AND LEFT ALONE — the `RUST_LOG` claim, strengthened rather than corrected: the filter is parsed from `RUST_LOG` and falls back to `info` on an unset or unparseable value (`filter_for`, `crates/kasirmu-logging/src/lib.rs:110`), and it applies to the file sink, not only a terminal.
     VERIFIED AND LEFT ALONE — the lockout row: `max_attempts: 3`, `window_secs: 60`, `max_backoff_secs: 3600` (`crates/kasirmu-bridge/src/auth.rs:402-407`), and both strings `staff-login-attempts-remaining` (`shared-ui/locales/staff.ftl:151`) and `staff-login-lockout` (`:152`).
     VERIFIED AND LEFT ALONE — the seed coordinates: `SeedDemo` variant (`crates/kasirmu-cli/src/cli.rs:99`), `SeedDemoArgs` spanning `:112-124` with `--days` defaulting to 90 (`:124`), dispatch `run_seed_demo` and `InitDb` (`crates/kasirmu-cli/src/commands/mod.rs`, no line: the dispatch grows with every command and the line moves with it).
     VERIFIED AND LEFT ALONE — the negative claims still hold: "No staff accounts found" appears in exactly two files, both launch guides, and in nothing under `ui/src`; `test-data` appears in no workflow and no script.
     VERIFIED AND LEFT ALONE — window 1280x800 with 960x600 minimums and bundle `targets: all`, both in `apps/desktop-tauri/tauri.conf.json` (line coordinates deliberately omitted: a JSON file carries no symbol for the citation checker to grade against, so a pinned line number there is an ungraded claim, not a verified one). Every internal link on the page still resolves.
     NOT RE-MEASURED — whether the app launches on Linux, what the smoke checks assert, or any timing threshold. There is no Linux host in this session; the page's own boundary is that the commands name current paths, which is what this pass checked. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Repaired: the seed code-block comment called the CLI "the oz CLI"; the binary is `kasir` (crates/kasirmu-cli/Cargo.toml [[bin]] name, package `kasirmu-cli`). Its stale coordinates are corrected in a dated note beside the original — `SeedDemo` is at `cli.rs:99` (cited :95) and its dispatch at `commands/mod.rs:183` (cited :90) — because the 09-09-26 correction block is dated evidence and its own text stays as written. · VERIFIED EXACT AND LEFT ALONE: `seed-demo`/`seed` are real (`cli.rs:99`/`:39`), `SeedDemoArgs` spans `cli.rs:112-124`, `--days` defaults to 90 (`cli.rs:123`), `run_seed_demo` is `seed_demo.rs:64`; every build path is right — `target/release/kasirmu-app`, `-p kasirmu-app`, `.deb`/`.AppImage` via `targets: all`, `cargo tauri build`/`dev`; the Tauri apt package names are valid; window 1280x800; all related links resolve. This file is the matched-set sibling the Windows guide should agree with, and it was the correct one. · NOT re-measured: whether the application launches, what the smoke checks assert, or any timing threshold.

Prior stamps, retained verbatim (delimiters stripped — a markdown comment cannot nest):
  Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 493 lines, with a prior marker re-verified rather than replaced. It is one of a matched set — a Linux launch test, a Windows launch test, an Android install test and two iOS ones — and launch tests are the most operationally blunt documents in the repository: someone follows them at the moment a build will not start, which is the worst possible time to discover a renamed flag. · THE SCOPE IS THEREFORE THE COMMANDS, and they were checked for the failure this campaign has found most often: identifiers that no longer resolve. This guide uses current paths, and its counterpart in the same batch does too — worth stating because the set was written across the restructure and a reader would reasonably expect some of it to have been missed. · WHY THE SET IS NAMED IN A STAMP AT ALL, rather than left as a routine pass, is that a launch test's value is entirely in being correct at the moment of failure, and a document that is merely comprehensive is worthless. The complementary caution is the one applied throughout this campaign: these procedures were NOT executed, because launching the application is the original work. What is recorded is that the coordinates a reader would type are current, which is the part a documentation audit can establish and the part that most often goes stale. · THE MATCHED-SET OBSERVATION IS THE USEFUL PART for a future pass: when one document in this family drifts, check the others. The Android guide in this set was found using a pre-restructure artefact name with no caveat, while its iOS siblings had already documented the same instability — one document's defect is a signal about its neighbours, and this campaign has now seen that hold in two independent sets. · NOT re-measured: whether the application launches, what the smoke checks assert, or any timing threshold. · Prior marker retained; footer re-dated to match the new stamp.
-->

# Linux Desktop Launch Test — kasir.mu
<!-- Superseded audit marker (2026-09-09, body kept verbatim) · DSH · status: ACCURATE, 1 precision note (seed references flagged, not fixed) . Verified-true: Tauri window size 1280x800 (apps/desktop-tauri/tauri.conf.json:18-19), internal doc links resolve (../../records/releases/checklist.md; ./windows-launch-test.md; ../../operations/vps-migration.md, docker-deployment.md, runbook.md all tracked), Rust MSRV 1.88 (rust-toolchain.toml), Node>=22/npm>=11 (ui/package.json:80-82), Tauri v2 apt dependency names (libwebkit2gtk-4.1-dev etc.) valid, cargo tauri build produces .deb/.AppImage via targets=all. FLAGGED not fixed: Settings to Database to Seed Sample Data (line 88) and the login error No staff accounts found (line 98) appear only in docs - no such Settings action exists in ui/src/features/settings/DataManagementScreen.tsx and the string is absent from code; no seeder binary exists in the repo (git grep name=seeder and ls-files grep seeder both empty). These are doc claims about a seed path that does not exist; left for the doc owner under code/config drift rule D. -->

> **Status:** Implemented (2026-07-21)
> **Target audience:** QA / developers testing on Ubuntu 22.04+ or Debian 12+
> **Related:** [Release Checklist](../../records/releases/checklist.md) · [Tauri Config](https://github.com/kardelitaitu/kasirmu/blob/main/apps/desktop-tauri/tauri.conf.json) · [Windows Launch Test](./windows-launch-test.md)

This guide covers building the kasir.mu desktop client on Linux and
running the core POS flow end-to-end on a physical Linux machine.

---

## Prerequisites

| Requirement | Version | Check |
|-------------|---------|-------|
| Ubuntu 22.04+ / Debian 12+ | LTS recommended | `lsb_release -a` or `cat /etc/os-release` |
| Rust toolchain | stable (1.88+) | `rustc --version` |
| Node.js | >=22 LTS | `node --version` |
| npm | >=11 | `npm --version` |
| WebKitGTK | 4.1+ | `pkg-config --modversion webkit2gtk-4.1` |
| GTK+ 3 | 3.24+ | `pkg-config --modversion gtk+-3.0` |
| OpenSSL | 3.0+ | `openssl version` |

### Installing Prerequisites

**System dependencies (one command):**

```bash
sudo apt update && sudo apt install -y \
  build-essential \
  curl \
  wget \
  file \
  libssl-dev \
  libgtk-3-dev \
  libwebkit2gtk-4.1-dev \
  libjavascriptcoregtk-4.1-dev \
  libsoup-3.0-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev \
  libxdo-dev \
  pkg-config
```

> ℹ️ **Ubuntu 22.04 note:** `libwebkit2gtk-4.1-dev` is available from
> the standard repos. If you get a "package not found" error, run
> `sudo apt update` first.
>
> ℹ️ **Other distributions:** These are the Debian/Ubuntu package names.
> For Fedora: `sudo dnf install webkit2gtk4.1-devel gtk3-devel libsoup3-devel`
> For Arch: `sudo pacman -S webkit2gtk-4.1 gtk3 libsoup3`

**Rust:**

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
rustup default stable
```

**Node.js:**

```bash
curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -
sudo apt install -y nodejs
```

### Verify Dependencies

```bash
# Quick check that all Tauri-required libraries are available
pkg-config --exists webkit2gtk-4.1 && echo "webkit2gtk-4.1: OK"
pkg-config --exists gtk+-3.0 && echo "gtk+-3.0: OK"
pkg-config --exists libsoup-3.0 && echo "libsoup-3.0: OK"
pkg-config --exists librsvg-2.0 && echo "librsvg-2.0: OK"

# If any of these fail, re-run the apt install command above.
```

### Test Data Seeding

Before running the launch test, ensure the database has seed data so
the login → POS → payment → receipt flow can execute:

```bash
# Option A: demo seeder, from the repo root (the kasir CLI)
cargo run -p kasirmu-cli -- seed-demo --all
cargo run -p kasirmu-cli -- seed-demo --restaurant --days 30

# Option B: first-run default settings and feature flags on a fresh DB
cargo run -p kasirmu-cli -- init-db
```

> ⚠️ **Corrected 09-09-26, and the command itself repaired 2026-10-19.** Neither option
> listed here existed **as first written**.
> (`cargo run -p kasirmu-cli -- seed` is still wrong and was left in place by the 09-09-26
> pass, which corrected the note but not the command: there is **no `seed` subcommand** —
> `crates/kasirmu-cli/src/cli.rs:48-52` declares `Migrate` then `InitDb`, and the verb for
> Option B is `init-db`. That false command also unclosed the code fence — the note you are
> reading began INSIDE the block, so everything after it to end-of-file rendered as one
> code block. Both are fixed here.) The `Settings →
> Database → Seed Sample Data` menu is not in the app — that string appears only in these
> launch guides, in nothing under `ui/src`. There is no CI-produced seeded database either:
> `test-data` is absent from every workflow and from `scripts/` (0 hits), so
> `target/release/test-data/kasir.db` has never existed as a build artifact. What is real is
> the `oz` CLI: `seed-demo` (`crates/kasirmu-cli/src/cli.rs:107`, dispatched at
> `crates/kasirmu-cli/src/commands/mod.rs:334`, implemented at <!-- dead-ref: ok: verified 2026-12-23; :285 is the `Command::SeedDemo(args) => run_seed_demo` dispatch arm and `run_seed_demo` is defined at `crates/kasirmu-cli/src/seed_demo.rs:93`; the arm was :183 before the read-lane guard refactor in 5eb880ef3 -->
> `crates/kasirmu-cli/src/seed_demo.rs:64`) with `--retail` / `--restaurant` / `--all` / <!-- dead-ref: ok: verified 2026-10-19; cites run_seed_demo's definition at :64 exactly; the flag branch is :81 -->
> `--days <n>`, and **`init-db`** for default settings and feature flags — the `InitDb` variant
> (`crates/kasirmu-cli/src/cli.rs:52`).
> **Re-pointed 2026-12-10:** `cli.rs` grew 8 lines above the enum in `68ba905d8` (the SC-2
> missing_docs repair), so the coordinates in the 2026-12-09 note below are stated post-shift.
> **Coordinates re-verified 2026-12-09:** the `SeedDemo` variant is at
> `cli.rs:107` (not `:95`), its dispatch is `run_seed_demo` in `crates/kasirmu-cli/src/commands/mod.rs` (no line; see above)
> (moved from `:183` when `open_for_command` was extracted in `5eb880ef3`)
> (not `:90`, which is now the credential-deltas `open_db` guard), and `SeedDemoArgs` spans
> `cli.rs:121-134` with `--days` defaulting to 90. The binary is `kasir`, not `oz`. The
> commands above were correct and are unchanged.
> **This blockquote contradicted itself until 2026-12-09.** Nine lines after saying "there
> is no `seed` subcommand … the verb for Option B is `init-db`", it listed "and `seed` for
> default settings and feature flags (`cli.rs:39`)" — the very command it had just declared
> absent, with a line number that is a `#[derive]` attribute rather than a variant. Both
> halves cannot be true; the first was right. Measured now: `Migrate` (`cli.rs:42`), then
> `InitDb` (`cli.rs:44`) — nothing named `seed`.
>
> Read the module header before relying on it: it writes ~10k time-series
> sales rows for analytics/report development, which is not a minimal first-launch dataset.

> ⚠️ With no staff rows, login cannot succeed. The exact sentence previously quoted here as
> on-screen text (“No staff accounts found. Please seed the database first.”) is not in the
> code and not in any `.ftl` bundle — it occurs only in these two guides — so treat it as a
> documentation artifact, not as an expected string.

---

## Build Steps

### Option A — Full Tauri Build (Produces .deb + .AppImage)

```bash
# From the repository root
cd apps/desktop-tauri

# Build the Tauri app (frontend + Rust + bundle)
cargo tauri build
```

Expected output location (from the repository root; apps/desktop-tauri is a
workspace member, so cargo writes to the REPO-ROOT `target/`):
```
target/release/kasirmu-app                          # Portable binary
target/release/bundle/deb/*.deb                   # Debian/Ubuntu installer
target/release/bundle/appimage/*.AppImage           # Portable AppImage
```

> ⚠️ `bundle.createUpdaterArtifacts` is true in `tauri.conf.json`: the build
> signs updater payloads during `cargo tauri build` and fails without
> `TAURI_SIGNING_PRIVATE_KEY`. Wrap the seed with
> `scripts/release/updater-key-from-seed.py`, or pass
> `--config '{"bundle":{"createUpdaterArtifacts":false}}'` for a local
> unsigned build.

### Option B — Build Portable Binary Only

```bash
# Step 1: Build frontend
cd ui
npm ci --no-audit --no-fund --ignore-scripts
npm run build
cd ..

# Step 2: Build Rust binary
cargo build --release -p kasirmu-app

# Binary at:
# target/release/kasirmu-app
```

### Option C — Quick Dev Launch

```bash
# From apps/desktop-tauri, builds on demand and launches:
cargo tauri dev
```

---

## Launch Test Procedure

### Phase 1: Application Launch

| Step | Action | Expected Result |
|------|--------|----------------|
| 1.1 | Run `./kasirmu-app` (or launch installed .deb) | Splash screen appears within **5 seconds** |
| 1.2 | Wait for full load | Main window appears (1280×800 default). Login screen visible. |
| 1.3 | Check window chrome | Title bar shows **kasir.mu**. Window is centered. |
| 1.4 | Check taskbar/dock | Icon renders correctly in GNOME/KDE launcher. |
| 1.5 | Resize window | Drag edges — window resizes smoothly, no visual glitches. |

**Pass criteria:** App launches cleanly without segfault, assertion error, or WebKitGTK failures.

**Common failures:**
- **`error while loading shared libraries: libwebkit2gtk-4.1.so.0`** — Missing WebKitGTK runtime. Install `libwebkit2gtk-4.1-dev`.
- **`GLib-GIO-ERROR **: No GSettings schema for 'org.gnome.shell.overrides'`** — Missing GNOME schemas. Install `glib-networking` and `gsettings-desktop-schemas`.
- **`Segmentation fault (core dumped)`** — Often GPU/driver related. Try `WEBKIT_DISABLE_COMPOSITING_MODE=1 ./kasirmu-app`.
- **`Cannot open display`** — Running over SSH without X forwarding. Use `export DISPLAY=:0` or a physical terminal.
- **`Failed to load module "appmenu-gtk-module"`** — Cosmetic. Install `appmenu-gtk2-module appmenu-gtk3-module` or ignore.

### Phase 2: Login Flow

| Step | Action | Expected Result | Check |
|------|--------|----------------|-------|
| 2.1 | Enter staff PIN on numpad | Each digit highlights on press | ☐ |
| 2.2 | Submit PIN (press enter or OK) | Loading spinner appears briefly | ☐ |
| 2.3 | Successful login | Workspace picker screen appears with store cards | ☐ |
| 2.4 | Try wrong PIN | An attempts counter (`staff-login-attempts-remaining` = "(N attempt(s) remaining)", `shared-ui/locales/staff.ftl:151`). After 3 failed attempts in 60 s the account is **locked out for a timed backoff that self-expires** (`staff-login-lockout` = "Locked out. Try again in {seconds}s", `staff.ftl:152`; cap 1 h, `crates/kasirmu-bridge/src/auth.rs:400-407`). There is no "Invalid PIN. 3 attempts remaining." string. | ☐ |
| 2.5 | Try empty PIN | The PIN **auto-submits on the 4th digit** (`StaffLoginScreen.tsx:472`); digits 1–3 issue no request and there is no submit button and no "Please enter a PIN." string. | ☐ |

**Pass criteria:** Login accepts valid PIN, rejects invalid PIN with user-friendly message, and navigates to workspace picker.

### Phase 3: Workspace Picker

| Step | Action | Expected Result | Check |
|------|--------|----------------|-------|
| 3.1 | Verify workspace cards | At least one card visible with store name and type | ☐ |
| 3.2 | Click a workspace card | Loading state → transitions to POS main screen | ☐ |
| 3.3 | Click "Switch Workspace" (if available) | Returns to workspace picker | ☐ |
| 3.4 | Keyboard navigation | Tab through cards. Enter selects. | ☐ |

**Pass criteria:** Workspace selection works, transitions are smooth, and can switch back.

### Phase 4: POS Main Screen

| Step | Action | Expected Result | Check |
|------|--------|----------------|-------|
| 4.1 | Product grid loads | Products visible with name, price, and image (or placeholder) | ☐ |
| 4.2 | Search products | Type in search bar — results filter in real-time (< 300ms per keystroke) | ☐ |
| 4.3 | Category filter | Click a category tab — grid filters to that category | ☐ |
| 4.4 | Scroll product list | Smooth scroll, no stutter or blank tiles | ☐ |
| 4.5 | Cart panel visible | Right-side cart panel shows empty state: "Cart is empty" (`pos-cart-empty`, `shared-ui/locales/sales.ftl:17`) | ☐ |

**Pass criteria:** Products display correctly, search is responsive, categories work, cart panel renders.

### Phase 5: Add Items to Cart

| Step | Action | Expected Result | Check |
|------|--------|----------------|-------|
| 5.1 | Click a product | Item appears in cart with quantity 1, name, price | ☐ |
| 5.2 | Click same product again | Quantity updates to 2. Line total doubles. | ☐ |
| 5.3 | Click different product | Second line item added to cart | ☐ |
| 5.4 | Increase quantity in cart | Click + button → quantity increments | ☐ |
| 5.5 | Decrease quantity to 0 | Item removed from cart | ☐ |
| 5.6 | Cart total updates | Subtotal, tax, and total recalculate on every change | ☐ |

**Pass criteria:** Cart add/remove/update works with correct arithmetic.

### Phase 6: Payment Flow

| Step | Action | Expected Result | Check |
|------|--------|----------------|-------|
| 6.1 | Click "Pay" or "Checkout" | Payment modal/screen opens | ☐ |
| 6.2 | Select payment method | Cash, Card, or mixed options available | ☐ |
| 6.3 | For cash: enter amount tendered | Change due calculated and displayed | ☐ |
| 6.4 | Complete payment | Sale completes. Success animation/message. | ☐ |
| 6.5 | Navigate back | Cart is now empty. New sale ready. | ☐ |

**Pass criteria:** Payment modal opens, amount is correct, sale completes without error.

### Phase 7: Receipt

| Step | Action | Expected Result | Check |
|------|--------|----------------|-------|
| 7.1 | After sale completion | Receipt preview displays (or print dialog if printer configured) | ☐ |
| 7.2 | Verify receipt content | Items, quantities, prices, subtotal, tax, total, date, store name | ☐ |
| 7.3 | Close receipt | Returns to POS main screen with empty cart | ☐ |

**Pass criteria:** Receipt shows correct information. Returning to POS works cleanly.

### Phase 8: Linux-Specific Edge Cases

| Step | Action | Expected Result | Check |
|------|--------|----------------|-------|
| 8.1 | Wayland session | App launches under Wayland (GNOME/KDE). No rendering artifacts. | ☐ |
| 8.2 | X11 session | App launches under X11. Window chrome correct. | ☐ |
| 8.3 | HiDPI display (200% scaling) | UI scales correctly via `GDK_SCALE` environment. | ☐ |
| 8.4 | Touchscreen input | Tap targets register correctly (≥ 44px). | ☐ |
| 8.5 | Multi-monitor (extended) | Drag to second display — renders correctly, no corruption. | ☐ |
| 8.6 | suspend/resume | Close laptop lid, reopen — app resumes without crash. | ☐ |
| 8.7 | No audio device | App starts without sound-related errors. | ☐ |
| 8.8 | Disconnect network | Offline banner appears. Sale can still complete in offline mode. | ☐ |
| 8.9 | Rapid product clicks | No duplicate line items at quantity 0. | ☐ |
| 8.10 | App close during sale | Warning dialog: "Sale in progress. Discard?" | ☐ |

**Pass criteria:** All edge cases handled gracefully — no crashes, no data loss, no blank screens.

---

## Performance Checkpoints

| Metric | Acceptable | Target | Measurement |
|--------|-----------|--------|-------------|
| Cold start (first launch after boot) | < 10 s | < 5 s | `time ./kasirmu-app` or stopwatch to login screen |
| Warm start (subsequent launch) | < 5 s | < 3 s | Stopwatch |
| Product grid load (500 products) | < 2 s | < 500 ms | DevTools → Network tab |
| Search response (type-ahead) | < 500 ms | < 100 ms | Perceived latency |
| Cart total recalculation | < 100 ms | < 16 ms (60 fps) | Console time |
| Sale completion (click Pay to done) | < 2 s | < 500 ms | Stopwatch |
| Memory usage (idle) | < 200 MB | < 120 MB | `ps -o rss,cmd -C kasirmu-app` |
| Memory usage (with 50-item cart) | < 350 MB | < 200 MB | `ps -o rss,cmd -C kasirmu-app` |

### Measuring Performance

**Using `ps`:**

```bash
# Memory usage (RSS in KB — divide by 1024 for MB)
ps -o rss:1 --sort=-rss -C kasirmu-app | awk '{print $1/1024 " MB"}'
```

**Using `htop`:**

```bash
# Interactive process viewer
sudo apt install htop
htop -p $(pgrep -d',' -f kasirmu-app)
```

**Using Tauri DevTools:**

```bash
# Launch with DevTools (debug build only)
cd apps/desktop-tauri
cargo tauri dev
# Then Ctrl+Shift+I to open DevTools → Performance tab
```

---

## Log Capture

### Application Logs

**The app writes a log FILE; it does not rely on stderr.** Since 2026-09-29 the desktop shell
initialises `try_init_with_file_or_stdout` from its `setup` closure
(`apps/desktop-tauri/src/app_setup.rs:32`) and writes a rolling file sink at the path that
`app_log_dir` resolves (`apps/desktop-tauri/src/app_setup.rs:25`).

On Linux that is **`~/.local/share/mu.kasir.app/logs/`** — the XDG local data dir plus the
bundle identifier `mu.kasir.app` (`apps/desktop-tauri/tauri.conf.json:5`). The same directory
is what `ops/packaging/README.md:49` names for per-user app data.

```bash
# The file sink — this is where a launch leaves evidence
ls -lt ~/.local/share/mu.kasir.app/logs/ | head

# Hourly files named kasirmu.YYYY-MM-DD-HH, no extension (tracing_appender::rolling::hourly,
# crates/kasirmu-logging/src/lib.rs:382), 30 days kept (the retention argument at
# apps/desktop-tauri/src/lib.rs:160), plus the crash-telemetry files the panic hook writes
grep -iE "error|panic|fail|segfault" ~/.local/share/mu.kasir.app/logs/kasirmu.$(date +%Y-%m-%d)-*

# Only when the log directory cannot be created does it fall back to STDOUT — and it says so
# on stderr first: "[kasirmu] app log dir unavailable (<error>); logging to stdout only"
./kasirmu-app > launch-stdout.txt 2> launch-stderr.txt
```

> **Why this matters more than it looks.** Redirecting `2>` was the right move for the pre-2026-09-29
> build, which called `try_init` and wrote to **stdout** — not stderr, so `2>` captured nothing even
> then. Following the old instruction on a current build produces an empty file and a reader who
> concludes the app logged nothing. The same error, in the same class, was corrected in
> `windows-launch-test.md` (wrong root: `%APPDATA%` instead of `%LOCALAPPDATA%`); a launch-test
> guide that sends you to the wrong place for evidence is worse than one that omits the section,
> because the empty file reads as a finding.

### Journalctl (if installed as systemd service)

If the app is launched via a systemd service, use `journalctl`:

```bash
# Recent logs from kasir.mu service
journalctl --user -u kasirmu-app --since "5 minutes ago" --no-pager
```

> Note: The `.deb` package from `cargo tauri build` does **not** install a
> systemd service automatically — it creates a `.desktop` launcher.
> The `journalctl` approach only applies if you manually configure a
> systemd service unit.

### Debug Build Logs

`RUST_LOG` is read at initialisation and parsed as an `EnvFilter`; an unset or unparseable value
falls back to `info` with a one-line warning rather than failing (`filter_for`,
`crates/kasirmu-logging/src/lib.rs:110`). It applies to the file sink too, so raising the level
changes what lands in `~/.local/share/mu.kasir.app/logs/`, not just what you see in a terminal.

```bash
# Debug build (trace!/debug! visible)
RUST_LOG=debug cargo tauri dev

# Release build — the filter goes to the file sink, so watch it rather than a redirect
RUST_LOG=debug ./kasirmu-app &
tail -f ~/.local/share/mu.kasir.app/logs/kasirmu.$(date +%Y-%m-%d)-*
```

### Crash Reports

If the app crashes:

```bash
# Check dmesg for segfault or OOM killer messages
dmesg | grep -iE "kasirmu-app|segfault|oom"

# Check systemd journal
journalctl -xe | grep -i "kasirmu-app"

# Check coredumpctl (if systemd-coredump is enabled)
coredumpctl list
coredumpctl info kasirmu-app  # Most recent crash
```

---

## Known Linux-Specific Issues

| Issue | Symptom | Workaround | Status |
|-------|---------|-----------|--------|
| WebKitGTK missing | `error while loading shared libraries: libwebkit2gtk-4.1.so.0` | Install `libwebkit2gtk-4.1-dev` | External |
| NVIDIA GPU rendering | White screen or graphical corruption on proprietary drivers | `export WEBKIT_DISABLE_COMPOSITING_MODE=1` before launch | Investigate |
| Wayland clipboard | Copy/paste not working in Wayland session | Set `GDK_BACKEND=x11` or wait for Tauri v2 Wayland fix | External |
| AppImage FUSE error | `FUSE: mount failed: Operation not permitted` | Extract AppImage: `./kasirmu.app-*.AppImage --appimage-extract && ./squashfs-root/AppRun` | External |
| GNOME shell integration | Dark theme not followed | Tauri uses its own theme — set manually in Settings | By Design |
| Snap confinement | Can't access files outside sandbox | Install via `.deb` instead of AppImage | External |
| **libssl version mismatch** | `error while loading shared libraries: libssl.so.3` | Install `libssl3` or symlink: `ln -s /usr/lib/x86_64-linux-gnu/libssl.so.1.1 /usr/lib/libssl.so.3` | External |
| Chinese/Japanese IME | Input method not working in WebKit | Set `GTK_IM_MODULE=fcitx` or `ibus` | Investigate |

---

## Verification Checklist

Use this checklist during every Linux launch test.

```
☐ Prerequisites: Rust, Node.js, WebKitGTK, GTK3, OpenSSL

☐ BUILD
   ☐ Frontend builds without errors (npm run build)
   ☐ Rust builds without errors (cargo build)
   ☐ Tauri bundle produces .deb and .AppImage
   ☐ Binary size < 80 MB

☐ PHASE 1 — Launch
   ☐ App launches within 5 seconds
   ☐ Window renders correctly (1280×800)
   ☐ No segfaults or assertion errors

☐ PHASE 2 — Login
   ☐ PIN entry works (numpad, keyboard)
   ☐ Wrong PIN rejected with message
   ☐ Account locks after 3 attempts
   ☐ Valid PIN navigates to workspace picker

☐ PHASE 3 — Workspace Picker
   ☐ Workspace cards display correctly
   ☐ Workspace selection transitions to POS
   ☐ Switch workspace works

☐ PHASE 4 — POS Screen
   ☐ Product grid loads (< 2 s)
   ☐ Search is responsive (< 300 ms)
   ☐ Category filters work
   ☐ Cart panel displays empty state

☐ PHASE 5 — Cart Operations
   ☐ Add item to cart
   ☐ Update quantity
   ☐ Remove item
   ☐ Total recalculates correctly

☐ PHASE 6 — Payment
   ☐ Payment modal opens
   ☐ Cash/card/mixed payment methods
   ☐ Change due calculated correctly
   ☐ Sale completes without error

☐ PHASE 7 — Receipt
   ☐ Receipt preview displays
   ☐ All receipt fields are correct
   ☐ Return to POS works

☐ PHASE 8 — Linux Edge Cases
   ☐ Wayland session renders correctly
   ☐ X11 session renders correctly
   ☐ HiDPI (200% scaling)
   ☐ Multi-monitor
   ☐ Suspend/resume
   ☐ Offline mode

☐ PERFORMANCE
   ☐ Cold start < 10 s
   ☐ Memory usage < 200 MB (idle)
   ☐ Memory usage < 350 MB (loaded)

☐ LOGS
   ☐ Log files captured
   ☐ No ERROR or FATAL entries
   ☐ Crash dumps saved (if crashed)
```

---

## Reporting Results

After completing the test, report:

```yaml
Date: YYYY-MM-DD
Tester: <name>
Build: release / debug
Version: 0.0.X
Distribution: Ubuntu 22.04 / Debian 12 / Fedora 40
Desktop: GNOME / KDE / XFCE / Sway
Display Server: Wayland / X11
Kernel: $(uname -r)
Hardware: CPU / RAM / GPU / Display resolution + scaling
Result: PASS / FAIL / PARTIAL

Failures:
  - Phase X, Step Y: <description>
  - Phase X, Step Y: <description>

Notes:
  - <any observations, flaky tests, or environmental quirks>
```

---

## Related

- [Windows Launch Test](./windows-launch-test.md) — Windows equivalent guide
- [Release Checklist](../../records/releases/checklist.md) — Pre-release verification
- [Tauri Config](https://github.com/kardelitaitu/kasirmu/blob/main/apps/desktop-tauri/tauri.conf.json) — Window size, CSP, bundle settings
- [VPS Migration Guide](../../operations/vps-migration.md) — Cloud server deployment
- [Docker Deployment Guide](../../operations/docker-deployment.md) — Full stack deployment
- [Runbook](../../operations/runbook.md) — Incident response procedures
- [QUICKSTART](../developer/QUICKSTART.md) — Project quick start

> last audited 09-12-26 by docs-auditor
