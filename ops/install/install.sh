#!/usr/bin/env bash
# ops/install/install.sh — kasir.mu bootstrap installer (Linux / macOS)
#
# Thin bootstrap mirroring ops/install/win/install.ps1:
#   1. Detect OS + CPU and resolve the platform manifest key from the
#      release's latest.json (stable) / beta.json (beta) — the SAME signed
#      manifest the in-app updater trusts.
#   2. Download the installer and SHA256SUMS.txt from the SAME release and
#      verify the SHA-256 checksum (fail-closed). When run from disk, the
#      script also verifies its OWN checksum (install.sh is a release asset).
#   3. Delegate to the native installer:
#        Linux  (default, per-user)   AppImage -> ~/.local/bin + .desktop
#        Linux  (--system)            .deb via dpkg (Debian/Ubuntu), else
#                                     AppImage -> /opt with a /usr/local/bin
#                                     symlink (rpm/other distros)
#        macOS  (always)              DMG -> /Applications
#
# Usage:
#   curl -fsSL https://github.com/kardelitaitu/kasirmu/releases/latest/download/install.sh | bash
#   ./install.sh
#   ./install.sh --channel beta
#   ./install.sh --version 0.0.28
#   ./install.sh --system
#   ./install.sh --dry-run
#   ./install.sh --no-launch
#   ./install.sh --repo owner/repo
#
# Security model: the installer binary is verified against SHA256SUMS.txt
# published on the same GitHub Release over HTTPS. When run from disk the
# script also verifies its own checksum; when piped via `curl | bash` the
# script has no file to verify, so that self-check is skipped — HTTPS plus
# the release checksum still cover the installer, and the script is short
# enough to audit. There is no GPG/Authenticode layer on the unix pipeline
# (the Windows installer checks Authenticode when present; unix releases
# carry only the SHA-256 guarantee).
#
# Exit codes: 0 success | 1 usage/generic | 2 unsupported OS/arch |
# 3 checksum mismatch | 4 download failure | 5 installer failure.
set -euo pipefail

CHANNEL="stable"
VERSION=""
SYSTEM=0
DRY_RUN=0
NO_LAUNCH=0
REPO="kardelitaitu/kasirmu"

die() { echo "ERROR: $1" >&2; exit "${2:-1}"; }

usage() {
    cat <<'EOF'
Usage: install.sh [options]

Options:
  -c, --channel stable|beta   Release channel (default: stable)
  -v, --version X.Y.Z         Pin a specific release (default: latest)
  -s, --system                Per-machine install (Linux: .deb or /opt;
                              requires elevation via sudo)
  -d, --dry-run               Download + verify everything, do not install
  -n, --no-launch             Do not launch kasir.mu after install
  -r, --repo owner/repo       Override the GitHub repository (forks)
  -h, --help                  Show this help
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        -c|--channel)
            [ $# -ge 2 ] || die "option $1 requires an argument"
            CHANNEL="$2"; shift 2 ;;
        --channel=*) CHANNEL="${1#*=}"; shift ;;
        -v|--version)
            [ $# -ge 2 ] || die "option $1 requires an argument"
            VERSION="$2"; shift 2 ;;
        --version=*) VERSION="${1#*=}"; shift ;;
        -s|--system) SYSTEM=1; shift ;;
        -d|--dry-run) DRY_RUN=1; shift ;;
        -n|--no-launch) NO_LAUNCH=1; shift ;;
        -r|--repo)
            [ $# -ge 2 ] || die "option $1 requires an argument"
            REPO="$2"; shift 2 ;;
        --repo=*) REPO="${1#*=}"; shift ;;
        -h|--help) usage; exit 0 ;;
        *) die "Unknown option: $1 (see --help)" ;;
    esac
done

case "$CHANNEL" in
    stable|beta) ;;
    *) die "Invalid channel: $CHANNEL (expected stable or beta)" ;;
esac

# ── OS / architecture detection ──────────────────────────────────────────
OS="$(uname -s)"
case "$OS" in
    Linux) ;;
    Darwin) ;;
    *) die "Unsupported OS: $OS (kasir.mu ships Linux and macOS builds)." 2 ;;
