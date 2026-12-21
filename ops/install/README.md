# kasir.mu install scripts

<!-- dead-ref-prefix-ok: install/uninstall · this is the English phrase "One-line install/uninstall", not a path; `install/` is a top-level prefix so the checker extracts it. Suppressed at the page head, where check-dead-refs.py reads the opt-out (first 40 lines). Every other reference on this page is still checked. -->

<!-- Audit stamp: 2026-12-21 · updater lane · uninstall.sh now reads EVERY argument instead of only $1: an unknown option anywhere on the line (`uninstall.sh --purge --bogus` or `--bogus --purge`) is rejected with exit 1 BEFORE anything is removed, where a trailing unknown flag used to be ignored (and purged app data). The parse is a `while [ "$#" -gt 0 ]` loop at `ops/install/uninstall.sh:28-39`; `scripts/__tests__/install-sh.test.mjs` covers both orders and asserts the cache survives a rejected option. -->
<!-- Audit stamp: 2026-12-19 · updater lane · install.sh --system now launches the installed app (and honours `--no-launch`) on both system branches, each guarded by `NO_LAUNCH` at `ops/install/install.sh:319` and `ops/install/install.sh:356`. The .deb branch resolves the packaged binary through `dpkg -L` (falling back to /usr/bin/kasirmu-app) at `ops/install/install.sh:323`; the /opt branch launches /opt/kasir.mu/kasir.mu.AppImage. Line anchors moved: --system :276-360, .deb :283-327, /opt AppImage :328-360, per-user :361-389. `scripts/__tests__/install-sh.test.mjs` covers launch, --no-launch, and the dpkg -L fallback. -->
<!-- Audit stamp: 2026-12-19 · updater lane · uninstall.sh --purge now counts a successful data purge as a removal: on Linux and macOS a machine where only app data/cache remained used to delete the database and then exit 1 "kasir.mu is not installed (nothing to remove)"; the purge loops set `found=1` at `ops/install/uninstall.sh:106` / `ops/install/uninstall.sh:188` and the plist removal at :117 does too, so the exit-1 "not installed" path is reached only when nothing was touched. Tests in `scripts/__tests__/install-sh.test.mjs` cover leftover-only purge (exit 0), leftover data without --purge (exit 1), and nothing at all (exit 1). Re-measured anchors after the edit: refused per-user rm `ops/install/uninstall.sh:135`; refused purge :109 / :120 / :191; /Applications :96, /opt :161; exit-2 gate :198; `remove_system_file` :54 (loop :169); `remove_app_dir` :71. -->
<!-- Audit stamp: 2026-12-19 · updater lane · uninstall.sh reports a refused per-user and --purge deletion instead of aborting at exit 1 under `set -e`: `USER_FAILED` is set for a refused per-user rm, a refused purge, a refused /Applications or /opt app tree, and the exit-2 gate includes it. `scripts/__tests__/install-sh.test.mjs` covers every refusal path. -->
<!-- Audit stamp: 2026-12-19 · updater lane · install.sh --system AppImage branch now writes the /usr/share/applications/kasir.mu.desktop launcher with explicit mode 755 and StartupWMClass (was a non-executable root-redirection heredoc without the WM class); scripts/__tests__/install-sh.test.mjs covers the /opt fallback. Line anchors moved by +19 after line 325: --system :276-347, /opt AppImage :320-347, per-user :349-376. -->
<!-- Audit stamp: 2026-12-18 · updater lane · install.sh now requires dpkg status 'install ok installed' and fails exit 5 when apt-get install -f cannot repair a failed dpkg -i; tests in scripts/__tests__/install-sh.test.mjs pin both. -->
<!-- Audit stamp: 2026-12-18 · updater lane · status: ACCURATE AFTER REPAIR (0 new findings; re-measured after uninstall.sh / install.sh fixes) · version lock: 0.0.42 · Re-measured at HEAD: install.sh self-verify :185-201, delegation macOS DMG :228-274, --system :276-347, per-user :349-376; install.ps1 self-verify :146-162; release.yml copies the four scripts at :812 and :815, requires them in the inventory at :827 and again on the published release at :892; matrix bundle_ext "AppImage deb" :127, "exe msi" :140, "dmg" :165; tauri.conf.json nsis.installMode=currentUser :53. install.sh now resolves the DMG's bundle with `find ... -print -quit` (preferring kasir.mu.app) so a DMG carrying a second .app no longer dies with SIGPIPE from `ls | head`; uninstall.sh removes BOTH package names (kasir-mu and legacy kasir.mu) instead of breaking on the first. The go-live note stands: tags v0.0.5 and v0.0.42 exist, gh release list is empty (no release published), so releases/latest/download URLs still 404. Not re-measured: an end-to-end install on any platform. -->
<!-- Audit stamp: 2026-12-17 · updater lane · status: ACCURATE AFTER REPAIR (1 major, 1 minor) · version lock: 0.0.42 · Repaired 2026-12-17: (1) MAJOR — the section below said all four release scripts verify their OWN checksum when run from disk; only the two installers do (install.sh:185-201, install.ps1:130-146). uninstall.sh and uninstall.ps1 carry no self-verification (their checksum is listed in SHA256SUMS.txt like every asset, but nothing in them reads it). (2) MINOR — "Both installers default to a per-user, no-elevation install ... /Applications on macOS": macOS has no per-user mode; install.sh copies the DMG's .app to /Applications and falls back to sudo ditto only when the first copy is refused (install.sh:257-261). · Re-measured at HEAD: release.yml copies the four scripts into release-assets/ at :812 and :815 (not :444-448), requires them in the inventory at :827 and again on the published release at :892 (not :459); matrix bundle_ext is "AppImage deb" at :127, "exe msi" at :140, "dmg" at :165 (not :114/:122/:130); install.sh delegation is macOS DMG :228-267, --system :269-321, per-user AppImage :323-349 (not :239-247/:252-291/:301-315); tauri.conf.json nsis.installMode=currentUser is at :53 (not :47). The go-live note stands: origin tags are v0.0.5 and v0.0.42, gh release list is empty (no release published), so releases/latest/download URLs still 404. Not re-measured: an end-to-end install on any platform. The 2026-10-11 stamp below is kept verbatim as historical evidence (superseded by this pass). -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit of the cross-platform installer index; the 2026-08-31 stamp is merged below as original evidence. 0 FINDINGS because every claim on this page is a claim about a script that still says exactly what the page says it says. The four-script table matches the tree (win/install.ps1, win/uninstall.ps1, install.sh, uninstall.sh all present), and the release pipeline attaches all four as assets and covers them with SHA256SUMS.txt (.github/workflows/release.yml:444-448, plus a required-asset loop at :459 that fails the release if any of the four, latest.json, beta.json or SHA256SUMS.txt is missing) — so the headline "every script is attached to each GitHub Release as an immutable, versioned asset" is enforced by CI, not merely intended. · THE DELEGATION SECTION MATCHES install.sh STEP FOR STEP: per-user AppImage to ~/.local/bin with a .desktop entry (install.sh:301-315), per-machine --system preferring the .deb through dpkg and otherwise installing the AppImage to /opt with a /usr/local/bin symlink (install.sh:252-291), macOS DMG to /Applications (install.sh:239-247), and an architecture mapping whose every key the page lists is a key the scripts derive (x86_64/amd64 → linux-x86_64, aarch64/arm64 → linux-aarch64, darwin-* on macOS, windows-x86_64 and windows-aarch64 on Windows). Delegate-not-reimplement is true in both directions: install.sh runs dpkg -i and copies the AppImage rather than unpacking it, and install.ps1 runs the NSIS /S or msiexec /i … /qn. The matrix confirms the formats the page implies: bundle_ext is "AppImage deb" on Linux, "exe msi" on Windows and "dmg" on macOS (release.yml:114, :122, :130). · VERIFIED AND LEFT ALONE: the go-live note, that the releases/latest/download URLs 404 until a first release is published, remains accurate — and it is the honest framing for a page whose behaviour cannot be exercised here, since the repo's only tag is v0.0.5. The %LOCALAPPDATA%\Programs\kasir.mu default is backed by tauri.conf.json's nsis.installMode = "currentUser". The `install/` dead-ref pragma at the head is still correct: it suppresses the English phrase "One-line install/uninstall", and no real path reference on the page is mismatched. · NOT re-measured: an end-to-end install on any of the three platforms — there is no published release to install, which the page's go-live note states. · Superseded 2026-08-31 body preserved verbatim below as plain quoted text, its delimiters stripped so it cannot nest:
Audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (0 findings) · verified against HEAD: all 4 referenced scripts exist (win/install.ps1, win/uninstall.ps1, install.sh, uninstall.sh); repo URL kardelitaitu/kasirmu matches git remote and install.ps1's default $Repo -->

