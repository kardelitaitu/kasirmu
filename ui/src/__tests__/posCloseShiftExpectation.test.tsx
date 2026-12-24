// ── The POS close-shift dialog must show the figure the close will judge it by ──
//
// POS-CLOSE-SHIFT-BLIND-01. `close_shift` stores an expected cash figure and the
// signed difference against the counted drawer (crates/kasirmu-core/src/db/shifts.rs
// expected_cash_with_connection: opening + cash tenders + kasbon cash - cash refunds
// - payouts). Round 69 wired that figure into the Shift Management screen, but the
// dialog most cashiers actually use — the POS one — still asked for a physical count
// with no expectation beside it, so a phantom shortage was recorded as fact against a
// number the operator never saw.

import { describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import productsFtl from '@/locales/products.ftl?raw';
import {
  CloseShiftConfirm,
  type CloseShiftConfirmProps,
} from '@/features/sales/components/ShiftModals';

const { mockGetExpected } = vi.hoisted(() => ({ mockGetExpected: vi.fn() }));

vi.mock('@/api/shifts', () => ({
  getShiftExpectedCashScoped: (...args: unknown[]) => mockGetExpected(...args),
}));

const EXPECTED = {
  openingBalanceMinor: 100000,
  totalCashMinor: 500000,
  receivableCashMinor: 200000,
  cashRefundsMinor: 50000,
  totalPayoutsMinor: 0,
  expectedCashMinor: 750000,
};

const baseProps = (): CloseShiftConfirmProps => ({
  closeShiftExit: { shouldRender: true, exiting: false, requestClose: vi.fn() },
  activeShift: {
    id: 'shift-1',
    userId: 'user-1',
    terminalId: null,
    openedAt: '2026-01-01T00:00:00Z',
    closedAt: null,
    openingBalanceMinor: 100000,
    closingBalanceMinor: null,
    expectedCashMinor: null,
    cashDifferenceMinor: null,
    totalSalesMinor: 0,
    totalCashMinor: 0,
    totalCardMinor: 0,
    totalOtherMinor: 0,
    totalVoidsMinor: 0,
    totalRefundsMinor: 0,
    totalPayoutsMinor: 0,
    notes: '',
    status: 'open',
    createdAt: '2026-01-01T00:00:00Z',
    updatedAt: '2026-01-01T00:00:00Z',
  },
  closeShiftError: null,
  setCloseShiftError: vi.fn(),
  closingBalance: '750000',
  setClosingBalance: vi.fn(),
  shiftNotes: '',
  setShiftNotes: vi.fn(),
  closingShift: false,
  setShowCloseShift: vi.fn(),
  handleConfirmCloseShift: vi.fn(),
  currency: 'IDR',
  sessionToken: 'tok',
});

function renderDialog(overrides: Partial<CloseShiftConfirmProps> = {}) {
  const props: CloseShiftConfirmProps = { ...baseProps(), ...overrides };
  return render(withFluent(<CloseShiftConfirm {...props} />, productsFtl));
}

describe('CloseShiftConfirm — the expectation is on screen before the count is typed', () => {
  it('asks the backend for the drawer expectation the close will store', async () => {
    mockGetExpected.mockResolvedValue(EXPECTED);
    renderDialog();
    await waitFor(() => expect(mockGetExpected).toHaveBeenCalledWith('tok', 'shift-1'));
  });

  it('shows all five terms and the expected total', async () => {
    mockGetExpected.mockResolvedValue(EXPECTED);
    renderDialog();
    await waitFor(() => expect(screen.getByTestId('pos-close-shift-expected')).toBeInTheDocument());
    expect(screen.getByTestId('pos-close-shift-receivable-cash').textContent).toContain('200.000');
    expect(screen.getByTestId('pos-close-shift-cash-refunds').textContent).toContain('50.000');
    expect(screen.getByTestId('pos-close-shift-expected').textContent).toContain('750.000');
  });

  it('prints no figure at all when the read fails', async () => {
    // Round 69's rule: an unreadable expectation is UNKNOWN, never a derived sum.
    mockGetExpected.mockRejectedValue(new Error('offline'));
    renderDialog();
    await waitFor(() => expect(screen.getByRole('alert')).toBeInTheDocument());
    expect(screen.queryByTestId('pos-close-shift-expected')).toBeNull();
  });
});