esac

ARCH="$(uname -m)"
case "$ARCH" in
    x86_64|amd64) ARCH_KEY="x86_64" ;;
    aarch64|arm64) ARCH_KEY="aarch64" ;;
    *) die "Unsupported CPU architecture: $ARCH (kasir.mu ships x86_64 and aarch64 builds)." 2 ;;
esac

if [ "$OS" = "Linux" ]; then
    PLATFORM_KEY="linux-$ARCH_KEY"
    KIND="appimage"
else
    PLATFORM_KEY="darwin-$ARCH_KEY"
    KIND="dmg"
fi
echo "==> Detected $OS $ARCH ($PLATFORM_KEY)"

# ── Resolve the release manifest ─────────────────────────────────────────
MANIFEST_FILE="latest.json"
[ "$CHANNEL" = "beta" ] && MANIFEST_FILE="beta.json"
VERSION="${VERSION#v}"
if [ -n "$VERSION" ]; then
    RELEASE_BASE="https://github.com/$REPO/releases/download/v$VERSION"
else
    RELEASE_BASE="https://github.com/$REPO/releases/latest/download"
fi
MANIFEST_URL="$RELEASE_BASE/$MANIFEST_FILE"
echo "==> Resolving release manifest: $MANIFEST_URL"

fetch() { # <url> <outfile>
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$2" "$1"
    else
        die "Neither curl nor wget is available — cannot download." 4
    fi
}

TMPDIR="$(mktemp -d "${TMPDIR:-/tmp}/kasirmu-install.XXXXXX")"
trap 'rm -rf "$TMPDIR"' EXIT

if ! fetch "$MANIFEST_URL" "$TMPDIR/manifest.json"; then
    die "Could not fetch the release manifest ($MANIFEST_URL)." 4
fi

# The manifest is generated by scripts/release/generate-latest-json.mjs — parse it
# with awk (no jq dependency). Platform entries are single-line objects:
#   "linux-x86_64": { "signature": "...", "url": "https://..." }
MANIFEST_VERSION="$(awk -F'"' '/"version"/{print $4; exit}' "$TMPDIR/manifest.json")"
ASSET_URL="$(awk -v k="\"$PLATFORM_KEY\"" 'index($0,k){found=1} found && /"url"/{gsub(/.*"url": "/,""); gsub(/".*/,""); print; exit}' "$TMPDIR/manifest.json")"

if [ -z "$ASSET_URL" ]; then
    die "Release $MANIFEST_VERSION has no $PLATFORM_KEY build yet — try the latest release or a newer version." 2
fi
if [ -n "$VERSION" ] && [ "$MANIFEST_VERSION" != "$VERSION" ]; then
    die "Version mismatch: requested $VERSION but $MANIFEST_FILE describes $MANIFEST_VERSION." 1
fi

ASSET_NAME="$(basename "$ASSET_URL")"
echo "    Latest: kasir.mu $MANIFEST_VERSION ($PLATFORM_KEY)"

# ── Checksums (SHA256SUMS.txt covers every release asset) ────────────────
echo "==> Fetching SHA256SUMS.txt"
if ! fetch "$RELEASE_BASE/SHA256SUMS.txt" "$TMPDIR/SHA256SUMS.txt"; then
    die "Could not fetch SHA256SUMS.txt." 4
fi

compute_hash() { # <file>
    local f="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$f" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$f" | awk '{print $1}'
    elif command -v openssl >/dev/null 2>&1; then
        openssl dgst -sha256 "$f" | awk '{print $NF}'
    else
        die "No SHA-256 tool available (sha256sum/shasum/openssl)." 4
    fi
}

sum_for() { # <filename> — looks up the checksum line for a release asset
    awk -v f="$1" '$2==f {print $1; exit}' "$TMPDIR/SHA256SUMS.txt"
}

