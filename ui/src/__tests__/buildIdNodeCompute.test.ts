// ── Build identity: the git-running half ─────────────────────────────────
//
// `ui/src/build-id.node.ts` is imported ONLY by the two vite configs, and vite
// loads its config out of process — so the module can never be covered by a
// component test, and it sat at 0 of 15 statements while its own doc comment
// records three defects that had shipped from it (the repo-root arithmetic
// twice, and the `+dirty` suffix that was always lit before
// `--untracked-files=no`). This file drives it directly.
//
// Every case mocks `node:child_process` rather than the working tree: the
// contract being tested is "what do we stamp given these git answers", and the
// real checkout is shared by several agents, so its cleanliness is not a
// property a test can assert.

import { describe, expect, it, vi, beforeEach } from 'vitest';

// NOTE ON THE EMIT LOCATION: `tsconfig.node.json` is composite, and the app
// project references it, so importing `@/build-id.node` here requires its
// declaration output to exist (TS6305 otherwise on a fresh checkout — which is
// why `npm run typecheck` is `tsc -b`, building the referenced project first).
// The emit goes to `node_modules/.tmp/tsconfig-node/`, NOT next to the source:
// with no outDir, `tsc -b` wrote `src/build-id.node.js` beside the .ts and a
// specifier of `@/build-id.node` resolved to that compiled JS, so this suite
// exercised STALE code while the .ts sat at 0/15 coverage (measured 2026-12-27).
// The import below also names the `.ts` source explicitly, so even a stray
// sibling `.js` emit from an old build cannot shadow it. If this file ever
// reports 0% again, suspect that specifier before suspecting the test.


const execFileSync = vi.hoisted(() => vi.fn());

// The default export is required: vite's CJS interop for a builtin resolves
// `import { execFileSync }` through the module's default namespace too.
vi.mock('node:child_process', () => ({ execFileSync, default: { execFileSync } }));

import { computeBuildId, buildIdDefine } from '@/build-id.node.ts';

describe('build id from git', () => {
  beforeEach(() => { execFileSync.mockReset(); });

  it('stamps the short sha of a clean tree and asks git to ignore untracked files', () => {
    execFileSync.mockReturnValueOnce('abc1234\n').mockReturnValueOnce('');

    expect(computeBuildId()).toBe('abc1234');
    // The second call is the dirty probe. Its flags are the whole point of the
    // suffix: without --untracked-files=no every scratch file marks the build
    // unreproducible.
    expect(execFileSync).toHaveBeenNthCalledWith(
      2,
      'git',
      ['status', '--porcelain', '--untracked-files=no'],
      expect.objectContaining({ cwd: expect.any(String), encoding: 'utf8' }),
    );
  });

  it('marks a build from a dirty tracked tree, and only then', () => {
    execFileSync.mockReturnValueOnce('abc1234').mockReturnValueOnce(' M ui/src/App.tsx\n');
    expect(computeBuildId()).toBe('abc1234+dirty');

    execFileSync.mockReset();
    execFileSync.mockReturnValueOnce('abc1234').mockReturnValueOnce('');
    expect(computeBuildId()).toBe('abc1234');
  });

  it('answers "unknown" rather than throwing when git cannot name the build', () => {
    // No HEAD at all: rev-parse succeeds but prints nothing.
    execFileSync.mockReturnValueOnce('').mockReturnValueOnce('');
    expect(computeBuildId()).toBe('unknown');

    // No git binary, no repository, or a permission failure.
    execFileSync.mockReset();
    execFileSync.mockImplementationOnce(() => { throw new Error('spawn git ENOENT'); });
    expect(computeBuildId()).toBe('unknown');

    // A dirty probe that fails must not fabricate a clean sha either.
    execFileSync.mockReset();
    execFileSync.mockReturnValueOnce('abc1234').mockImplementationOnce(() => { throw new Error('status failed'); });
    expect(computeBuildId()).toBe('unknown');
  });

  it('pairs the constant with the value the app reads', () => {
    execFileSync.mockReturnValueOnce('def5678').mockReturnValueOnce('');
    const define = buildIdDefine();
    expect(Object.keys(define)).toEqual(['__BUILD_ID__']);
    // The payload is a JSON string literal, because vite substitutes it into source.
    expect(JSON.parse(define.__BUILD_ID__)).toBe('def5678');
  });
});
