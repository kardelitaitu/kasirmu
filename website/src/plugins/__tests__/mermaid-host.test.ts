/**
 * The build-host probe that decides whether diagram rendering is even wired in.
 *
 * The interesting cases are the ones a build machine hits: no Playwright at all,
 * and an explicit override from the environment.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { playwrightResolves, shouldRenderDiagrams } from '../mermaid-host';

const saved = process.env.KASIRMU_MERMAID_OFFLINE;
afterEach(() => {
  if (saved === undefined) delete process.env.KASIRMU_MERMAID_OFFLINE;
  else process.env.KASIRMU_MERMAID_OFFLINE = saved;
});

describe('mermaid-host', () => {
  it('finds playwright in this site’s node_modules', () => {
    expect(playwrightResolves()).toBe(true);
  });

  it('KASIRMU_MERMAID_OFFLINE=1 answers no without probing', () => {
    process.env.KASIRMU_MERMAID_OFFLINE = '1';
    expect(shouldRenderDiagrams()).toBe(false);
  });

  it('KASIRMU_MERMAID_OFFLINE=0 answers yes without probing', () => {
    process.env.KASIRMU_MERMAID_OFFLINE = '0';
    expect(shouldRenderDiagrams()).toBe(true);
  });
});
