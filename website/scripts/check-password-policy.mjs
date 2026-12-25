// Password-policy drift guard (build gate). Two jobs:
//
//  1. POLICY PARITY — the client policy module (src/lib/passwordPolicy.ts)
//     must agree with the shared fixture scripts/password-policy-cases.json
//     on every case AND on the policy constants. The Go suite runs the
//     SAME fixture in TestPasswordPolicyMatchesSharedFixture, so if the
//     server or the client changes its notion of a valid password without
//     updating the fixture, the check on that side fails. The two sides
//     can never drift apart silently.
//
//  2. CONFIRM WIRING — every UI create/change password flow must send
//     password_confirm alongside password via the BFF routes
//     (/__oz/auth/register, /__oz/auth/reset-password and
//     /__oz/api/web/set-password). If someone removes the confirm field
//     from a component, this check fails the build; the server enforces
//     the same rule (web_password.go) and its Go tests pin the
//     400-on-mismatch behavior.
//
// Run via `npm run precheck` / `npm run prebuild` (wired in package.json).
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

// Import the ACTUAL shipped policy (Node 22.18+ / 24 strips TS types) —
// not a copy, so the check validates what the meter really uses.
import {
  isStrongPassword,
  passwordClassCount,
  passwordMaxBytes,
  passwordMinClasses,
  passwordMinLen,
} from '../src/lib/passwordPolicy.ts';

const root = join(import.meta.dirname, '..', '..');
const fixture = JSON.parse(
  readFileSync(join(root, 'scripts', 'password-policy-cases.json'), 'utf8'),
);

// ── Self-test ────────────────────────────────────────────────────────
//
// The CONFIRM half is a substring search over a 900-character window, and a
// substring search has one silent failure mode: it keeps matching after the
// thing it looks for has moved. `body[1].includes('password')` is also true for
// `password_confirm`, so the two assertions are NOT independent -- the only one
// that actually pins the wire format is the literal 'password_confirm'.
//
// Both directions are pinned, plus the vacuous case: an empty or missing body
// must be a problem, never a silent pass.
const CONFIRM_CASES = [
  // A correct payload: both fields present.
  ['both fields present', '{\n  email,\n  password,\n  password_confirm: confirm,\n}', []],
  // The regression this guard exists for: confirm dropped from the body.
  [
    'confirm dropped',
    '{\n  email,\n  password,\n}',
    ['password_confirm'],
  ],
  // A body that lost the password entirely is a different defect, same gate.
  // A body that sends ONLY the confirm field must report the password as missing.
  // This is the case that exposed a real weakness: with a plain substring test,
  // 'password_confirm' contains 'password' and the check passed. Strengthened to a
  // word-boundary match, which is what this assertion now pins.
  [
    'password field dropped, confirm present',
    '{\n  email,\n  password_confirm: confirm,\n}',
    ['password'],
  ],
  // THE TRAP, asserted rather than assumed: 'password_confirm' contains the
  // substring 'password', so a body with ONLY the confirm field still satisfies
  // the password assertion. This case documents that the two checks are not
  // independent, so a future reader does not delete the weaker one believing it
  // catches something the other does not.
  [
    'a body with neither field reports both',
    '{\n  email,\n}',
    ['password', 'password_confirm'],
  ],
  // An EMPTY body must not read as wired.
  ['an empty body is missing everything', '', ['password', 'password_confirm']],
];

/** Which of the two required fields a stringify body is missing.
 *
 * The password test is a WORD-BOUNDARY test on purpose. A plain substring test
 * cannot tell `password` from `password_confirm`, so a body that sent ONLY the
 * confirm field passed the password assertion. Measured 2026-10-23: the original
 * `body.includes('password')` returned true for `{ password_confirm: x }`.
 * `\bpassword\b` does not match inside `password_confirm` because `_` is a word
 * character, which is exactly the distinction the rule needs.
 */
function missingConfirmFields(body) {
  const out = [];
  if (!/\bpassword\b/.test(body)) out.push('password');
  if (!body.includes('password_confirm')) out.push('password_confirm');
  return out;
}

