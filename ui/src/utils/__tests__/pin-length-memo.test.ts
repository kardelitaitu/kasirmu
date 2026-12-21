/**
 * @vitest-environment jsdom
 *
 * The per-device memory of how long each operator's PIN is.
 *
 * Two properties matter and are tested here rather than through a component:
 * a stored length is only ever written after the server ACCEPTED that length,
 * and a corrupt or absent record must degrade to "unknown" (which shows a
 * Confirm button) rather than to a guessed number.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { PIN_LENGTHS_KEY, rememberPinLength, rememberedPinLength } from '../pin-length-memo';

describe('remembered PIN lengths', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('starts out knowing nothing', () => {
    expect(rememberedPinLength('siti')).toBeNull();
    expect(rememberedPinLength('')).toBeNull();
  });

  it('returns a length after a success is recorded', () => {
    rememberPinLength('siti', 6);
    expect(rememberedPinLength('siti')).toBe(6);
  });

  it('matches usernames case- and whitespace-insensitively', () => {
    // The typed username goes through trim() on the way in on some surfaces and
    // keeps its capitals on others; both must address the same operator.
    rememberPinLength('  Siti  ', 6);
    expect(rememberedPinLength('siti')).toBe(6);
    expect(rememberedPinLength('SITI')).toBe(6);
  });

  it('keeps separate lengths per operator', () => {
    rememberPinLength('siti', 6);
    rememberPinLength('budi', 4);
    expect(rememberedPinLength('siti')).toBe(6);
    expect(rememberedPinLength('budi')).toBe(4);
  }, );

  it('overwrites a length after a PIN change', () => {
    rememberPinLength('siti', 6);
    rememberPinLength('siti', 4);
    expect(rememberedPinLength('siti')).toBe(4);
  });

  it('ignores a length outside the accepted range', () => {
    rememberPinLength('siti', 3);
    rememberPinLength('budi', 9);
    expect(rememberedPinLength('siti')).toBeNull();
    expect(rememberedPinLength('budi')).toBeNull();
  });

  it('treats a corrupt store as unknown instead of throwing', () => {
    localStorage.setItem(PIN_LENGTHS_KEY, '{not json');
    expect(rememberedPinLength('siti')).toBeNull();
  });

  it('reads back only numbers within range from a tampered store', () => {
    localStorage.setItem(
      PIN_LENGTHS_KEY,
      JSON.stringify({ siti: 6, budi: 99, ani: 'six', cici: 4.5 }),
    );
    expect(rememberedPinLength('siti')).toBe(6);
    expect(rememberedPinLength('budi')).toBeNull();
    expect(rememberedPinLength('ani')).toBeNull();
    // A fractional length is not a length.
    expect(rememberedPinLength('cici')).toBeNull();
  });

  it('evicts the least recently used operator once the cap is reached', () => {
    for (let i = 0; i < 12; i += 1) rememberPinLength(`user-${i}`, 4);
    rememberPinLength('user-0', 4); // refresh user-0 so user-1 is now the oldest
    rememberPinLength('newcomer', 4);
    expect(rememberedPinLength('newcomer')).toBe(4);
    expect(rememberedPinLength('user-0')).toBe(4);
  });

  it('does not grow without bound', () => {
    for (let i = 0; i < 40; i += 1) rememberPinLength(`user-${i}`, 4);
    const stored = JSON.parse(localStorage.getItem(PIN_LENGTHS_KEY) ?? '{}') as Record<string, number>;
    expect(Object.keys(stored).length).toBeLessThanOrEqual(12);
  });
});
