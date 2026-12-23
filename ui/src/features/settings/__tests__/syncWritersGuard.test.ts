/**
 * Every module that WRITES sync settings must consult the shared target rule.
 *
 * Rounds 55 and 56 each found a different writer sending a pair the backend
 * refuses (an enabled flag with a blank URL): the Data Sync screen's hook and
 * then the Settings page's fan-out. Two findings of one shape mean the shape is
 * an invariant, not two accidents - this test fails when a third writer appears
 * without `syncTargetProblem`, which is the point where the generic toast and
 * the guaranteed-refused IPC would come back.
 *
 * The scan is source-level on purpose: a behavioural test can only grade the
 * writers that exist, and the hazard is the one that will be added next.
 */
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

import { describe, expect, it } from 'vitest';

const SRC = join(__dirname, '../../..'); // ui/src

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) {
      walk(full, out);
    } else if (/\.(ts|tsx)$/.test(entry)) {
      out.push(full);
    }
  }
  return out;
}

describe('sync settings writers', () => {
  it('all consult syncTargetProblem before calling updateSyncSettingsScoped', () => {
    const offenders: string[] = [];
    for (const file of walk(SRC)) {
      // Tests arm mocks against the API; the API module is the declaration of
      // the IPC door itself (it does not decide whether a pair is saveable).
      if (file.includes('__tests__')) continue;
      if (file.replaceAll('\\', '/').includes('/api/')) continue;
      const source = readFileSync(file, 'utf8');
      if (!source.includes('updateSyncSettingsScoped')) continue;
      if (!source.includes('syncTargetProblem')) {
        offenders.push(relative(SRC, file));
      }
    }
    expect(offenders).toEqual([]);
  });

  it('the scan sees both known writers (guards against a silently empty walk)', () => {
    const writers = walk(SRC)
      .filter((f) => !f.includes('__tests__') && !f.replaceAll('\\', '/').includes('/api/'))
      .map((f) => relative(SRC, f))
      .filter((f) => {
        const src = readFileSync(join(SRC, f), 'utf8');
        return src.includes('updateSyncSettingsScoped') && src.includes('syncTargetProblem');
      });
    expect(writers.sort()).toEqual([
      join('features', 'settings', 'hooks', 'useDataSyncDraft.ts'),
      join('features', 'settings', 'hooks', 'useSettingsSave.ts'),
    ]);
  });
});
