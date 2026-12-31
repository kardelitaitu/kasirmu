// ── Cross-screen error-policy compliance test (ERR-10) ────────────
//
// The audit found primitive error tests were strong but application-wide
// failure paths were thin: a new screen could silently swallow load errors
// or render a raw backend message while all primitive tests pass. Phase 2
// (ERR-04/05) swept ~50 screens through the user-safe error mapper.
//
// This test is the architectural drift guard. It statically scans feature,
// hook, context, and component code for:
//   1. Raw `err.message` leak sites (raw backend text rendered to users)
//      outside the explicitly whitelisted functional-parse sites in
//      PaymentModal (error classification + PartialStockResult detection).
//   2. Truly empty catch blocks (silent swallows) in feature code.
//
// If a new screen renders raw errors or swallows them silently, this test
// fails and points at the exact file/line.

import { describe, it, expect } from 'vitest';
import fs from 'fs';
import path from 'path';

// NB: vitest's `__dirname` points at the compiled test output, not the
// repo layout — follow the cartExtraction.test.ts convention and resolve
// against the working directory (ui/ when vitest runs from ui/).
//
// ⚠️ WHAT RUNNING FROM THE WRONG DIRECTORY LOOKS LIKE, measured 2026-10-07:
// `npx --prefix ui vitest run ui/src/__tests__/errorPolicyCompliance.test.ts`
// from the repo root fails with
//     AssertionError: expected 0 to be greater than 50
// — that is the `scans a meaningful set of source files` floor below, firing
// because cwd is the repo root and `src` does not exist there. So it reads as a
// broken suite on a clean tree, when the suite is working perfectly and simply
// scanned nothing. Nineteen suites under this directory share the dependency
// (`git grep -l 'process.cwd()' -- ui/src/__tests__`), so the same misread is
// available on any of them. Run vitest with ui/ as the working directory — the
// rule AGENTS.md §5.1 already states, and this is the reason it exists.
//
// The floor is what makes this diagnosable rather than silent: a collector that
// found nothing fails loudly instead of reporting zero violations, which is the
// one way an empty file set could masquerade as compliance.
const SRC = path.resolve(process.cwd(), 'src');
const SCAN_DIRS = ['features', 'hooks', 'contexts', 'components', 'app', 'theme'];
const ALLOWED_EXT = ['.ts', '.tsx'];

/** The single source of the allowed user-safe normalizers. */
const NORMALIZERS = /l10nErrorMessage|userErrorMessage|plainErrorMessage|normalizeError|requiredLocalized|loginErrorMessage/;

