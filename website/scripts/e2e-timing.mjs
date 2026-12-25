#!/usr/bin/env node
/**
 * Slowest-test report for the website e2e suite.
 *
 * Timing budget (measured 2026-12-25, 116 tests): ~21s wall locally
 * with default workers, ~109s summed test time. Budget: 60s wall
 * locally, no single test over 10s (the config timeout is 30s — a
 * test approaching it is hung, not slow). This script WARNS over
 * budget and exits 0 on timing alone: wall-clock asserts in CI are
 * flake generators on shared 2-core runners, so the budget is a
 * reviewed signal here, not a gate. It exits 1 only when the JSON
 * report itself records unexpected failures, so `test:e2e:timing`
 * still fails when the suite does.
 *
 * Usage: node scripts/e2e-timing.mjs <playwright-json-report>
 */
import { readFileSync } from 'node:fs';

const WALL_BUDGET_MS = 60_000;
const TEST_BUDGET_MS = 10_000;

const path = process.argv[2];
if (!path) {
  console.error('usage: e2e-timing.mjs <playwright-json-report>');
  process.exit(2);
}
const report = JSON.parse(readFileSync(path, 'utf8'));
const results = [];
const walk = (suite) => {
  for (const spec of suite.specs ?? []) {
    for (const test of spec.tests) {
      for (const result of test.results) {
        results.push({
          duration: result.duration,
          title: `${spec.file} ${spec.title}`,
          status: result.status,
        });
      }
    }
  }
  for (const child of suite.suites ?? []) walk(child);
};
for (const suite of report.suites ?? []) walk(suite);

results.sort((a, b) => b.duration - a.duration);
const wall = report.stats?.duration ?? 0;
console.log(
  `e2e timing: ${results.length} results, wall ${(wall / 1000).toFixed(1)}s ` +
    `(budget ${WALL_BUDGET_MS / 1000}s local), ` +
    `expected ${report.stats?.expected ?? '?'} unexpected ${report.stats?.unexpected ?? '?'}`,
);
for (const r of results.slice(0, 10)) {
  const flag = r.duration > TEST_BUDGET_MS ? ' OVER TEST BUDGET' : '';
  console.log(`  ${(r.duration / 1000).toFixed(2)}s ${r.title}${flag}`);
}
if (wall > WALL_BUDGET_MS) {
  console.log('WARNING: wall time over budget — shard, trim, or re-justify the budget');
}
process.exit((report.stats?.unexpected ?? 0) > 0 ? 1 : 0);