One-line install/uninstall for all three desktop platforms, backed by the
project's release pipeline. Every script is attached to each GitHub Release
as an immutable, versioned asset, and all four are covered by the release's
`SHA256SUMS.txt` — the two install scripts verify their **own** checksum when
run from disk, and the installer each downloads is verified the same way.
The two uninstall scripts are covered by `SHA256SUMS.txt` like every asset,
but they do not read it themselves.

| Platform | Install | Uninstall |
| -------- | ------- | --------- |
| Windows  | [`win/install.ps1`](win/install.ps1) | [`win/uninstall.ps1`](win/uninstall.ps1) |
| Linux / macOS | [`install.sh`](install.sh) | [`uninstall.sh`](uninstall.sh) |

## One-liners

```powershell
# Windows (PowerShell)
irm https://github.com/kardelitaitu/kasirmu/releases/latest/download/install.ps1 | iex
```

```bash
# Linux / macOS
curl -fsSL https://github.com/kardelitaitu/kasirmu/releases/latest/download/install.sh | bash
```

The Windows and Linux installers default to a **per-user, no-elevation**
install: `%LOCALAPPDATA%\kasir.mu` on Windows (NSIS `currentUser`),
`~/.local/bin` + launcher entry on Linux (AppImage). macOS has no per-user
mode: `install.sh` copies the DMG's `.app` to `/Applications` and falls back
to `sudo ditto` only when the first copy is refused. `--system` / `-System`
opts into a per-machine install where the platform supports it (`.deb`/`/opt`
on Linux, MSI on Windows).