// Intentional functional-parse sites that READ raw messages for logic but
// never display them: PaymentModal's error classification + PartialStockResult
// extraction. Everything rendered goes through l10nErrorMessage/userErrorMessage.
//
// Anchored by CONTENT (the leak line plus a discriminating context line within
// the next few) rather than by line number — the old numeric pins drifted
// silently whenever an edit above the sites shifted the file (MONEY-01/02 hit
// exactly that: 150→183, 992→1055 with the reviewed sites unchanged).
const WHITELISTED_RAW_PARSE: Array<{ file: string; anchor: RegExp; context: RegExp }> = [
  {
    // classifyError: captures err.message ONLY to hand it to the mappers on
    // the following lines — the retry decision delegated to classifyRetry()
    // (the old errMsg.toLowerCase() keyword sniff died in that refactor) and
    // the surfaced text goes through plainErrorMessage (ERR-05).
    file: path.join(SRC, 'features/sales/PaymentModal.tsx'),
    anchor: /err instanceof Error \? err\.message : String\(err\)/,
    context: /plainErrorMessage\(err, errMsg\)/,
  },
  // The CreatePinScreen bootstrap entry that used to live here is GONE, and
  // its removal is the fix rather than a loss of coverage. It whitelisted the
  // raw `['message']` read feeding the "already exist" redirect check. That
  // read now goes through the SHARED normalizer `rejectionText()`
  // (utils/app-error.ts), so CreatePinScreen no longer touches `.message`
  // at all — the same migration the PaymentModal entry below records.
  // `SCAN_DIRS` deliberately omits `utils`, so the helper is not a scan
  // target. Leaving the entry in place would fail the sanity case below:
  // its anchor matches nothing any more.
  {
    // SessionLockScreen unlock: the SAME raw read feeds parseRateLimitSeconds
    // (logic) but is no longer what is displayed — setError() routes through
    // classifyRetry() on the following lines, so a transport failure shows the
    // localized connection copy. Anchored on the display guard so removing it
    // fails this whitelist rather than silently re-leaking.
    file: path.join(SRC, 'features/auth/SessionLockScreen.tsx'),
    anchor: /errObj\?\.\['message'\] as string/,
    context: /classifyRetry\(err\) === 'retryable'/,
  },
  // The PaymentModal `complete()` entry that used to live here is GONE, and its
  // removal is the fix rather than a loss of coverage. It whitelisted the raw read
  // `err instanceof Error ? err.message : String(err)` feeding
  // `tryParsePartialStockResult`. Commit `a8c726fe9` moved that read into the
  // SHARED normalizer `rejectionText()` (utils/app-error.ts:205-213), so
  // PaymentModal no longer touches `.message` at all — `rejectionText(err)` does,
  // and it is the allowed normalizer. `SCAN_DIRS` (:42) deliberately omits
  // `utils`, so the helper is not a scan target.
  //
  // Leaving the entry in place broke BOTH compliance cases at HEAD: the anchor no
  // longer matched anything in PaymentModal, so the sanity case that requires every
  // entry to fire failed, and it kept a stale line number in the map the leak case
  // consults. `a8c726fe9` did not carry this file.
  {
    // ErrorBoundary.componentDidCatch -> reportClientCrash: a TELEMETRY payload,
    // not display text. The message and stack go to the crash reporter so a
    // support ticket can name the fault; nothing in this path renders.
    //
    // The adjacent render at ErrorBoundary.tsx:171 DOES print
    // this.state.error.message, and that is deliberate rather than a leak this
    // whitelist is hiding: ErrorBoundary is the emergency fallback for a crash
    // OUTSIDE the locale tree (see its header, ":8-11"), so there may be no
    // bundle to map to. A blank frame is the worse outcome. The localized path
    // is LocalizedErrorBoundary, which is what the app mounts inside the tree.
    //
    // Anchored on reportClientCrash within the following lines so a refactor
    // that starts RENDERING this value fails the whitelist instead of silently
    // riding on it.
    // The context window is FORWARD-ONLY (see whitelistedLines: slice(i+1, i+4)),
    // so the anchor cannot look back at reportClientCrash. It anchors on what
    // follows instead: the crash payload's own sibling fields. A refactor that
    // rendered this value would move it away from `stack:` and fail closed.
    file: path.join(SRC, 'components/ErrorBoundary.tsx'),
    anchor: /message: error\.message,/,
    context: /stack: error\.stack/,
  },
];

/** 1-based line numbers whitelisted for `file` (anchor + context match). */
function whitelistedLines(file: string): Set<number> {
  const cached = WHITELIST_CACHE.get(file);
  if (cached) return cached;
  const entries = WHITELISTED_RAW_PARSE.filter((w) => w.file === file);
  const set = new Set<number>();
  if (entries.length > 0) {
    const lines = fs.readFileSync(file, 'utf-8').split(/\r?\n/);
    lines.forEach((line, i) => {
      for (const e of entries) {
        if (!e.anchor.test(line)) continue;
        const window = lines.slice(i + 1, i + 4).join('\n');
        if (e.context.test(window)) set.add(i + 1);
      }
    });
  }
  WHITELIST_CACHE.set(file, set);
  return set;
}
const WHITELIST_CACHE = new Map<string, Set<number>>();

function collectFiles(): string[] {
  const files: string[] = [];
  for (const dir of SCAN_DIRS) {
    const root = path.join(SRC, dir);
    if (!fs.existsSync(root)) continue;
    const walk = (d: string) => {
      for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
        const full = path.join(d, entry.name);
        if (entry.isDirectory()) {
          // Skip test dirs and extracted sub-files that are covered elsewhere.
          if (entry.name === '__tests__' || entry.name === 'dev-mock') continue;
          walk(full);
        } else if (ALLOWED_EXT.includes(path.extname(entry.name))) {
          files.push(full);
        }
      }
    };
    walk(root);
  }
  return files;
}

function isWhitelisted(file: string, line: number): boolean {
  return whitelistedLines(file).has(line);
}

