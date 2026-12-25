# kasir.mu Windows install scripts

<!-- Audit stamp: 2026-12-19 · updater lane · uninstall.ps1 -Purge now still runs when the registry has no kasir.mu uninstall entry: the two early exits (no entry found, no actionable command) are skipped under -Purge, the purge loop counts its removals (`$purgedAny`), and the script exits 0 when it purged leftovers, 2 on a refused deletion, and 1 only when -Purge found nothing to remove at all. Previously the lookup exited 1 before the purge, so a machine with only leftover app data could not be cleaned. Tests: `scripts/__tests__/install-ps1.test.mjs` 'exits 0 and purges leftovers when -Purge finds no uninstall entry' and 'exits 1 when -Purge finds neither an uninstall entry nor app data'. -->
<!-- Audit stamp: 2026-12-19 · updater lane · uninstall.ps1 -Purge now reports a refused deletion and exits 2 instead of hiding it under -ErrorAction SilentlyContinue and printing 'Local app data purged.' with the database still on disk: the purge loop is at `ops/install/win/uninstall.ps1:152`, the failure record at `ops/install/win/uninstall.ps1:165`, and the exit-2 gate at `ops/install/win/uninstall.ps1:171`. The loop still purges the remaining roots first. `scripts/__tests__/install-ps1.test.mjs` covers the refusal end to end. -->
<!-- Audit stamp: 2026-12-19 · updater lane · install.ps1 -System accepted only msiexec exit 0, so a successful per-machine install that MSI reported as reboot-required (3010 ERROR_SUCCESS_REBOOT_REQUIRED, or 1641) printed 'msiexec failed' and exited 5, skipping the launch; the guard at install.ps1:229 now accepts 0/3010/1641 and warns 'requested a reboot'. uninstall.ps1:127 gained 1641 alongside 0/3010. Tests: scripts/__tests__/install-ps1.test.mjs 'treats msiexec exit 3010 ... as successful' and 'accepts msiexec 3010 and 1641 ... uninstalls'; its msiEntry exitMatch was 'msiexec' (a -like pattern that never matched 'MsiExec.exe', so every msiexec exitCode in that harness was silently 0) now 'msiexec*', mutation-verified. Re-measured anchors: work dir install.ps1:156; self-check :171-186; -System MSI lookup :211-215; launch guard :237; Program Files path :242; Authenticode advisory :250-255. Not re-measured: an actual install run. -->
<!-- Audit stamp: 2026-12-19 · updater lane · install.ps1 -System now launches the MSI-installed app unless `-NoLaunch` is passed, mirroring the per-user branch: the guard is at `ops/install/win/install.ps1:227`, the Program Files path is resolved at `ops/install/win/install.ps1:232`, and Tauri's MSI layout is `<INSTALLDIR>\kasirmu-app.exe` with INSTALLDIR under ProgramFiles64Folder (main.wxs), verified in `scripts/__tests__/install-ps1.test.mjs`. Line anchors moved by +11 after line 225: work dir :156; self-check :170-186; -System MSI lookup :211-215; Authenticode advisory :240-245. -->
<!-- Audit stamp: 2026-12-19 · updater lane · status: ACCURATE AFTER REPAIR (1 major) · Repaired 2026-12-19: install.ps1 wrapped manifest fetch AND validation in one try/catch labelled 'Could not fetch the release manifest', so a manifest that downloaded fine but was missing 'platforms' (or 'version', or a platform 'url') threw under Set-StrictMode and exited 4 with a network-error message pointing the operator at their connection. Now only Invoke-RestMethod is in the fetch try/catch (install.ps1:98-102); validation reads every key through PSObject.Properties and exits 4 with 'Invalid release manifest (...): missing a ...' instead, tested in scripts/__tests__/install-ps1.test.mjs 'manifest validation vs fetch' (4 tests; the harness now forwards $LASTEXITCODE so an exit code is not masked as 0). Re-measured at HEAD: work dir created after validation install.ps1:155; self-check :170-185; manifest platform guard :125-128; -System MSI sha lookup :210-222; Authenticode advisory :230-233; release.yml script copies :812/:815, required loops :827/:892; tauri.conf.json nsis.installMode currentUser :53. Not re-measured: an install run (no release is published). -->
<!-- Audit stamp: 2026-12-18 · updater lane · status: ACCURATE AFTER REPAIR (2 major) · version lock: 0.0.42 · Repaired 2026-12-18: (1) MAJOR — install.ps1 put every run in the fixed shared work dir $env:TEMP\kasirmu-install, so two concurrent/repeated runs wrote the same SHA256SUMS.txt and installer path and either could delete the other's verified download in its finally block; the dir is now unique per run (install.ps1:104, tested in scripts/__tests__/install-ps1.test.mjs 'work directory isolation'). (2) MAJOR — uninstall.ps1 selected only the FIRST kasir.mu registry entry, so a machine with both a per-user NSIS install (HKCU) and a per-machine MSI install (HKLM) had only one uninstalled and left the other behind; it now runs every distinct uninstall command once (deduped by command), continues past a failed one and exits 2 if any failed (uninstall.ps1:59-137, three tests in install-ps1.test.mjs). Re-measured at HEAD: registry roots uninstall.ps1:39-43; DisplayName match :51; -Purge block :141-157; self-check install.ps1:146-162; Authenticode advisory :204-209; manifest platform guard :116-128; -System MSI sha lookup :186-199; release.yml script copies :812/:815, required loops :827/:892; tauri.conf.json nsis.installMode currentUser :53. Not re-measured: an install run (no release is published; origin tags are v0.0.5 and v0.0.42, gh release list is empty). The stamps below are kept verbatim as historical evidence. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Re-audit of the Windows installer guide; the 2026-08-31 stamp is merged at the bottom as original evidence. EVERY SUBSTANTIVE CLAIM RE-VERIFIED AT HEAD, and this is an unusually clean page: the flag table matches install.ps1's param block item-for-item (-Channel with ValidateSet stable|beta, -Version, -System, -DryRun, -NoLaunch, -Repo defaulting to kardelitaitu/kasirmu); the security model matches the script's own four documented steps (latest.json/beta.json manifest, SHA256SUMS.txt verified fail-closed, Authenticode reported-and-advisory, NSIS /S and msiexec /i … /qn /norestart); the deliberate "unsigned is a warning, not a hard fail" stance is the script's own comment at install.ps1:188-193; the self-checksum design matches the docstring's pipe caveat, because $PSCommandPath is empty when the script is piped through `irm … | iex` and the self-check is then skipped (install.ps1:130-145); -Purge exists and removes exactly the three paths the page names (%APPDATA%\mu.kasir.app, %LOCALAPPDATA%\mu.kasir.app, %LOCALAPPDATA%\Programs\kasir.mu) after a registry search spanning HKCU, HKLM and WOW6432Node (uninstall.ps1:38-40, :95-99); and the per-user default is real — apps/desktop-tauri/tauri.conf.json sets nsis.installMode = "currentUser". · MINOR, REPAIRED: the stamp's own citation placed installMode at tauri.conf.json:47; it sits at :52 today. The file grew under later CSP and Windows-signing changes, so this is ordinary line drift in a coordinate rather than a false claim — corrected, with the reason recorded rather than silently swapped. · VERIFIED AND LEFT ALONE: the release pipeline attaches all four scripts as assets and covers them with SHA256SUMS.txt (.github/workflows/release.yml:444-448, with a required-asset loop at :459 naming latest.json, beta.json, SHA256SUMS.txt and all four scripts); the matrix builds exe+msi on Windows (release.yml:122), so the -System MSI path is not aspirational; and "AMD64 → windows-x86_64, ARM64 → windows-aarch64" matches the script's own switch, with its honest caveat that only x64 ships today. · NOT re-measured: an actual install or uninstall run — no release has been published from this pipeline (the repo's only tag is v0.0.5), which the page's own go-live note already states. · Superseded 2026-08-31 body preserved verbatim below as plain quoted text, its delimiters stripped so it cannot nest:
Audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (0 findings) · verified against HEAD: install.ps1 supports all documented flags (-Channel/-Version/-System/-DryRun/-NoLaunch/-Repo, default kardelitaitu/kasirmu); uninstall.ps1 -Purge exists; NSIS installMode=currentUser (tauri.conf.json:47); ../install.sh + ../uninstall.sh exist -->

