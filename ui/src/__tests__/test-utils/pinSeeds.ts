/**
 * Test-side seeding of the remembered PIN length.
 *
 * Several suites drive a 4-digit PIN through a pad that now auto-submits only at
 * a length this device has already seen succeed. Those tests are about what
 * happens AFTER the pad decides to submit, not about the decision, so they seed
 * the memo instead of re-deriving it per file.
 *
 * Only suites that WANT auto-submit should call this. A test that asserts the
 * pad does not guess must leave the memo empty — which is the production default
 * for a terminal that has never paired with that account.
 */

import { rememberPinLength } from '@/utils/pin-length-memo';

/**
 * Teach the device that `username` signs in with a 4-digit PIN.
 *
 * Intended for `beforeEach`, after `localStorage.clear()`, so the seed cannot
 * leak from a previous test in the same file.
 */
export function seedFourDigitPin(username: string): void {
  rememberPinLength(username, 4);
}
