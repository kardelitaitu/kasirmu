/**
 * syncTargetProblem - the local mirror of the backend's `validate_sync_target`.
 *
 * Pinned separately from useDataSyncDraft so the rule itself is graded: the
 * screen hook could keep its guard while the predicate drifts.
 */
import { describe, expect, it } from 'vitest';

import { syncTargetProblem } from '../hooks/syncTarget';

describe('syncTargetProblem', () => {
  it('refuses enabled with a blank URL', () => {
    for (const serverUrl of [null, undefined, '', '   ']) {
      expect(syncTargetProblem({ serverUrl, enabled: true })).toBe(
        'settings-sync-not-configured',
      );
    }
  });

  it('allows enabled with a URL', () => {
    expect(syncTargetProblem({ serverUrl: 'https://sync.example.com', enabled: true })).toBeNull();
  });

  it('allows any URL while sync stays disabled', () => {
    for (const serverUrl of [null, '', 'https://sync.example.com']) {
      expect(syncTargetProblem({ serverUrl, enabled: false })).toBeNull();
    }
  });
});