One-line install and uninstall for Windows, backed by the project's existing
release pipeline. Both scripts are attached to every GitHub Release as
immutable, versioned assets — so `releases/latest/download/install.ps1`
always matches the release it is about to install, and both are covered by
the release's `SHA256SUMS.txt`.

## Install

```powershell
irm https://github.com/kardelitaitu/kasirmu/releases/latest/download/install.ps1 | iex
```

Or download the script and run it (recommended — the script then verifies
its **own** checksum too):

```powershell
./install.ps1
```

Options:

| Flag            | Meaning                                                        |
| --------------- | -------------------------------------------------------------- |
| `-Channel beta` | Read the `beta.json` endpoint instead of `latest.json` (same bytes today — a fallback URL, not a preview channel) |
| `-Version x.y.z`| Pin a specific release (e.g. `-Version 0.0.28`)                |
| `-System`       | Per-machine install to Program Files via the MSI (UAC prompt; resolves the MSI from `SHA256SUMS.txt`, so it still works when `latest.json` has no entry for this platform) |
| `-DryRun`       | Download + verify everything, but do not run the installer     |
| `-NoLaunch`     | Do not launch kasir.mu after a successful install (both per-user NSIS and -System MSI launch otherwise) |
| `-Repo owner/repo` | Override the GitHub repository (forks)                     |

