// ── PriceOverrideModal interaction tests ──────────────────────────
//
// Covers: price step navigation, username/PIN flow, PIN digit entry,
// error handling, loading state.
// Uses fireEvent for navigation clicks (Next, Back, Cancel, digit keys,
// Clear, ⌫) and fireEvent.change for username form field.
// 11 tests (4 sync render tests moved to PriceOverrideModalSync.test.tsx).

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, waitFor, fireEvent } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import { seedFourDigitPin } from './test-utils/pinSeeds';
import { rememberPinLength } from '@/utils/pin-length-memo';
import salesFtl from '@/locales/sales.ftl?raw';
import type { PriceOverrideModalProps } from '@/features/sales/PriceOverrideModal';

vi.mock('@/api/staff', () => ({
  staffLogin: vi.fn(),
}));

import PriceOverrideModal from '@/features/sales/PriceOverrideModal';
import { staffLogin } from '@/api/staff';

const mockStaffLogin = staffLogin as ReturnType<typeof vi.fn>;

const defaultProps: PriceOverrideModalProps = {
  open: true,
  lineDescription: 'Widget x 2',
  currentPrice: { minor_units: 50000, currency: 'IDR' },
  onConfirm: vi.fn().mockResolvedValue(undefined),
  onClose: vi.fn(),
};

function renderModal(props: Partial<PriceOverrideModalProps> = {}) {
  return render(withFluent(<PriceOverrideModal {...defaultProps} {...props} />, salesFtl));
}

// ── Navigation helpers (fireEvent ~1ms vs userEvent ~60ms) ────────

function clickNext() {
  fireEvent.click(screen.getByText('Next'));
}

function clickBack() {
  fireEvent.click(screen.getByText('Back'));
}

function clickCancel() {
  fireEvent.click(screen.getByText('Cancel'));
}

function typeUsername(value: string) {
  const input = screen.getByPlaceholderText('Username');
  fireEvent.change(input, { target: { value } });
}

function typePin(digits: string) {
  for (const d of digits) {
    fireEvent.click(screen.getByText(d));
  }
}

/** Navigate from price step → username step → PIN step. */
function advanceToPinStep(username = 'manager') {
  clickNext();                                           // price → username
  const input = screen.getByPlaceholderText('Username'); // sync after fireEvent.click
  expect(input).toBeInTheDocument();
  typeUsername(username);
  clickNext();                                           // username → PIN (form submit)
  expect(screen.getByText('Enter manager PIN')).toBeInTheDocument(); // sync
}

