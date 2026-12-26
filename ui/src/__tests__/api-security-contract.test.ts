/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
// ── IPC contract tests for security.ts ──────────────────────────
//
// Verifies every exported function calls loggedInvoke with the
// correct IPC command name and argument shape, and that the value
// resolved by the backend is passed through untouched.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import { getKeyRotationInfoScoped } from '@/api/security';

describe('security.ts IPC contract', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('getKeyRotationInfoScoped → get_key_rotation_info_scoped with sessionToken', async () => {
    const status = { has_key: true, created_at: '2026-01-01T00:00:00Z', age_days: 246 };
    mockInvoke.mockResolvedValue(status);
    const result = await getKeyRotationInfoScoped('tok_sec');
    expect(mockInvoke).toHaveBeenCalledWith('get_key_rotation_info_scoped', { sessionToken: 'tok_sec' });
    expect(result).toEqual(status);
  });

  it('getKeyRotationInfoScoped passes through the "no key yet" shape', async () => {
    mockInvoke.mockResolvedValue({ has_key: false, created_at: null, age_days: null });
    const result = await getKeyRotationInfoScoped('tok_sec');
    expect(result.has_key).toBe(false);
    expect(result.created_at).toBeNull();
    expect(result.age_days).toBeNull();
  });

  // Three rotateEncryptionKey cases closed this file before: they pinned a
  // wrapper for the UNGATED rotate_encryption_key command, and the wrapper and
  // the command are both gone. A test asserting that a wrapper exists for it
  // would be a test that resurrects the bypass, so nothing replaces them here;
  // what is left pins get_key_rotation_info_scoped only. Note that the surviving gated
  // command rotate_encryption_key_scoped has no ui/ wrapper at all — key
  // rotation currently has no front door, which is the point, not an oversight.
});