# Self-verify when run from disk: install.sh is itself a release asset and
# appears in SHA256SUMS.txt. Skipped when piped (`curl ... | bash`).
if [ -f "$0" ] && [ "$(basename "$0")" = "install.sh" ]; then
    SELF_NAME="$(basename "$0")"
    SELF_EXPECTED="$(sum_for "$SELF_NAME")"
    if [ -n "$SELF_EXPECTED" ]; then
        SELF_HASH="$(compute_hash "$0")"
        if [ "$SELF_HASH" != "$SELF_EXPECTED" ]; then
            die "This copy of $SELF_NAME does not match the released checksum — refusing to continue. Re-download it from the release." 3
        fi
        echo "    Self checksum verified ($SELF_NAME)"
    else
        echo "    warning: SHA256SUMS.txt has no entry for $SELF_NAME — skipping self-verification."
    fi
else
    echo "    warning: running from a pipe — self-verification skipped. Download the script and run ./install.sh to verify it too."
fi

verify_asset() { # <url> <name> -> prints ONLY the verified file path on stdout
    # Progress goes to STDERR on purpose: every caller captures this function
    # with `X="$(verify_asset ...)"`, so anything printed to stdout becomes
    # part of the path. The old `echo` lines did exactly that, and the
    # installer then ran `install ... "$APPIMAGE"` with a multi-line value
    # ("==> Downloading ...\n    Checksum verified: ...\n/tmp/...") and
    # died with "No such file or directory" after the download had already
    # been verified. stderr is not captured, so it still shows on screen.
    local url="$1" name="$2"
    local path="$TMPDIR/$name"
    echo "==> Downloading $name" >&2
    if ! fetch "$url" "$path"; then
        die "Download failed: $url" 4
    fi
    local expected actual
    expected="$(sum_for "$name")"
    actual="$(compute_hash "$path")"
    if [ -z "$expected" ] || [ "$actual" != "$expected" ]; then
        die "Checksum mismatch for $name (expected $expected, got $actual) — aborting. Do not run the installer." 3
    fi
    echo "    Checksum verified: $name" >&2
    echo "$path"
}

