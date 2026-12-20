#!/usr/bin/env bash
# ops/install/uninstall.sh — kasir.mu uninstaller (Linux / macOS)
#
# Mirrors ops/install/win/uninstall.ps1: removes the footprints the installers
# create, rather than guessing install paths:
#
#   Linux  per-user  ~/.local/bin/kasir.mu.AppImage + ~/.local/share/applications/kasir.mu.desktop
#   Linux  system    dpkg -r kasir-mu (Debian/Ubuntu; legacy kasir.mu too), else /opt/kasir.mu +
#                    /usr/local/bin/kasir.mu + /usr/share/applications/kasir.mu.desktop
#   macOS            /Applications/kasir.mu.app
#
# Local app data (databases, settings) is preserved unless --purge is given.
#
# Usage:
#   curl -fsSL https://github.com/kardelitaitu/kasirmu/releases/latest/download/uninstall.sh | bash
#   ./uninstall.sh
#   ./uninstall.sh --purge
#
# Exit codes: 0 success | 1 nothing found | 2 uninstall failed.
set -euo pipefail

PURGE=0
# Read EVERY argument, not just the first. The single-argument `case "${1:-}"`
# silently ignored a second flag: `uninstall.sh --purge --bogus` purged app data
# and exited 0, and `uninstall.sh --bogus --purge` exited 1 without ever
# reporting that --bogus was rejected. An unknown option is now rejected wherever
# it appears, before anything is removed.
while [ "$#" -gt 0 ]; do
    case "$1" in
        -p|--purge) PURGE=1 ;;
        -h|--help) echo "Usage: uninstall.sh [--purge]"; exit 0 ;;
        *) echo "ERROR: Unknown option: $1 (see --help)" >&2; exit 1 ;;
    esac
    shift
done

OS="$(uname -s)"
case "$OS" in
    Linux) ;;
    Darwin) ;;
    *) echo "ERROR: Unsupported OS: $OS (this script removes kasir.mu on Linux and macOS)." >&2; exit 2 ;;
esac