// The BFF routes the forms call today. Register and reset-password go
// through the auth BFF; set-password goes through the api BFF and is
// wired in TWO components (signup completion and the account view), so
// both are gated -- gating only one would let the other drop its
// confirm field silently.
const confirmTargets = [
  { file: 'SignupForm.tsx', endpoint: '/__oz/auth/register' },
  { file: 'SignupForm.tsx', endpoint: '/__oz/api/web/set-password' },
  { file: 'PasswordResetForm.tsx', endpoint: '/__oz/auth/reset-password' },
  { file: 'AccountView.tsx', endpoint: '/__oz/api/web/set-password' },
];

/** Problems with one component's confirm wiring for one endpoint.
 *
 * The endpoint appears in the fetch URL, before the body -- scan the
 * window that must contain the JSON.stringify payload.
 */
function checkConfirmWiring(text, file, endpoint) {
  if (!text.includes(endpoint)) {
    return [`CONFIRM: ${file} no longer references ${endpoint}`];
  }
  const start = text.indexOf(endpoint);
  const endpointWindow = text.slice(start, start + 900);
  const body = endpointWindow.match(/JSON\.stringify\(\s*\{([^}]*)\}\)/s);
  if (!body) {
    return [`CONFIRM: ${file} has no JSON.stringify body near ${endpoint}`];
  }
  // The SAME helper the self-test grades -- not an inline copy of it.
  return missingConfirmFields(body[1]).map(
    (field) => `CONFIRM: ${file} ${endpoint} body no longer sends ${field}`,
  );
}

// Wiring cases: [name, component text, file, endpoint, expected problems].
// These pin the BFF routes themselves, not just the field rule: a form
// that regressed to the legacy direct /api/v1/web/* route must NOT
// satisfy the gate, and a confirm dropped from a BFF body must red.
const WIRING_CASES = [
  [
    'BFF register wiring present',
    "bffFetch('/__oz/auth/register', { body: JSON.stringify({ email, password, password_confirm: confirm }) })",
    'SignupForm.tsx',
    '/__oz/auth/register',
    [],
  ],
  [
    'BFF reset-password wiring present',
    "bffFetch('/__oz/auth/reset-password', { body: JSON.stringify({ email, code, password, password_confirm: confirm }) })",
    'PasswordResetForm.tsx',
    '/__oz/auth/reset-password',
    [],
  ],
  [
    'BFF set-password wiring present',
    "bffFetch('/__oz/api/web/set-password', { body: JSON.stringify({ password, password_confirm: confirm }) })",
    'AccountView.tsx',
    '/__oz/api/web/set-password',
    [],
  ],
  [
    'confirm dropped from a BFF body reds',
    "bffFetch('/__oz/api/web/set-password', { body: JSON.stringify({ password }) })",
    'SignupForm.tsx',
    '/__oz/api/web/set-password',
    ['CONFIRM: SignupForm.tsx /__oz/api/web/set-password body no longer sends password_confirm'],
  ],
  [
    'legacy direct route does not satisfy the BFF gate',
    "fetch('/api/v1/web/register', { body: JSON.stringify({ email, password, password_confirm: confirm }) })",
    'SignupForm.tsx',
    '/__oz/auth/register',
    ['CONFIRM: SignupForm.tsx no longer references /__oz/auth/register'],
  ],
  [
    'BFF endpoint without a stringify body reds',
    "bffFetch('/__oz/auth/reset-password', { method: 'POST' })",
    'PasswordResetForm.tsx',
    '/__oz/auth/reset-password',
    ['CONFIRM: PasswordResetForm.tsx has no JSON.stringify body near /__oz/auth/reset-password'],
  ],
];

