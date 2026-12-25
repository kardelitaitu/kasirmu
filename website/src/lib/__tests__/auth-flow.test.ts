import { describe, expect, it, vi } from 'vitest';
import { labelMap } from '../../i18n';
import { AUTH_FLOW_LABELS, authQuerySuffix, authReturnTarget, googleStartHref, localizedServerError } from '../auth-flow';

const id = labelMap('id', [...AUTH_FLOW_LABELS, 'login.errorSend', 'signup.errorRegister']);

describe('localizedServerError', () => {
  it('maps known licence-server messages to localized copy', () => {
    expect(localizedServerError(id, 400, 'invalid or expired code', 'login.errorSend')).toBe(
      'Kode tidak valid atau kedaluwarsa. Silakan coba lagi.',
    );
    expect(localizedServerError(id, 409, 'an account with this email already exists', 'signup.errorRegister')).toContain('sudah terdaftar');
    expect(localizedServerError(id, 423, 'too many failed attempts — try again in 30 seconds', 'login.errorSend')).toContain('Demi keamanan');
  });

  it('status classes win, unknown text falls back and logs detail', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    expect(localizedServerError(id, 429, 'whatever', 'login.errorSend')).toContain('Demi keamanan');
    expect(localizedServerError(id, 500, 'internal melted', 'login.errorSend')).toBe(
      'Tidak dapat mengirim kode. Silakan coba lagi nanti.',
    );
    expect(warn.mock.calls.flat().join(' ')).toContain('internal melted');
    warn.mockRestore();
  });
});

describe('auth return target', () => {
  it('preserves next plus tier/bundle hints', () => {
    expect(authReturnTarget('id', '?next=/id/pricing&tier=pro&bundle=restaurant_starter')).toBe(
      '/id/pricing?tier=pro&bundle=restaurant_starter',
    );
  });

  it('rejects external next and malformed hints', () => {
    expect(authReturnTarget('en', '?next=https://evil.com&tier=pro;drop')).toBe('/en/account');
    expect(authReturnTarget('en', '?next=//evil.com')).toBe('/en/account');
  });

  it('google href encodes the target; cross-link suffix drops invalid next', () => {
    const href = googleStartHref('https://license.test', 'id', '?next=/id/pricing&tier=pro');
    expect(new URL(href).searchParams.get('next')).toBe('/id/pricing?tier=pro');
    expect(authQuerySuffix('?next=/id/pricing&tier=pro')).toBe('?next=%2Fid%2Fpricing&tier=pro');
    expect(authQuerySuffix('?next=https://evil.com&tier=pro')).toBe('?tier=pro');
  });
});
