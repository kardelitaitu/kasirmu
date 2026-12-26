#!/usr/bin/env node
/** Remove dist/dev prototypes from production output. Source stays in
 * prototypes/ (synced to public/dev for local dev); same-origin prototype
 * JS must never ship beside the session endpoint. */
import { rmSync, existsSync, mkdtempSync, mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

export function stripDev(dist) {
  const dev = path.join(dist, 'dev');
  const had = existsSync(dev);
  rmSync(dev, { recursive: true, force: true });
  return had;
}
if (invokedAsMain(process.argv[1], import.meta.url)) {
  if (process.argv.includes('--self-test')) {
    const d = mkdtempSync(path.join(tmpdir(), 'strip-dev-'));
    mkdirSync(path.join(d, 'dev')); writeFileSync(path.join(d, 'dev/x.html'), 'x');
    if (!stripDev(d) || existsSync(path.join(d, 'dev')) || stripDev(d)) process.exit(1);
    console.log('strip-dev self-test ok');
  } else {
    const dist = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../dist');
    console.log(`[strip-dev] ${stripDev(dist) ? 'removed dist/dev' : 'no dist/dev'}`);
  }
}
