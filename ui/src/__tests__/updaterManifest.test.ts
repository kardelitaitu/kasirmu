// ── utils/updater-manifest tests ───────────────────────────────────
//
// The manifest's compatibility floor decides whether an old build is told to
// reinstall. It has been wrong twice in ways no type could catch:
//
//   1. It was read out of the release BODY (the notes text) instead of the
//      manifest, so the gate could never fire for a real release.
//   2. It was a ONE-WAY LATCH in the banner, so one incompatible probe replaced
//      the update banner for the rest of the session.
//
// These cases pin the READING, which is the part both surfaces share. The latch
// is pinned in appUpdateBanner.test.tsx, where the state lives.

import { describe, expect, it } from 'vitest';
import {
  compareVersions,
  isBelowManifestFloor,
  knownVersion,
  minVersionFromManifest,
} from '@/utils/updater-manifest';

describe('compareVersions', () => {
  it('orders dotted versions numerically, not lexically', () => {
    // The lexical trap: '0.0.9' > '0.0.10' as strings.
    expect(compareVersions('0.0.10', '0.0.9')).toBe(1);
    expect(compareVersions('0.0.9', '0.0.10')).toBe(-1);
  });

  it('treats a missing tail as zero', () => {
    expect(compareVersions('1.2', '1.2.0')).toBe(0);
    expect(compareVersions('1.2.1', '1.2')).toBe(1);
  });
});

describe('minVersionFromManifest', () => {
  it('reads the top-level floor the generator emits', () => {
    expect(minVersionFromManifest({ version: '9.9.9', min_version: '0.0.40' })).toBe('0.0.40');
  });

  it('returns null when the manifest announces no floor', () => {
    // A manifest without a floor must NOT invent one: a fabricated default would
    // block installs nobody asked to block.
    expect(minVersionFromManifest({ version: '9.9.9' })).toBeNull();
    expect(minVersionFromManifest(undefined)).toBeNull();
  });

  it('prefers the LOWEST per-platform floor', () => {
    // The JS Update exposes no target field, so a caller cannot tell which
    // platforms entry the plugin selected. The floor is the safe reading, and
    // the highest value here (2.0.0) is the one a max-taking implementation
    // would wrongly return.
    const rawJson = {
      version: '9.9.9',
      platforms: {
        'darwin-aarch64': { signature: 'x', url: 'https://e/x', min_version: '1.0.0' },
        'windows-x86_64': { signature: 'y', url: 'https://e/y', min_version: '0.0.1' },
      },
    };
    expect(minVersionFromManifest(rawJson)).toBe('0.0.1');
  });

  it('ignores a blank or non-string floor rather than parsing garbage', () => {
    expect(minVersionFromManifest({ min_version: '   ' })).toBeNull();
    expect(minVersionFromManifest({ min_version: 40 })).toBeNull();
  });

  it('does not read the floor out of release notes', () => {
    // The original defect in one assertion: notes that LOOK like a floor must
    // not be read as one, because the generator never puts it there.
    const rawJson = { version: '9.9.9', notes: 'min_version: 9.9.9' };
    expect(minVersionFromManifest(rawJson)).toBeNull();
  });
});
describe('knownVersion', () => {
  it("treats the probe's 0.0.0 fallback as no answer", () => {
    // `useVersionStatus` substitutes this string when getVersion() rejects. It is
    // a real published version elsewhere, but here it means "never read".
    expect(knownVersion('0.0.0')).toBeNull();
    expect(knownVersion('')).toBeNull();
    expect(knownVersion('   ')).toBeNull();
    expect(knownVersion(null)).toBeNull();
    expect(knownVersion(undefined)).toBeNull();
  });

  it('refuses a non-numeric string instead of parsing it as zero', () => {
    // compareVersions maps a non-numeric segment to 0, so 'unknown' would compare
    // as 0.0.0 — below every floor — if this gate did not reject it first.
    expect(knownVersion('unknown')).toBeNull();
    expect(knownVersion('v0.0.41')).toBeNull();
    expect(knownVersion('0.0.41-beta.1')).toBeNull();
  });

  it('passes a real dotted version through', () => {
    expect(knownVersion('0.0.41')).toBe('0.0.41');
    expect(knownVersion(' 0.0.41 ')).toBe('0.0.41');
    expect(knownVersion('1')).toBe('1');
  });
});

describe('isBelowManifestFloor', () => {
  it('blocks a build that is provably below the floor', () => {
    expect(isBelowManifestFloor('0.0.39', '0.0.40')).toBe(true);
  });

  it('allows a build at or above the floor', () => {
    expect(isBelowManifestFloor('0.0.40', '0.0.40')).toBe(false);
    expect(isBelowManifestFloor('0.0.41', '0.0.40')).toBe(false);
  });

  it('never blocks on a version the build could not report', () => {
    // THE DEFECT THIS REPLACES: the inline check was
    // `!!minVersion && !!currentVersion && compareVersions(...) < 0`, and
    // `!!'0.0.0'` is true — so an unread version fell through to the comparison
    // and reported the build as below a floor that was never compared against it.
    // That rendered the full-screen "Update not available" banner and hid the
    // install button.
    expect(isBelowManifestFloor('0.0.0', '0.0.40')).toBe(false);
    expect(isBelowManifestFloor('', '0.0.40')).toBe(false);
    expect(isBelowManifestFloor('unknown', '0.0.40')).toBe(false);
  });

  it('does not block a manifest that announces no floor', () => {
    expect(isBelowManifestFloor('0.0.41', null)).toBe(false);
    expect(isBelowManifestFloor('0.0.41', '')).toBe(false);
  });
});