describe('error-policy compliance (ERR-10)', () => {
  const files = collectFiles();

  it('scans a meaningful set of source files', () => {
    expect(files.length).toBeGreaterThan(50);
  });

  it('has no raw err.message leak sites outside the whitelist', () => {
    const leaks: string[] = [];
    for (const file of files) {
      const lines = fs.readFileSync(file, 'utf-8').split(/\r?\n/);
      lines.forEach((line, i) => {
        const n = i + 1;
        // Raw error text rendered to users (display leak). The helper
        // functions in utils/app-error.ts are the allowed normalizers.
        if (/err\s+instanceof\s+Error\s+\?\s+err\.message/.test(line) && !isWhitelisted(file, n)) {
          leaks.push(`${path.relative(SRC, file)}:${n}`);
        }
        // Bracket access: `(err as Record<string, unknown>)?.['message']`. This
        // shipped as a live leak in AuthContext and the two rules above could not
        // see it — the first wants `err instanceof Error ?`, the second wants a
        // dot. Measured 2026-09-23: the PIN step rendered the internal string
        // "network down" to the cashier. Flagged unless a normalizer appears on
        // the same line or within the next three, which is how the fixed form
        // reads (`setError(loginErrorMessage(err))` on its own line, with the
        // mapper defined in the same file).
        // `raw ?? mapped` is NOT a pass-through: the raw value wins and the
        // mapper is dead code. That exact shape is what shipped in AuthContext,
        // and a naive "normalizer on the same line" exemption hid it again on the
        // first attempt at this rule.
        const rawWinsOverMapper = /\?\?|\|\|/.test(line.slice(line.search(/\[\s*['"]message['"]\s*\]/))) &&
          NORMALIZERS.test(line);
        if (
          /\[\s*['"]message['"]\s*\]/.test(line) &&
          /err|error|e\b/.test(line) &&
          (rawWinsOverMapper || (!NORMALIZERS.test(line) && !NORMALIZERS.test(lines.slice(i, i + 4).join('\n')))) &&
          !isWhitelisted(file, n)
        ) {
          leaks.push(`${path.relative(SRC, file)}:${n}`);
        }
        // Legacy pattern: direct `error.message` assigned into a UI error
        // string, bypassing the mapper. (Some hook lines legitimately read
        // .message to *build* a classified error — those are rare and reviewed.)
        if (
          /(setError|message:\s*)(\s*\(?.*\)?\s*instanceof\s+Error|\w+\.message)/.test(line) &&
          !/l10nErrorMessage|userErrorMessage|plainErrorMessage|requiredLocalized/.test(line) &&
          /\.message/.test(line) &&
          /setError|set.*Error\(|message:/.test(line)
        ) {
          // Conservative: only flag when a raw .message is consumed without
          // passing through an error mapper in the same expression.
          const rawConsumed =
            /err\.message|error\.message|e\.message|ex\.message/.test(line);
          const mapped =
            /l10nErrorMessage|userErrorMessage|plainErrorMessage|normalizeError|requiredLocalized/.test(line);
          // isWhitelisted belongs here too. Rules 1 and 2 consult it; this one did
          // not until 2026-10-07, which made WHITELISTED_RAW_PARSE silently
          // ineffective for every legacy-pattern hit — an entry could be added,
          // reviewed, and still not excuse the line it named. Found when the
          // ErrorBoundary telemetry entry did not take effect.
          if (rawConsumed && !mapped && !isWhitelisted(file, n)) {
            leaks.push(`${path.relative(SRC, file)}:${n}`);
          }
        }
      });
    }
    expect(leaks).toEqual([]);
  });

  it('has no truly empty catch blocks in feature code', () => {
    const emptyCatches: string[] = [];
    for (const file of files) {
      const lines = fs.readFileSync(file, 'utf-8').split(/\r?\n/);
      for (let i = 0; i < lines.length; i += 1) {
        const m = (lines[i] ?? '').match(/catch\s*(\([^)]*\))?\s*\{\s*$/);
        if (!m) continue;
        // Look at the next line: a pure close brace with nothing between
        // (allow a single comment on the closing line, e.g. `} // ignore`).
        const next = lines[i + 1];
        if (next !== undefined && /^\s*}\s*(\/\/.*)?$/.test(next)) {
          emptyCatches.push(`${path.relative(SRC, file)}:${i + 1}`);
        }
      }
    }
    expect(emptyCatches).toEqual([]);
  });

  it('flags nothing in the whitelisted PaymentModal parse sites (sanity)', () => {
    // Every whitelist entry must resolve to at least one real site — an
    // entry that matches nothing is stale (the code it whitelisted moved
    // or died) and must be updated or removed, not left to silently
    // widen the hole.
    for (const w of WHITELISTED_RAW_PARSE) {
      const lines = fs.readFileSync(w.file, 'utf-8').split(/\r?\n/);
      const hit = lines.some(
        (l, i) => w.anchor.test(l) && w.context.test(lines.slice(i + 1, i + 4).join('\n')),
      );
      expect(hit, `${w.file} ${String(w.context)}`).toBe(true);
    }
  });
});
