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

// NOTE ON THE IN-PLACE EMIT: `tsconfig.node.json` is composite with no outDir, so
// `tsc -b` (the `typecheck` and `build` scripts) writes `src/build-id.node.js` +
// `.d.ts` NEXT TO the source (both gitignored: .gitignore:237-238, next to the same
// pair for the vite configs). The emit is load-bearing for the typecheck: this file
// sits in the app project, `build-id.node.ts` in the referenced node project, and a
// plain `tsc --noEmit` over the app alone fails TS6305 on a fresh checkout because
// the referenced project's `.d.ts` has not been built. While that artifact exists,
// a specifier of `@/build-id.node` would resolve to the compiled JS in Vitest and
// this suite would exercise STALE code while the .ts sits at 0/15 coverage
// (measured 2026-12-27: exactly that happened), so the import below names the
// `.ts` source explicitly and always exercises it. If this file ever reports 0%
// again, suspect that specifier before suspecting the test.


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
