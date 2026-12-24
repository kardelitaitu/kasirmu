// ── PriceOverrideModal currency units ────────────────────────────────
//
// The price step renders the CURRENT price through `formatMoney` (major units:
// "$ 15,00" for USD) and originally bound the NEW price straight to
// `currentPrice.minor_units`-scale integers. Every existing test in this folder
// uses IDR, whose minor-unit exponent is 0, so the two units coincide there and
// the mismatch is invisible. For USD/EUR/KWD they do not:
//
//   current price shown ......... $ 15,00   (1500 minor)
//   price field prefilled ....... "1500"    (minor units)
//
// so a cashier who types the price the way every other screen shows it — "12.50"
// for twelve fifty — either cannot (the input is integer-only by handler) or
// books $12.50 as 12.50 MINOR = one cent. These cases pin the currency's own
// units on both sides of the step.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import { seedFourDigitPin } from './test-utils/pinSeeds';
import salesFtl from '@/locales/sales.ftl?raw';
import type { PriceOverrideModalProps } from '@/features/sales/PriceOverrideModal';

vi.mock('@/api/staff', () => ({
  staffLogin: vi.fn(),
}));

import PriceOverrideModal from '@/features/sales/PriceOverrideModal';
import { staffLogin } from '@/api/staff';

const mockStaffLogin = staffLogin as ReturnType<typeof vi.fn>;

/** $15.00 — a currency with a two-digit minor-unit exponent. */
const usdProps: PriceOverrideModalProps = {
  open: true,
  lineDescription: 'Widget x 2',
  currentPrice: { minor_units: 1500, currency: 'USD' },
  onConfirm: vi.fn().mockResolvedValue(undefined),
  onClose: vi.fn(),
};

function renderModal(props: Partial<PriceOverrideModalProps> = {}) {
  return render(withFluent(<PriceOverrideModal {...usdProps} {...props} />, salesFtl));
}

function priceInput(): HTMLInputElement {
  return screen.getByLabelText('Enter new price') as HTMLInputElement;
}

function typePrice(value: string) {
  fireEvent.change(priceInput(), { target: { value } });
}

describe('PriceOverrideModal — the price field speaks the currency, not raw minor units', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockStaffLogin.mockResolvedValue({ session: { user_id: 'u-manager' } });
    seedFourDigitPin('manager');
  });

  it('prefills the field with the same amount the current price shows', () => {
    renderModal();
    // The current price is formatted money — major units, two decimals for USD.
    expect(screen.getByText(/15[,.]00/)).toBeInTheDocument();
    // ...so the editable field beside it must hold the SAME amount. It held
    // "1500" (minor units) — the number that reads as one thousand five hundred
    // to the operator looking at "$ 15,00".
    expect(priceInput().value).toBe('15');
  });

  it('applies a decimal price in major units, not its digits as minor units', async () => {
    renderModal();
    typePrice('12.50');
    fireEvent.click(screen.getByText('Next'));
    fireEvent.change(screen.getByPlaceholderText('Username'), { target: { value: 'manager' } });
    fireEvent.click(screen.getByText('Next'));
    // 4-digit PIN, remembered length -> the pad auto-submits at the fourth digit.
    for (const d of '1234') fireEvent.click(screen.getByText(d));
    await waitFor(() => {
      expect(usdProps.onConfirm).toHaveBeenCalledWith(1250, 'u-manager');
    });
  });

  it('refuses a price above ten times the current price in the same units', () => {
    renderModal();
    // 200.00 USD is 20000 minor, above the 15000 ceiling — and "200" must be read
    // as two hundred dollars, not as 200 minor units (2.00 USD, which is under
    // the ceiling and was silently accepted).
    typePrice('200');
    fireEvent.click(screen.getByText('Next'));
    expect(screen.getByRole('alert')).toHaveTextContent(/10x|maximum/i);
    // Still on the price step: the ceiling is a refusal, not a warning.
    expect(screen.queryByPlaceholderText('Username')).not.toBeInTheDocument();
  });

  it('shows the ceiling in money, not as a bare minor-unit count', () => {
    renderModal();
    typePrice('200');
    fireEvent.click(screen.getByText('Next'));
    // 10 x $15.00 is $150.00. The message printed "15000".
    expect(screen.getByRole('alert')).toHaveTextContent(/150[,.]00/);
  });
});
