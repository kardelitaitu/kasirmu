/**
 * @vitest-environment node
 */
// ── Behaviour tests for local-payment.ts ───────────────────────────
//
// Specta money slice 1 (2026-12-25): generated bindings own the wire
// shape. The wrapper's one behaviour is normalization — Rust sends
// `railCode` / `isEnabled`, UI consumers use `rail_code` /
// `is_enabled` — pinned here so the translation cannot silently drop
// or rename a field again.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  getLocalPaymentMethodsScoped,
  setLocalPaymentMethodsScoped,
  writeStaticQrPayload,
} from '@/api/local-payment';

const wireRail = {
  railCode: 'qris',
  label: 'QRIS',
  isEnabled: false,
  scope: 'legal_entity',
  parameters: '{"static_qr_payload":"x"}',
};

describe('local-payment.ts wrapper behaviour', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('normalizes generated camelCase rails to the UI shape', async () => {
    mockInvoke.mockResolvedValue([wireRail]);
    await expect(getLocalPaymentMethodsScoped('tok', 'loc-1')).resolves.toEqual([
      {
        rail_code: 'qris',
        label: 'QRIS',
        is_enabled: false,
        scope: 'legal_entity',
        parameters: '{"static_qr_payload":"x"}',
      },
    ]);
    expect(mockInvoke).toHaveBeenCalledWith('get_local_payment_methods_scoped', {
      locationId: 'loc-1',
      sessionToken: 'tok',
    });
  });

  it('set forwards snake_case rail args and normalizes the read-back', async () => {
    mockInvoke.mockResolvedValue([{ ...wireRail, scope: 'location', isEnabled: true }]);
    const rows = await setLocalPaymentMethodsScoped('tok', 'loc-1', [
      { rail_code: 'qris', label: 'QRIS', is_enabled: true, parameters: '{}' },
    ]);
    expect(rows[0]).toMatchObject({ rail_code: 'qris', is_enabled: true, scope: 'location' });
    expect(mockInvoke).toHaveBeenCalledWith('set_local_payment_methods_scoped', {
      locationId: 'loc-1',
      rails: [{ rail_code: 'qris', label: 'QRIS', is_enabled: true, parameters: '{}' }],
      sessionToken: 'tok',
    });
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('permission denied'));
    await expect(getLocalPaymentMethodsScoped('tok', 'loc-1')).rejects.toThrow(
      'permission denied',
    );
  });

  it('refuses to rewrite a parameters bag that is not a JSON object', () => {
    // writeStaticQrPayload only repairs a bag it can read; a scalar or array
    // payload is handed back untouched so the backend rejects it rather than
    // the UI silently replacing whatever the operator stored.
    expect(writeStaticQrPayload('"just a string"', 'qr-1')).toBe('"just a string"');
    expect(writeStaticQrPayload('123', 'qr-1')).toBe('123');
    expect(writeStaticQrPayload('[1,2]', 'qr-1')).toBe('[1,2]');
  });
});
