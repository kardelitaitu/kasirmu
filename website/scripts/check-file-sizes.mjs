#!/usr/bin/env node
/**
 * Soft file-size warning for the website source tree.
 *
 * Large files are refactor candidates, not build failures: this script
 * always exits 0 and only prints the files over the threshold, largest
 * first, so growth is visible in check output without blocking work.
 * Run: npm run check:sizes
 */
import { readdirSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const THRESHOLD_BYTES = 25_000;
const SKIP_DIRS = new Set(['node_modules', 'dist', '.astro']);
const SOURCE_EXT = /\.(ts|tsx|astro|mjs|css)$/;

function walk(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!SKIP_DIRS.has(entry.name)) walk(join(dir, entry.name), out);
    } else if (SOURCE_EXT.test(entry.name)) {
      const path = join(dir, entry.name);
      out.push({ path: relative(ROOT, path), bytes: statSync(path).size });
    }
  }
  return out;
}

const large = [...walk(join(ROOT, 'src')), ...walk(join(ROOT, 'scripts'))]
  .filter((f) => f.bytes > THRESHOLD_BYTES)
  .sort((a, b) => b.bytes - a.bytes);

if (large.length === 0) {
  console.log(`check-file-sizes: no source file over ${THRESHOLD_BYTES / 1000} KB`);
} else {
  console.log(`check-file-sizes: ${large.length} file(s) over ${THRESHOLD_BYTES / 1000} KB (warning only):`);
  for (const f of large) console.log(`  ${(f.bytes / 1000).toFixed(1)} KB  ${f.path}`);
}
