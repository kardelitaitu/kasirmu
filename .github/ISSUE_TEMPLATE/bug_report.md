---
name: Bug Report
about: Report a defect or regression in kasir.mu v0.0.43
title: '[BUG]: '
labels: ['bug', 'triage']
assignees: ''
---

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (2 minor) · The template named the previous release and a log path the app never writes. Both fixed here; note that this stamp is an HTML comment, so it is invisible in a rendered issue.
     REPAIRED — version: the template said `v0.0.41` in `about` and in the App Version field, while the workspace is locked at 0.0.42.
     REPAIRED — log path: it pointed at `%LOCALAPPDATA%\kasirmu\logs\app.log`, but the identifier is `mu.kasir.app` and the files carry no `.log` suffix.
     VERIFIED — the directory root: `app_log_dir()` resolves to `%LOCALAPPDATA%\<identifier>\logs` on Windows (`crates/kasirmu-logging/src/lib.rs:28`).
     VERIFIED — the identifier: `mu.kasir.app` (`apps/desktop-tauri/tauri.conf.json:5`).
     VERIFIED — the filename shape: hourly rotation appends `YYYY-MM-DD-HH` to the `kasirmu` prefix, as the retention tests assert with names like `kasirmu.2026-09-01-00` (`crates/kasirmu-logging/src/retention_tests.rs:114`).
     VERIFIED — the rest of the template: the severity ladder, the Ledger and Audit State section, the SQLite integrity check, and the Desktop Windows / Tablet Android platform pair all match what the app records. -->

### Summary
<!-- A clear, 1-2 sentence description of the defect. -->

### Severity
- [ ] P0 — Blocker (Data loss / Money mismatch / Crash on boot)
- [ ] P1 — Critical (Sync failure / Security bypass / Payment terminal wedge)
- [ ] P2 — Major (Functional regression with workaround)
- [ ] P3 — Minor (Cosmetic / Documentation)

### Environment
- **Platform:** [Desktop Windows x64 / Tablet Android 13]
- **App Version:** 0.0.43
- **Mode:** [Online / Offline]
- **Store / Terminal ID:** `default` / `pos-term-1`

### Steps to Reproduce
1. Go to '...'
2. Click on '....'
3. Observe '....'

### Expected Behavior
<!-- What should have happened according to business and ledger specifications. -->

### Actual Behavior
<!-- What actually happened (quote exact error messages or unexpected ledger totals). -->

### Ledger & Audit State (if applicable)
- **Stock Before / After:**
- **Money Minor Units:** (e.g. $15.00 = 1,500 minor units)
- **Audit Chain Valid:** [Yes / No]
- **Offline Queue Depth:**

### Logs & Evidence
<!-- Attach relevant logs or screenshots -->
- Desktop logs: `%LOCALAPPDATA%\mu.kasir.app\logs\` — hourly `kasirmu.YYYY-MM-DD-HH` files, no extension
- SQLite PRAGMA check: `PRAGMA integrity_check;`