## How it works (all platforms)

1. **Resolve** — read `latest.json` / `beta.json` from the release (the
   same signed manifest the in-app updater trusts); no GitHub API, no rate
   limits. The manifest's `darwin-*` entry names the in-app update payload
   (`*.app.tar.gz`), so on macOS the installer picks the release `*.dmg`
   from `SHA256SUMS.txt` instead.
2. **Verify** — the installer is SHA-256 checked against `SHA256SUMS.txt`
   from the same release over HTTPS, and the install script checks its own
   copy too when run from disk. Mismatch aborts before anything executes.
3. **Delegate** — native installer runs silently (`/S` NSIS, `msiexec /qn`,
   AppImage install, `dpkg -i`, DMG → `/Applications`). No re-implemented
   installer logic. On Linux the `.deb` registers under the package name
   tauri-bundler derives from `productName` via kebab-case — `kasir-mu`, not
   `kasir.mu` — so `install.sh --system` queries the name the downloaded
   `.deb` actually declares (`dpkg-deb -f … Package`) and `uninstall.sh`
   removes `kasir-mu`, keeping `kasir.mu` as a legacy alias. A `.deb`
   install counts as successful only when the package reaches
   `install ok installed`: a `half-configured` row or a failed
   `apt-get install -f` repair exits 5 instead of claiming success. On a
   non-Debian distro `--system` falls back to the AppImage: it installs to
   `/opt/kasir.mu` with a `/usr/local/bin/kasir.mu` symlink and an
   executable `/usr/share/applications/kasir.mu.desktop` launcher (with
   `StartupWMClass`, like the per-user launcher). The uninstaller removes the
   system symlink and launcher too and now reports a refused deletion
   (a declined `sudo`, a read-only `/usr`) with exit 2 instead of
   swallowing it and still claiming success. With `--purge`, removing
   leftover app data (cache, config, databases) when no app binary remains
   counts as a successful uninstall and exits 0; with nothing at all to
   remove the script still exits 1. Every branch — macOS
   `open`, per-user AppImage, and both `--system` installs (the `.deb`
   binary under `/usr/bin/kasirmu-app`, or the `/opt` AppImage) —
   launches kasir.mu after installing unless `--no-launch` is passed.

The `--channel beta` / `-Channel beta` flag reads `beta.json` instead of
`latest.json`. `release.yml` copies `latest.json` to `beta.json`, so the two
serve the same bytes today: `beta.json` is the in-app updater's first endpoint
and a fallback URL, not a preview channel with its own builds.

Architecture mapping: `x86_64`/`AMD64` → `linux-x86_64` /
`windows-x86_64`, `arm64`/`aarch64` → `windows-aarch64` / `linux-aarch64` /
`darwin-aarch64`. Builds that aren't published yet fail with a clear
message instead of downloading the wrong artifact.

> **Go-live note:** the `releases/latest/download/…` URLs (and the in-app
> updater's own `latest.json` endpoint) resolve only after **at least one
> release has been published**. The pipeline publishes on `v*` tags; until
> then these URLs 404.

> last audited 21-12-26 by docs-auditor
