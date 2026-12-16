// ── build-id display helper tests ───────────────────────────────
//
// `formatDisplayVersion` is the ONE formatter shared by the login, setup,
// staff and updater surfaces. Its failure mode is subtle: the shared version
// probe substitutes the string '0.0.0' while `getVersion()` has not answered
// (or has rejected), and the formatter used to print it literally as
// 'v0.0.0 · <sha>'. That is a version claim about a build nobody measured.

import { describe, expect, it } from 'vitest';
import { formatDisplayVersion, UNKNOWN_BUILD_ID } from '@/build-id';

describe('formatDisplayVersion', () => {
  it('renders a real version and build stamp together', () => {
    expect(formatDisplayVersion('0.0.41', null, '074c366')).toBe('v0.0.41 · 074c366');
  });

  it('renders a real version alone when the stamp is unknown', () => {
    expect(formatDisplayVersion('0.0.41', null, UNKNOWN_BUILD_ID)).toBe('v0.0.41');
    expect(formatDisplayVersion('0.0.41', null, null)).toBe('v0.0.41');
  });

  it("omits the probe's 0.0.0 sentinel and keeps the build stamp", () => {
    // getVersion() rejects: the probe reports '0.0.0', which is state, not a version.
    expect(formatDisplayVersion('0.0.0', null, '074c366')).toBe('074c366');
    expect(formatDisplayVersion('0.0.0', '0.0.0', '074c366')).toBe('074c366');
  });

  it('falls back to a real second version when the preferred one could not be read', () => {
    // The updater card passes its own probe first and the shared probe second;
    // a silent first source must not hide the second.
    expect(formatDisplayVersion('0.0.0', '0.0.41', '074c366')).toBe('v0.0.41 · 074c366');
  });

  it('renders nothing when neither the version nor the stamp is known', () => {
    expect(formatDisplayVersion('0.0.0', null, UNKNOWN_BUILD_ID)).toBe('');
    expect(formatDisplayVersion(null, null, null)).toBe('');
  });

  it('refuses a non-numeric version instead of prefixing it with v', () => {
    expect(formatDisplayVersion('unknown', null, '074c366')).toBe('074c366');
  });
});
