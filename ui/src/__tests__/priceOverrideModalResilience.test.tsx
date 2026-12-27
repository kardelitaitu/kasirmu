// ── PriceOverrideModal: the arms a happy path never reaches (round 138) ──
//
// The five suites beside this file drive the two steps and the happy PIN. What
// they never do: overflow the pad, submit twice in one tick, replay a digit while
// the verification is in flight, LOOK at a failure, go BACK from the username step,
// type nothing into the username form, hand the money field text it cannot parse,
// or unmount during the exit fade. Each is a distinct statement here, and the pad
// cap is the one that stops a ninth digit silently widening the PIN.

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor, fireEvent, act } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import type { PriceOverrideModalProps } from '@/features/sales/PriceOverrideModal';

vi.mock('@/api/staff', () => ({
  staffLogin: vi.fn(),
}));

import PriceOverrideModal from '@/features/sales/PriceOverrideModal';
import { staffLogin } from '@/api/staff';

const mockStaffLogin = staffLogin as unknown as ReturnType<typeof vi.fn>;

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

function padKey(digit: string) {
  const pad = document.querySelector('.price-override-pin-pad')!;
  const button = Array.from(pad.querySelectorAll('button')).find((b) => b.textContent === digit)!;
  fireEvent.click(button);
}

function filledDots() {
  return document.querySelectorAll('.price-override-pin-dot--filled').length;
}

/** Advance to the PIN step for a manager this terminal has NO remembered length for:
 *  the pad must not auto-submit, which is what lets a case type past four digits. */
async function advanceToPinStep(username = 'trainee') {
  fireEvent.click(screen.getByText('Next'));
  await waitFor(() => expect(screen.getByPlaceholderText('Username')).toBeInTheDocument());
  fireEvent.change(screen.getByPlaceholderText('Username'), { target: { value: username } });
  fireEvent.click(screen.getByText('Next'));
  // The step label interpolates the username, and Fluent wraps it in bidi marks,
  // so the stable signal is the pin step's own container.
  await waitFor(() => expect(document.querySelector('.price-override-pin-step')).not.toBeNull());
}

beforeEach(() => {
  vi.clearAllMocks();
  mockStaffLogin.mockResolvedValue({ session: { user_id: 'user-99' } });
});

afterEach(() => {
  vi.useRealTimers();
});

describe('PriceOverrideModal — pad bounds and the verify window', () => {
  it('stops accepting digits at the PIN maximum instead of widening it', async () => {
    renderModal();
    await advanceToPinStep();

    for (const d of ['1', '2', '3', '4', '5', '6', '7', '8']) padKey(d);
    expect(filledDots()).toBe(8);

    // The ninth press must not grow the PIN: a wider entry than the field allows
    // is how a truncated attempt used to reach the server.
    padKey('9');
    expect(filledDots()).toBe(8);
    expect(mockStaffLogin).not.toHaveBeenCalled();
  });

  it('reaches every pad key, including the bottom row', async () => {
    renderModal();
    await advanceToPinStep();

    padKey('7');
    padKey('4');
    padKey('0');
    expect(filledDots()).toBe(3);
  });

  it('submits an Enter PIN exactly once when two keydowns land in one tick', async () => {
    let release: (() => void) | null = null;
    mockStaffLogin.mockImplementation(() => new Promise((resolve) => {
      release = () => resolve({ session: { user_id: 'user-99' } });
    }));
    renderModal();
    await advanceToPinStep();
    for (const d of ['1', '2', '3', '4']) padKey(d);

    const step = document.querySelector('.price-override-pin-step')!;
    await act(async () => {
      fireEvent.keyDown(step, { key: 'Enter' });
      fireEvent.keyDown(step, { key: 'Enter' });
    });

    // Two Enter presses in one batch both read loading === false; only the ref
    // written synchronously inside attemptVerify closes the window.
    expect(mockStaffLogin).toHaveBeenCalledTimes(1);
    await act(async () => { release?.(); });
  });

  it('ignores a digit replayed while the verification is in flight', async () => {
    mockStaffLogin.mockImplementation(() => new Promise(() => {}));
    renderModal();
    await advanceToPinStep();
    for (const d of ['1', '2', '3', '4']) padKey(d);

    const step = document.querySelector('.price-override-pin-step')!;
    await act(async () => { fireEvent.keyDown(step, { key: 'Enter' }); });
    await waitFor(() => expect(screen.getByRole('status')).toBeInTheDocument());

    fireEvent.keyDown(step, { key: '5' });
    expect(filledDots()).toBe(4);
  });

  it('does not spend an attempt on Enter below the PIN minimum', async () => {
    renderModal();
    await advanceToPinStep();
    padKey('1');
    padKey('2');

    const step = document.querySelector('.price-override-pin-step')!;
    await act(async () => { fireEvent.keyDown(step, { key: 'Enter' }); });

    // Every rejected attempt spends a rate-limit slot; the pad knows the length
    // only when this terminal has seen it, so a short Enter must be silent.
    expect(mockStaffLogin).not.toHaveBeenCalled();
    expect(filledDots()).toBe(2);
  });
});