SUDO=""
if [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1; then
    SUDO="sudo"
fi

found=0
DEB_FAILED=0
SYS_FAILED=0
USER_FAILED=0

# Remove one root-owned system file, reporting a failure instead of hiding it.
#
# The loop below used to run `$SUDO rm -f "$f" 2>/dev/null || true`, so a
# refused deletion (sudo declined, a read-only /usr, a permission error) still
# printed "kasir.mu uninstalled." and exited 0 while the launcher stayed behind.
# The dpkg half already distinguishes "nothing to remove" (1) from "could not
# remove" (2); this brings the plain-file half in line.
remove_system_file() { # <path>
    local f="$1"
    if [ ! -e "$f" ]; then
        return 0
    fi
    if ! $SUDO rm -f "$f" 2>/dev/null; then
        echo "ERROR: could not remove $f (run it manually with sudo)." >&2
        return 1
    fi
    echo "Removing $f"
    found=1
    return 0
}

# Remove an application DIRECTORY (macOS bundle, /opt install): try as the
# user first, then via sudo. Returns non-zero when it is still there, so the
# caller can record USER_FAILED and keep removing the rest.
remove_app_dir() { # <path>
    local d="$1"
    if [ ! -e "$d" ]; then
        return 0
    fi
    if ! rm -rf "$d" 2>/dev/null; then
        if ! $SUDO rm -rf "$d" 2>/dev/null; then
            echo "ERROR: could not remove $d." >&2
            return 1
        fi
    fi
    if [ -e "$d" ]; then
        echo "ERROR: could not remove $d." >&2
        return 1
    fi
    found=1
    return 0
}

if [ "$OS" = "Darwin" ]; then
    APP="/Applications/kasir.mu.app"
    if [ -d "$APP" ]; then
        echo "Removing $APP"
        if ! remove_app_dir "$APP"; then
            echo "(is it in use? quit kasir.mu and try again)" >&2
            USER_FAILED=1
        fi
    fi
    if [ "$PURGE" = 1 ]; then
        for d in \
            "$HOME/Library/Application Support/mu.kasir.app" \
            "$HOME/Library/Caches/mu.kasir.app"; do
            if [ -d "$d" ]; then
                if rm -rf "$d" 2>/dev/null; then
                    echo "Removing $d"
                    found=1
                else
                    echo "ERROR: could not purge $d." >&2
                    USER_FAILED=1
                fi
            fi
        done
        PLIST="$HOME/Library/Preferences/mu.kasir.app.plist"
        if [ -e "$PLIST" ]; then
            if rm -f "$PLIST" 2>/dev/null; then
                echo "Removing $PLIST"
                found=1
            else
                echo "ERROR: could not remove $PLIST." >&2
                USER_FAILED=1
            fi
        fi
    fi
else
    # Per-user footprint (no elevation).
    for f in "$HOME/.local/bin/kasir.mu.AppImage" "$HOME/.local/bin/oz-pos.AppImage" \
             "$HOME/.local/share/applications/kasir.mu.desktop" \
             "$HOME/.local/share/applications/oz-pos.desktop"; do
        if [ -e "$f" ]; then
            if rm -f "$f" 2>/dev/null; then
                echo "Removing $f"
                found=1
            else
                echo "ERROR: could not remove $f." >&2
                USER_FAILED=1
            fi
        fi
    done

    # System footprint (Debian/Ubuntu .deb install). tauri-bundler kebab-cases
    # the productName, so the package is `kasir-mu`; the `kasir.mu` spelling
    # is kept as a legacy alias so older installs still uninstall.
    # A machine can carry BOTH packages (a rename leaves the old one behind),
    # so every installed one is removed. Breaking on the first match used to
    # leave the other installed while still reporting success.
    for DEB_PACKAGE in kasir-mu kasir.mu; do
        if command -v dpkg >/dev/null 2>&1 && dpkg -s "$DEB_PACKAGE" >/dev/null 2>&1; then
            echo "Removing $DEB_PACKAGE package"
            if ! $SUDO dpkg -r "$DEB_PACKAGE" >/dev/null 2>&1; then
                echo "ERROR: dpkg -r $DEB_PACKAGE failed (run it manually)." >&2
                DEB_FAILED=1
                continue
            fi
            found=1
        fi
    done
    # System footprint (AppImage -> /opt fallback install).
    if [ -d /opt/kasir.mu ]; then
        echo "Removing /opt/kasir.mu"
        if ! remove_app_dir /opt/kasir.mu; then
            USER_FAILED=1
        fi
    fi
    # Only invoke sudo when a system-level file actually exists — an
    # unconditional `sudo rm -f` prompts for a password even on purely
    # per-user installs.
    for f in /usr/local/bin/kasir.mu /usr/local/bin/oz-pos \
             /usr/share/applications/kasir.mu.desktop /usr/share/applications/oz-pos.desktop; do
        if ! remove_system_file "$f"; then
            SYS_FAILED=1
        fi
    done

    if [ "$PURGE" = 1 ]; then
        # ~/.cache/mu.kasir.app is the Tauri app_cache_dir on Linux (product
        # images and updater downloads). The macOS and Windows uninstallers
        # already purge their cache roots under --purge; this one did not, so
        # "Local app data purged" left the cache behind on Linux only.
        # A successful purge is a successful uninstall: if only app data is
        # left (the app was removed by hand, or an earlier uninstall failed),
        # the --purge removal must count as "something removed", not fall
        # through to exit 1 "nothing to remove" after deleting the database.
        for d in "$HOME/.local/share/mu.kasir.app" "$HOME/.config/mu.kasir.app" \
                 "$HOME/.cache/mu.kasir.app"; do
            if [ -d "$d" ]; then
                if rm -rf "$d" 2>/dev/null; then
                    echo "Removing $d"
                    found=1
                else
                    echo "ERROR: could not purge $d." >&2
                    USER_FAILED=1
                fi
            fi
        done
    fi
fi

if [ "$DEB_FAILED" = 1 ] || [ "$SYS_FAILED" = 1 ] || [ "$USER_FAILED" = 1 ]; then
    exit 2
fi

if [ "$found" = 0 ]; then
    echo "kasir.mu is not installed (nothing to remove)."
    exit 1
fi

if [ "$PURGE" = 1 ]; then
    echo "Local app data purged."
fi
echo "kasir.mu uninstalled."
exit 0