describe('PriceOverrideModal', () => {

  // This device already knows the manager's PIN is 4 digits, which is what lets the
  // pad auto-submit here. The guessing rule has its own test elsewhere.
  beforeEach(() => { seedFourDigitPin('manager'); });
  // ── Price step navigation ──────────────────────────────────────

  it('closes modal when Cancel is clicked on price step', async () => {
    renderModal();
    clickCancel();
    // handleClose uses setTimeout(ANIM_MS), so onClose fires after the timer.
    await waitFor(() => {
      expect(defaultProps.onClose).toHaveBeenCalled();
    });
  });

  it('advances to username step when Next is clicked with valid price', () => {
    renderModal();
    clickNext();
    expect(screen.getByPlaceholderText('Username')).toBeInTheDocument();
    expect(screen.getByText('Enter manager username')).toBeInTheDocument();
  });

  it('disables username Next when username is empty', () => {
    renderModal();
    clickNext();
    expect(screen.getByPlaceholderText('Username')).toBeInTheDocument();

    const nextBtns = screen.getAllByText('Next');
    expect(nextBtns[nextBtns.length - 1]).toBeDisabled();
  });

  it('goes back to price step when Back is clicked', () => {
    renderModal();
    clickNext();
    expect(screen.getByPlaceholderText('Username')).toBeInTheDocument();

    clickBack();
    expect(screen.getByText('Current price')).toBeInTheDocument();
  });

  // ── PIN step ───────────────────────────────────────────────────

  it('advances to PIN step after entering username', () => {
    renderModal();
    advanceToPinStep();
  });

  it('fills PIN dots when digits are pressed', () => {
    renderModal();
    advanceToPinStep();
    typePin('123');

    const filledDots = document.querySelectorAll('.price-override-pin-dot--filled');
    expect(filledDots.length).toBe(3);
  });

  it('reports PIN progress as a labelled progressbar (axe aria-prohibited-attr)', () => {
    renderModal();
    advanceToPinStep();

    const dots = screen.getByRole('progressbar');
    expect(dots).toHaveClass('price-override-pin-dots');
    expect(dots).toHaveAttribute('aria-label', 'PIN entry: 0 of 4 digits');
    expect(dots).toHaveAttribute('aria-valuenow', '0');
    expect(dots).toHaveAttribute('aria-valuemax', '4');

    typePin('12');
    expect(dots).toHaveAttribute('aria-label', 'PIN entry: 2 of 4 digits');
    expect(dots).toHaveAttribute('aria-valuenow', '2');
  });

  it('keeps the dialog action rows out of the contentinfo landmark', () => {
    renderModal();
    expect(document.querySelectorAll('footer')).toHaveLength(0);
    clickNext();
    expect(document.querySelectorAll('footer')).toHaveLength(0);
    typeUsername('manager');
    clickNext();
    expect(document.querySelectorAll('footer')).toHaveLength(0);
    expect(document.querySelectorAll('.price-override-actions')).toHaveLength(1);
  });

  it('calls onConfirm when PIN reaches 4 digits and login succeeds', async () => {
    mockStaffLogin.mockResolvedValue({ session: { user_id: 'user-99' } });
    renderModal();
    advanceToPinStep();
    typePin('1234');

    await waitFor(() => {
      expect(mockStaffLogin).toHaveBeenCalledWith({ username: 'manager', pin: '1234' });
      expect(defaultProps.onConfirm).toHaveBeenCalledWith(50000, 'user-99');
    });
  });

  it('shows error when PIN login fails', async () => {
    mockStaffLogin.mockRejectedValue(new Error('Invalid PIN'));
    renderModal();
    advanceToPinStep();
    typePin('1234');

    await waitFor(() => {
      expect(screen.getByRole('alert')).toBeInTheDocument();
      expect(screen.getByText('PIN verification failed')).toBeInTheDocument();
    });
  });

  it('clears PIN with Clear button', () => {
    renderModal();
    advanceToPinStep();
    typePin('12');
    expect(document.querySelectorAll('.price-override-pin-dot--filled').length).toBe(2);

    fireEvent.click(screen.getByText('Clear'));
    expect(document.querySelectorAll('.price-override-pin-dot--filled').length).toBe(0);
  });

  it('removes last digit with backspace', () => {
    renderModal();
    advanceToPinStep();
    typePin('12');
    expect(document.querySelectorAll('.price-override-pin-dot--filled').length).toBe(2);

    fireEvent.click(screen.getByRole('button', { name: /backspace/i }));
    expect(document.querySelectorAll('.price-override-pin-dot--filled').length).toBe(1);
  });

  it('shows verifying status while login is in progress', async () => {
    mockStaffLogin.mockReturnValue(new Promise(() => {})); // never resolves
    renderModal();
    advanceToPinStep();
    typePin('123456');

    await waitFor(() => {
      // The PIN dots are now a progressbar, so the verifying line is the only
      // status region: assert it by text and role rather than getByRole alone.
      expect(screen.getByText('Verifying\u2026')).toHaveAttribute('role', 'status'); // \u2026 = …
    });
  });

  // ── The remembered PIN length ─────────────────────────────────────
  //
  // The pad used to stop at four digits and submit there, so a manager whose PIN
  // is six digits could never approve an override: the fifth digit was refused,
  // four were sent, and every attempt spent a rate-limit point. The rule is
  // "submit only at a length this device has seen succeed", plus an explicit
  // Confirm button whenever it has not.

  it('submits a six-digit PIN whole once this device knows the length', async () => {
    rememberPinLength('manager', 6);
    mockStaffLogin.mockResolvedValue({ session: { user_id: 'u-6' } });
    renderModal();
    advanceToPinStep();

    typePin('12345');
    // Five digits is not the remembered length, so nothing has been sent yet.
    expect(mockStaffLogin).not.toHaveBeenCalled();

    typePin('6');
    await waitFor(() => {
      expect(mockStaffLogin).toHaveBeenCalledWith({ username: 'manager', pin: '123456' });
    });
    expect(mockStaffLogin).toHaveBeenCalledTimes(1);
  });

  it('waits for Confirm at an unproven length instead of guessing four', async () => {
    mockStaffLogin.mockResolvedValue({ session: { user_id: 'u-x' } });
    renderModal();
    advanceToPinStep('untried-manager');

    typePin('1234');
    expect(mockStaffLogin).not.toHaveBeenCalled();

    const confirm = screen.getByTestId('price-override-confirm');
    expect(confirm).toBeEnabled();
    fireEvent.click(confirm);

    await waitFor(() => {
      expect(mockStaffLogin).toHaveBeenCalledWith({ username: 'untried-manager', pin: '1234' });
    });
  });

  it('drops a stale hint after one rejection, then submits by Confirm', async () => {
    // The manager's PIN grew to six digits while this terminal still remembers
    // four. One attempt is spent at the stale length — a rejection is the only
    // thing that can reveal the hint is old — and from then on the button decides.
    rememberPinLength('manager', 4);
    mockStaffLogin.mockRejectedValueOnce(new Error('Invalid PIN'));
    mockStaffLogin.mockResolvedValueOnce({ session: { user_id: 'u-6' } });
    renderModal();
    advanceToPinStep();

    typePin('1234');
    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(1));

    await waitFor(() => {
      expect(document.querySelectorAll('.price-override-pin-dot--filled').length).toBe(0);
    });
    typePin('123456');
    expect(mockStaffLogin).toHaveBeenCalledTimes(1);
    expect(document.querySelectorAll('.price-override-pin-dot').length).toBeGreaterThanOrEqual(6);

    fireEvent.click(screen.getByTestId('price-override-confirm'));
    await waitFor(() => {
      expect(mockStaffLogin).toHaveBeenLastCalledWith({ username: 'manager', pin: '123456' });
    });
  });
});