> **Go-live note:** the `releases/latest/download/…` URLs (and the in-app
> updater's own `latest.json` endpoint) resolve only after **at least one
> release has been published** on the repo. The pipeline publishes on `v*`
> tags; until the first release ships, these URLs 404.

The default install is **per-user, no elevation**: the Tauri NSIS installer
is compiled with `installMode=currentUser`, so it installs to
`%LOCALAPPDATA%\kasir.mu` (executable `kasirmu-app.exe`), creates the Start Menu shortcut and the
HKCU uninstall registry entry, and never shows a UAC prompt. Running the
script again over an existing install upgrades in place.

## Uninstall

```powershell
irm https://github.com/kardelitaitu/kasirmu/releases/latest/download/uninstall.ps1 | iex
# or
./uninstall.ps1            # keep local data
./uninstall.ps1 -Purge     # also delete local app data (databases, settings)
```

The script locates every kasir.mu uninstall entry the installers wrote to the
registry (HKCU for per-user, HKLM for per-machine), stops a running kasirmu-app
(the Cargo binary name), and runs each distinct uninstaller silently — so a
machine carrying both a per-user NSIS install and a per-machine MSI install
removes both, and the same product seen under two registry views runs once.
`-Purge` additionally removes
`%APPDATA%\mu.kasir.app` / `%LOCALAPPDATA%\mu.kasir.app` and the install
directory (`%LOCALAPPDATA%\kasir.mu`) — it cannot be undone. With `-Purge`
it also runs when the registry has no uninstall entry (a machine with only
leftover app data), exits 0 when it purged something, 1 only when nothing at
all was found, and 2 when a deletion is refused.

## How it works (security model)

1. **Resolve** — the script reads `latest.json` (or `beta.json`) from the
   release, the *same signed manifest the in-app updater trusts*. No GitHub
   API calls, no rate limits.
2. **Verify** — the installer and the script itself (when run from disk)
   are checked against `SHA256SUMS.txt` published on the same release over
   HTTPS. A checksum mismatch aborts before anything is executed.
3. **Sign** — the installer's Authenticode signature is reported when
   present. A pilot/release tag is required to be signed (G7.2 gate), so an unsigned
   installer from a tagged release is a defect to report, not an expected state;
   the script still only warns (the checksum is its integrity guarantee), which
   is why the warning must not be waved through.
4. **Run** — the NSIS installer executes silently (`/S`); `-System` uses
   `msiexec /i … /qn` for the per-machine MSI.

The scripts are deliberately thin: install/uninstall/shortcut/update wiring <!-- dead-ref: ok: prose listing four verbs, not four paths -->
all lives in the Tauri NSIS/MSI installers, keeping the `| iex` attack
surface small and auditable.

## Architecture support

`AMD64` → `windows-x86_64`, `ARM64` → `windows-aarch64` (manifest keys).
The release currently builds the x64 installer; an arm64 build appears in
the manifest automatically when the matrix ships one, and the script picks
it up with no changes.

## Roadmap

Linux and macOS counterparts are shipped in [`../install.sh`](../install.sh)
and [`../uninstall.sh`](../uninstall.sh) — same pattern: resolve the
platform manifest key, verify against `SHA256SUMS.txt`, and delegate to the
native installer (AppImage/deb on Linux, DMG on macOS).

> last audited 19-12-26 by docs-auditor