# ── Delegate to the native installer ─────────────────────────────────────
if [ "$OS" = "Darwin" ]; then
    # The manifest's darwin-* entry names the in-app UPDATE payload
    # (*.app.tar.gz), not a DMG — hdiutil cannot mount a tarball. The real
    # installer is the *.dmg asset release.yml attaches alongside it and
    # lists in SHA256SUMS.txt (prefer the universal build when present).
    DMG_NAME="$(awk '$2 ~ /_universal\.dmg$/ {print $2; exit}' "$TMPDIR/SHA256SUMS.txt")"
    if [ -z "$DMG_NAME" ]; then
        DMG_NAME="$(awk '$2 ~ /\.dmg$/ {print $2; exit}' "$TMPDIR/SHA256SUMS.txt")"
    fi
    if [ -z "$DMG_NAME" ]; then
        die "Release $MANIFEST_VERSION has no macOS DMG in SHA256SUMS.txt — cannot install." 2
    fi
    DMG="$(verify_asset "$RELEASE_BASE/$DMG_NAME" "$DMG_NAME")"
    if [ "$DRY_RUN" = 1 ]; then
        echo "    Dry run: would mount $DMG_NAME and copy kasir.mu.app to /Applications."
        exit 0
    fi
    echo "==> Installing kasir.mu $MANIFEST_VERSION (DMG -> /Applications)"
    MOUNT="$TMPDIR/mnt"
    mkdir -p "$MOUNT"
    if ! hdiutil attach -nobrowse -readonly -mountpoint "$MOUNT" "$DMG" >/dev/null; then
        die "Failed to mount the DMG." 5
    fi
    # `find ... -print -quit` rather than `ls ... | head -1`: under the
    # implicit `set -o pipefail` here, a DMG carrying more than one .app makes
    # `ls` die with SIGPIPE (141) once head stops reading. -print -quit stops
    # find itself without a pipe, so the first bundle is always returned.
    APP="$(find "$MOUNT" -maxdepth 1 -name 'kasir.mu.app' -print -quit 2>/dev/null || true)"
    if [ -z "$APP" ]; then
        APP="$(find "$MOUNT" -maxdepth 1 -name '*.app' -print -quit 2>/dev/null || true)"
    fi
    if [ -z "$APP" ]; then
        hdiutil detach "$MOUNT" >/dev/null 2>&1 || true
        die "No .app bundle found inside the DMG." 5
    fi
    # curl downloads carry no quarantine attribute, so no Gatekeeper prompt.
    if ! ditto "$APP" "/Applications/$(basename "$APP")" 2>/dev/null; then
        SUDO=""
        [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1 && SUDO="sudo"
        $SUDO ditto "$APP" "/Applications/$(basename "$APP")" || { hdiutil detach "$MOUNT" >/dev/null 2>&1 || true; die "Failed to copy the app to /Applications." 5; }
    fi
    hdiutil detach "$MOUNT" >/dev/null 2>&1 || true
    echo "    Installed to /Applications/$(basename "$APP")"
    if [ "$NO_LAUNCH" != 1 ]; then
        open "/Applications/$(basename "$APP")" || true
        echo "    Launching kasir.mu."
    fi
else
    if [ "$SYSTEM" = 1 ]; then
        # Per-machine: prefer the .deb (Debian/Ubuntu), else AppImage -> /opt.
        DEB_ARCH="amd64"
        [ "$ARCH_KEY" = "aarch64" ] && DEB_ARCH="arm64"
        DEB_NAME="$(awk -v a="_${DEB_ARCH}.deb" 'index($2, a) > 0 && $2 ~ /\.deb$/ {print $2; exit}' "$TMPDIR/SHA256SUMS.txt")"
        SUDO=""
        [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1 && SUDO="sudo"
        if [ -n "$DEB_NAME" ] && command -v dpkg >/dev/null 2>&1; then
            DEB="$(verify_asset "$RELEASE_BASE/$DEB_NAME" "$DEB_NAME")"
            if [ "$DRY_RUN" = 1 ]; then
                echo "    Dry run: would run '$SUDO dpkg -i $DEB_NAME' (per-machine, /opt via the .deb)."
                exit 0
            fi
            echo "==> Installing kasir.mu $MANIFEST_VERSION (.deb, per-machine)"
            if ! $SUDO dpkg -i "$DEB"; then
                # dpkg leaves the package unpacked but unconfigured when a
                # dependency is missing; apt-get can finish it. If apt-get
                # cannot either, the install failed and must say so — the old
                # `|| true` let the script continue and claim success.
                if ! $SUDO apt-get install -f -y >/dev/null 2>&1; then
                    die "dpkg -i and apt-get install -f both failed for $DEB_NAME — install failed." 5
                fi
            fi
            # tauri-bundler writes the Debian package name through
            # heck::AsKebabCase(productName), so the productName "kasir.mu"
            # becomes the package "kasir-mu" (not "kasir.mu"). Read the name
            # the downloaded .deb actually declares instead of guessing it;
            # checking the wrong name made every .deb install die at exit 5
            # after dpkg had already installed successfully.
            DEB_PACKAGE="kasir-mu"
            if command -v dpkg-deb >/dev/null 2>&1; then
                DEB_PACKAGE="$(dpkg-deb -f "$DEB" Package 2>/dev/null || true)"
                [ -n "$DEB_PACKAGE" ] || DEB_PACKAGE="kasir-mu"
            fi
            # `dpkg -s` exits 0 for ANY known package state, including
            # `half-configured` and `unpacked` — a dpkg -i that registered the
            # package and then failed its postinst still read as a success.
            # Require the exact installed status instead.
            DEB_STATUS="$(dpkg -s "$DEB_PACKAGE" 2>/dev/null | awk -F': ' '/^Status:/{print $2; exit}')" || true
            if [ "$DEB_STATUS" != "install ok installed" ]; then
                die "dpkg reports status '${DEB_STATUS:-not installed}' for $DEB_PACKAGE (expected 'install ok installed') — install failed." 5
            fi
            echo "    Installed via dpkg ($DEB_PACKAGE)."
            if [ "$NO_LAUNCH" != 1 ]; then
                # tauri-bundler installs every packaged binary under usr/bin,
                # so the desktop binary is /usr/bin/kasirmu-app. Ask dpkg
                # where it actually landed rather than guessing the path.
                APP_BIN="$(dpkg -L "$DEB_PACKAGE" 2>/dev/null | awk '/\/kasirmu-app$/ {print}')" || true
                [ -n "$APP_BIN" ] || APP_BIN="/usr/bin/kasirmu-app"
                nohup "$APP_BIN" >/dev/null 2>&1 &
                echo "    Launching kasir.mu."
            fi
        else
            APPIMAGE="$(verify_asset "$ASSET_URL" "$ASSET_NAME")"
            if [ "$DRY_RUN" = 1 ]; then
                echo "    Dry run: would install $ASSET_NAME to /opt/kasir.mu and symlink /usr/local/bin/kasir.mu."
                exit 0
            fi
            echo "==> Installing kasir.mu $MANIFEST_VERSION (AppImage -> /opt)"
            $SUDO mkdir -p /opt/kasir.mu
            $SUDO install -m755 "$APPIMAGE" /opt/kasir.mu/kasir.mu.AppImage
            $SUDO ln -sf /opt/kasir.mu/kasir.mu.AppImage /usr/local/bin/kasir.mu
            # Write the launcher into TMPDIR first and install it with an
            # explicit mode: the old root-redirection heredoc left the
            # .desktop non-executable (the per-user branch chmod +x's it) and
            # without StartupWMClass, so the desktop shell could not match the
            # running window to its launcher. install -m755 fixes both.
            DESKTOP_FILE="$TMPDIR/kasir.mu.desktop"
            cat > "$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Name=kasir.mu
Comment=kasir.mu point-of-sale
Exec=/opt/kasir.mu/kasir.mu.AppImage
Terminal=false
Categories=Office;Finance;
StartupWMClass=kasir.mu
EOF
            $SUDO install -m755 "$DESKTOP_FILE" /usr/share/applications/kasir.mu.desktop
            echo "    Installed to /opt/kasir.mu (launcher: kasir.mu)."
            if [ "$NO_LAUNCH" != 1 ]; then
                nohup /opt/kasir.mu/kasir.mu.AppImage >/dev/null 2>&1 &
                echo "    Launching kasir.mu."
            fi
        fi
    else
        # Per-user AppImage -> ~/.local/bin + .desktop entry, no elevation.
        APPIMAGE="$(verify_asset "$ASSET_URL" "$ASSET_NAME")"
        if [ "$DRY_RUN" = 1 ]; then
            echo "    Dry run: would install $ASSET_NAME to $HOME/.local/bin/kasir.mu.AppImage + .desktop entry."
            exit 0
        fi
        echo "==> Installing kasir.mu $MANIFEST_VERSION (AppImage, per-user)"
        mkdir -p "$HOME/.local/bin"
        install -m755 "$APPIMAGE" "$HOME/.local/bin/kasir.mu.AppImage"
        mkdir -p "$HOME/.local/share/applications"
        cat > "$HOME/.local/share/applications/kasir.mu.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=kasir.mu
Comment=kasir.mu point-of-sale
Exec=$HOME/.local/bin/kasir.mu.AppImage
Terminal=false
Categories=Office;Finance;
StartupWMClass=kasir.mu
EOF
        chmod +x "$HOME/.local/share/applications/kasir.mu.desktop"
        echo "    Installed to $HOME/.local/bin/kasir.mu.AppImage (launcher menu: kasir.mu)."
        if [ "$NO_LAUNCH" != 1 ]; then
            nohup "$HOME/.local/bin/kasir.mu.AppImage" >/dev/null 2>&1 &
            echo "    Launching kasir.mu."
        fi
    fi
fi

echo "    Done. kasir.mu $MANIFEST_VERSION installed."
exit 0