function selfTest() {
  const failures = [];
  for (const [name, body, expected] of CONFIRM_CASES) {
    const got = missingConfirmFields(body);
    if (got.join(',') !== expected.join(',')) {
      failures.push(`  ${name}: expected missing=${JSON.stringify(expected)}, got ${JSON.stringify(got)}`);
    }
  }
  // Pin the gated target list itself: the wiring cases below pass their
  // endpoint explicitly, so without this a target could drift back to a
  // legacy /api/v1/web/* route and every case would still pass.
  const expectedTargets = [
    'SignupForm.tsx /__oz/auth/register',
    'SignupForm.tsx /__oz/api/web/set-password',
    'PasswordResetForm.tsx /__oz/auth/reset-password',
    'AccountView.tsx /__oz/api/web/set-password',
  ];
  const gotTargets = confirmTargets.map(({ file, endpoint }) => `${file} ${endpoint}`);
  if (gotTargets.join(',') !== expectedTargets.join(',')) {
    failures.push(
      `  confirm targets: expected ${JSON.stringify(expectedTargets)}, got ${JSON.stringify(gotTargets)}`,
    );
  }
  for (const [name, text, file, endpoint, expected] of WIRING_CASES) {
    const got = checkConfirmWiring(text, file, endpoint);
    if (got.join(',') !== expected.join(',')) {
      failures.push(`  ${name}: expected problems=${JSON.stringify(expected)}, got ${JSON.stringify(got)}`);
    }
  }
  if (failures.length) {
    console.error('SELF-TEST WRONG:');
    for (const line of failures) console.error(line);
    return 2;
  }
  const total = CONFIRM_CASES.length + WIRING_CASES.length + 1;
  console.log(`SELF-TEST OK (${total} cases, no file read)`);
  return 0;
}

if (process.argv.includes('--self-test')) {
  process.exit(selfTest());
}

// Grade the rule before the tree: a substring test that stopped matching would
// report every flow as wired while the confirm field had been removed.
{
  const rc = selfTest();
  if (rc !== 0) {
    console.error('CONFIRM RULE WENT DEAF: not trusting the scan below.');
    process.exit(rc);
  }
}

const problems = [];

// ── 1. Policy constants ──────────────────────────────────────────────
const constChecks = [
  [fixture.minLength, passwordMinLen, 'minLength'],
  [fixture.maxBytes, passwordMaxBytes, 'maxBytes'],
  [fixture.minClasses, passwordMinClasses, 'minClasses'],
];
for (const [fixtureVal, moduleVal, name] of constChecks) {
  if (fixtureVal !== moduleVal) {
    problems.push(`POLICY: fixture ${name}=${fixtureVal} but passwordPolicy.ts exports ${moduleVal}`);
  }
}

// ── 1. Policy cases ─────────────────────────────────────────────────
if (!Array.isArray(fixture.cases) || fixture.cases.length === 0) {
  problems.push('POLICY: fixture has no cases array');
} else {
  for (const c of fixture.cases) {
    if (typeof c.password !== 'string') {
      problems.push(`POLICY: case missing password string: ${JSON.stringify(c)}`);
      continue;
    }
    const gotClasses = passwordClassCount(c.password);
    const gotValid = isStrongPassword(c.password);
    if (gotClasses !== c.classes) {
      problems.push(`POLICY: passwordClassCount(${JSON.stringify(c.password)}) = ${gotClasses}, fixture says ${c.classes}`);
    }
    if (gotValid !== c.valid) {
      problems.push(`POLICY: isStrongPassword(${JSON.stringify(c.password)}) = ${gotValid}, fixture says ${c.valid}`);
    }
  }
}

// ── 2. Confirm wiring ────────────────────────────────────────────────
// Each BFF endpoint's fetch body must carry BOTH password and
// password_confirm. The SAME checker the self-test grades -- not an
// inline copy of it.
for (const { file, endpoint } of confirmTargets) {
  const text = readFileSync(join(root, 'website', 'src', 'components', file), 'utf8');
  problems.push(...checkConfirmWiring(text, file, endpoint));
}

if (problems.length) {
  console.log(`password-policy check: ${problems.length} problem(s) — failing build:`);
  for (const p of problems) console.log('  ' + p);
  process.exit(1);
}
console.log(
  `password-policy check: OK (${fixture.cases.length} fixture cases match passwordPolicy.ts, ${confirmTargets.length} confirm wirings present)`,
);