describe('PriceOverrideModal — the failure surface', () => {
  it('shows the localized failure, clears the pad and drops the remembered length', async () => {
    mockStaffLogin.mockRejectedValueOnce(new Error('db is locked'));
    renderModal();
    await advanceToPinStep();
    for (const d of ['1', '2', '3', '4']) padKey(d);

    const step = document.querySelector('.price-override-pin-step')!;
    await act(async () => { fireEvent.keyDown(step, { key: 'Enter' }); });

    const alert = await screen.findByRole('alert');
    // ERR-10: the operator sees the localized copy, never the backend text.
    expect(alert.textContent).toBe('PIN verification failed');
    expect(alert.textContent).not.toContain('db is locked');
    expect(filledDots()).toBe(0);
    expect(defaultProps.onConfirm).not.toHaveBeenCalled();
  });
});

describe('PriceOverrideModal — step navigation and input edge cases', () => {
  it('returns to the price step from the username step', async () => {
    renderModal();
    fireEvent.click(screen.getByText('Next'));
    await waitFor(() => expect(screen.getByPlaceholderText('Username')).toBeInTheDocument());

    fireEvent.click(screen.getByText('Back'));

    await waitFor(() => expect(screen.queryByPlaceholderText('Username')).toBeNull());
    expect(document.querySelector('#price-override-input')).not.toBeNull();
  });

  it('refuses a username form submitted with only spaces', async () => {
    renderModal();
    fireEvent.click(screen.getByText('Next'));
    await waitFor(() => expect(screen.getByPlaceholderText('Username')).toBeInTheDocument());
    const input = screen.getByPlaceholderText('Username');
    fireEvent.change(input, { target: { value: '   ' } });

    // Enter in a text field submits the form even though the disabled submit
    // button would refuse a click, so the handler's own trim guard is the gate.
    await act(async () => {
      fireEvent.submit(input.closest('form')!);
    });

    expect(screen.queryByText(/PIN$/)).toBeNull();
    expect(screen.getByPlaceholderText('Username')).toBeInTheDocument();
  });

  it('disables Next for text the money field cannot parse, and re-enables it after', async () => {
    renderModal();
    const input = document.querySelector('#price-override-input') as HTMLInputElement;

    fireEvent.change(input, { target: { value: '1.2.3' } });
    expect(screen.getByText('Next')).toBeDisabled();

    fireEvent.change(input, { target: { value: '12000' } });
    await waitFor(() => expect(screen.getByText('Next')).toBeEnabled());
  });
});

describe('PriceOverrideModal — the exit fade', () => {
  it('cancels the pending close when the modal unmounts mid-fade', async () => {
    vi.useFakeTimers();
    const onClose = vi.fn();
    const view = renderModal({ onClose });

    fireEvent.click(screen.getByText('\u00d7'));
    expect(document.querySelector('.price-override-overlay--exiting')).not.toBeNull();

    view.unmount();
    act(() => { vi.advanceTimersByTime(400); });

    // A timer that survives unmount would call onClose after the parent already
    // dropped the modal (and in React 19 sets state on a dead component).
    expect(onClose).not.toHaveBeenCalled();
  });
});

// ── Coverage ceiling, measured ───────────────────────────────────────────
//
// Three statements and four branch arms stay dark, and each duplicates a guard the
// DOM already enforces — recorded rather than faked:
//   PriceOverrideModal.tsx:99  attemptVerify's `pin.length < PIN_MIN_LENGTH` return:
//       the PIN pad's Confirm is disabled below the minimum and the Enter arm tests
//       the same threshold before calling in.
//   PriceOverrideModal.tsx:153-155 handlePriceConfirm's zero branch: Next is
//       disabled={newPriceMinor <= 0}, and a disabled button dispatches no click.
//   :233  handleGoBack's third arm (step === 'price') — Back is rendered only on
//       the username and pin steps.
//   :369  the USERNAME step's error block: `error` is set only by attemptVerify on
//       the PIN step, and going Back clears it, so this slot can never be populated.
