/**
 * @vitest-environment jsdom
 *
 * The rules that decide when a PIN pad may submit itself.
 *
 * Every one of these exists because four pads agreed on the number 4 while the
 * create form accepted 4-8 digits: a six-digit operator typed four, the pad
 * submitted at four, and the server rejected a PIN that was never finished.
 * The rule now comes from this module so the four pads cannot drift apart again.
 */
import { describe, expect, it } from 'vitest';
import {
  PIN_MAX_LENGTH,
  PIN_MIN_LENGTH,
  pinDotCount,
  pinOutgrewExpectation,
  shouldAutoSubmit,
} from '../pin-length';

describe('PIN length rules', () => {
  it('accepts 4 to 8 digits, matching the create form', () => {
    expect(PIN_MIN_LENGTH).toBe(4);
    expect(PIN_MAX_LENGTH).toBe(8);
    expect(PIN_MAX_LENGTH).toBeGreaterThan(PIN_MIN_LENGTH);
  });

  describe('shouldAutoSubmit', () => {
    it('never submits without a remembered length', () => {
      // The first sign-in for an operator on this device. Guessing here spends a
      // rate-limit attempt on a PIN the pad cannot know is finished.
      for (let entered = 0; entered <= PIN_MAX_LENGTH; entered += 1) {
        expect(shouldAutoSubmit(entered, null)).toBe(false);
      }
    });

    it('submits exactly at the remembered length', () => {
      expect(shouldAutoSubmit(6, 6)).toBe(true);
      expect(shouldAutoSubmit(4, 4)).toBe(true);
    });

    it('does not submit below the remembered length', () => {
      // A six-digit PIN with four typed must NOT be sent: that is the bug.
      expect(shouldAutoSubmit(4, 6)).toBe(false);
      expect(shouldAutoSubmit(5, 6)).toBe(false);
    });

    it('does not submit past the remembered length', () => {
      // Typing beyond the hint means the PIN changed; a seven-digit entry against
      // a remembered six is not an answer, so the button decides.
      expect(shouldAutoSubmit(7, 6)).toBe(false);
    });
  });

  describe('pinDotCount', () => {
    it('shows the minimum when nothing is known and nothing is typed', () => {
      expect(pinDotCount(0, null)).toBe(PIN_MIN_LENGTH);
    });

    it('grows one dot per digit when the length is unknown', () => {
      expect(pinDotCount(1, null)).toBe(PIN_MIN_LENGTH);
      expect(pinDotCount(6, null)).toBe(6);
      expect(pinDotCount(PIN_MAX_LENGTH, null)).toBe(PIN_MAX_LENGTH);
    });

    it('trusts the remembered length for an untouched pad', () => {
      expect(pinDotCount(0, 6)).toBe(6);
    });

    it('never shows fewer dots than were typed', () => {
      // The '4 of 4' a six-digit owner saw while typing their fifth digit: the
      // label and the row must both follow the entry past a stale hint.
      expect(pinDotCount(5, 4)).toBe(5);
      expect(pinDotCount(PIN_MAX_LENGTH, 4)).toBe(PIN_MAX_LENGTH);
    });
  });

  describe('pinOutgrewExpectation', () => {
    it('is true only when the entry passes a known length', () => {
      expect(pinOutgrewExpectation(5, 4)).toBe(true);
      expect(pinOutgrewExpectation(4, 4)).toBe(false);
      expect(pinOutgrewExpectation(3, 4)).toBe(false);
      expect(pinOutgrewExpectation(9, null)).toBe(false);
    });
  });
});
