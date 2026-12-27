import { describe, it, expect, vi } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import RetailCartPanel, {
  type CartLineActions,
  type RetailCartPanelProps,
} from '@/features/retail/RetailCartPanel';
import type { CartLine, CourseId, ModifierSelection, Sku } from '@/types/domain';

// Mock @fluent/react so useLocalization returns identity keys.
vi.mock('@fluent/react', () => ({
  useLocalization: () => ({
    l10n: { getString: (id: string) => id },
  }),
  Localized: ({ children }: { id: string; children: React.ReactNode }) => <>{children}</>,
}));

const money = (minor_units: number) => ({ minor_units, currency: 'IDR' as const });

function makeLine(overrides: Partial<CartLine> = {}): CartLine {
  return {
    id: 'line-1' as CartLine['id'],
    sku: 'SKU-001' as Sku,
    name: 'Nasi Goreng',
    category: 'food',
    qty: 2,
    unit_price: money(25000),
    ...overrides,
  };
}

const MODIFIERS: ModifierSelection[] = [
  { modifierName: 'Extra Egg' },
] as ModifierSelection[];

function makeProps(overrides: Partial<RetailCartPanelProps> = {}): RetailCartPanelProps {
  const lineActions: CartLineActions = {
    onRemoveLine: vi.fn(),
    onIncreaseQty: vi.fn(),
    onUpdateQty: vi.fn(),
    onSerialChange: vi.fn(),
    onSetOverrideTarget: vi.fn(),
    onEditModifiers: vi.fn(),
  };
  return {
    lines: [makeLine()],
    lineCount: 2,
    selectedCustomer: null,
    totals: {
      subtotal: money(50000),
      total: money(50000),
      discountPercent: 0,
      discountAmount: null,
      cartTax: 0,
      cartTaxExclusive: false,
    },
    retailCartWidth: 360,
    serialNumbers: {},
    trackSerialMap: {},
    overrideTarget: null,
    undoStack: [],
    undoBarExit: { shouldRender: false, exiting: false, requestClose: vi.fn() },
    isSerialTracking: false,
    isManager: false,
    activeShift: true,
    heldCartId: null,
    cartWidthMin: 300,
    cartWidthMaxCap: 600,
    onResizeWidth: vi.fn(),
    onStartResize: vi.fn(),
    cartSwipe: {},
    lineActions,
    panelActions: {
      onPay: vi.fn(),
      onShowDiscount: vi.fn(),
      onHoldResume: vi.fn(),
      onRequestClear: vi.fn(),
      onShowCreditList: vi.fn(),
      onLoadCreditSales: vi.fn(),
    },
    onUndoRemove: vi.fn(),
    onDismissUndo: vi.fn(),
    onEnsureCart: vi.fn(),
    ...overrides,
  };
}

// ── Remove → undo round-trip ─────────────────────────────────────

describe('RetailCartPanel — remove → undo', () => {
  it('passes the complete line payload to onRemoveLine so undo can restore modifiers + course', () => {
    const onRemoveLine = vi.fn();
    const line = makeLine({
      id: 'l1' as CartLine['id'],
      qty: 3,
      courseId: 'main' as CourseId,
      modifiers: MODIFIERS,
    });
    render(
      <RetailCartPanel {...makeProps({ lines: [line], lineActions: { ...makeProps().lineActions, onRemoveLine } })} />,
    );
    fireEvent.click(screen.getByLabelText('retail-cart-remove-aria'));

    expect(onRemoveLine).toHaveBeenCalledTimes(1);
    expect(onRemoveLine).toHaveBeenCalledWith(
      'l1',
      expect.objectContaining({
        sku: 'SKU-001',
        name: 'Nasi Goreng',
        category: 'food',
        unit_price: money(25000),
        qty: 3,
        courseId: 'main',
        modifiers: MODIFIERS,
      }),
    );
  });

  it('renders the undo bar with the pending count when shouldRender is set', () => {
    const onUndoRemove = vi.fn();
    const onDismissUndo = vi.fn();
    const undoStack: RetailCartPanelProps['undoStack'] = [
      { sku: 'SKU-001' as Sku, name: 'Nasi Goreng', category: 'food', unit_price: money(25000), qty: 2 },
      { sku: 'SKU-002' as Sku, name: 'Es Teh', category: 'drinks', unit_price: money(5000), qty: 1 },
    ];
    render(
      <RetailCartPanel
        {...makeProps({
          undoStack,
          undoBarExit: { shouldRender: true, exiting: false, requestClose: vi.fn() },
          onUndoRemove,
          onDismissUndo,
        })}
      />,
    );
    const bar = screen.getByRole('status');
    expect(bar).toBeInTheDocument();
    // Mock l10n returns the FTL key; the count arg is what we pin.
    expect(screen.getByText('retail-undo-items-removed')).toBeInTheDocument();

    fireEvent.click(screen.getByText('pos-cart-undo'));
    expect(onUndoRemove).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByLabelText('pos-cart-undo-dismiss-aria'));
    expect(onDismissUndo).toHaveBeenCalledTimes(1);
  });

  it('hides the undo bar when shouldRender is false', () => {
    render(<RetailCartPanel {...makeProps()} />);
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('keeps the undo bar visible when the removed line was the last one in the cart', () => {
    const onUndoRemove = vi.fn();
    const undoStack: RetailCartPanelProps['undoStack'] = [
      { sku: 'SKU-001' as Sku, name: 'Nasi Goreng', category: 'food', unit_price: money(25000), qty: 2 },
    ];
    render(
      <RetailCartPanel
        {...makeProps({
          lines: [],
          lineCount: 0,
          undoStack,
          undoBarExit: { shouldRender: true, exiting: false, requestClose: vi.fn() },
          onUndoRemove,
        })}
      />,
    );
    expect(screen.getByText('pos-cart-empty')).toBeInTheDocument();
    expect(screen.getByRole('status')).toBeInTheDocument();
    fireEvent.click(screen.getByText('pos-cart-undo'));
    expect(onUndoRemove).toHaveBeenCalledTimes(1);
  });
});

// ── Quantity controls ───────────────────────────────────────────

describe('RetailCartPanel — quantity controls', () => {
  it('decrease at qty 1 removes the line instead of updating qty', () => {
    const onRemoveLine = vi.fn();
    const onUpdateQty = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          lines: [makeLine({ qty: 1 })],
          lineActions: { ...makeProps().lineActions, onRemoveLine, onUpdateQty },
        })}
      />,
    );
    fireEvent.click(screen.getByLabelText('retail-cart-qty-decrease-aria'));

    expect(onRemoveLine).toHaveBeenCalledTimes(1);
    expect(onUpdateQty).not.toHaveBeenCalled();
  });

  it('decrease at qty > 1 updates the quantity and keeps the line', () => {
    const onRemoveLine = vi.fn();
    const onUpdateQty = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          lines: [makeLine({ qty: 3 })],
          lineActions: { ...makeProps().lineActions, onRemoveLine, onUpdateQty },
        })}
      />,
    );
    fireEvent.click(screen.getByLabelText('retail-cart-qty-decrease-aria'));

    expect(onUpdateQty).toHaveBeenCalledWith('line-1', 2);
    expect(onRemoveLine).not.toHaveBeenCalled();
  });

  it('increase calls onIncreaseQty with the full line', () => {
    const onIncreaseQty = vi.fn();
    const line = makeLine({ qty: 2 });
    render(
      <RetailCartPanel
        {...makeProps({ lines: [line], lineActions: { ...makeProps().lineActions, onIncreaseQty } })}
      />,
    );
    fireEvent.click(screen.getByLabelText('retail-cart-qty-increase-aria'));

    expect(onIncreaseQty).toHaveBeenCalledWith(line);
  });
});

// ── No restaurant coursing in the retail cart ───────────────────

describe('RetailCartPanel — no course selector', () => {
  it('never renders a course chip or course listbox, even on a line carrying a legacy courseId', () => {
    render(
      <RetailCartPanel
        {...makeProps({ lines: [makeLine({ courseId: 'main' as CourseId })] })}
      />,
    );

    expect(screen.queryByLabelText('retail-cart-course-aria')).toBeNull();
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(screen.queryByText(/Course/i)).toBeNull();
  });

  it('still renders the modifiers button so line modifiers stay editable', () => {
    const onEditModifiers = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({ lineActions: { ...makeProps().lineActions, onEditModifiers } })}
      />,
    );

    const btn = screen.getByLabelText(/retail-cart-modifier-aria/);
    expect(btn).toBeInTheDocument();
    fireEvent.click(btn);
    expect(onEditModifiers).toHaveBeenCalled();
  });
});

// ── Pay button + empty state ────────────────────────────────────

describe('RetailCartPanel — pay button and empty state', () => {
  it('keeps the cart header out of the banner landmark (the POS owns the one <header>)', () => {
    const { container } = render(<RetailCartPanel {...makeProps()} />);
    const header = container.querySelector('.retail-cart-header');
    expect(header?.tagName).toBe('DIV');
    expect(container.querySelector('header')).toBeNull();
  });

  it('renders the empty state without a pay button when the cart has no lines', () => {
    render(<RetailCartPanel {...makeProps({ lines: [], lineCount: 0 })} />);
    expect(screen.getByText('pos-cart-empty')).toBeInTheDocument();
    expect(screen.getByText('retail-cart-empty-subtitle')).toBeInTheDocument();
    expect(screen.queryByTestId('pay-btn')).toBeNull();
  });

  it('disables pay when no shift is active', () => {
    render(<RetailCartPanel {...makeProps({ activeShift: false })} />);
    expect(screen.getByTestId('pay-btn')).toBeDisabled();
  });

  it('enables pay with lines and an active shift', () => {
    render(<RetailCartPanel {...makeProps()} />);
    expect(screen.getByTestId('pay-btn')).toBeEnabled();
  });
});

// ── Serial tracking input ───────────────────────────────────────

describe('RetailCartPanel — serial tracking input', () => {
  it('renders the serial input for a tracked sku with the stored value', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          isSerialTracking: true,
          trackSerialMap: { 'SKU-001': true },
          serialNumbers: { 'line-1': 'SN-ABC-123' },
        })}
      />,
    );
    const input = screen.getByLabelText('retail-serial-aria');
    expect(input).toBeInTheDocument();
    expect(input).toHaveValue('SN-ABC-123');
  });

  it('updates the serial via onSerialChange as the cashier types', () => {
    const onSerialChange = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          isSerialTracking: true,
          trackSerialMap: { 'SKU-001': true },
          lineActions: { ...makeProps().lineActions, onSerialChange },
        })}
      />,
    );
    fireEvent.change(screen.getByLabelText('retail-serial-aria'), {
      target: { value: 'SN-999' },
    });
    expect(onSerialChange).toHaveBeenCalledWith('line-1', 'SN-999');
  });

  it('omits the serial input when serial tracking is off', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          isSerialTracking: false,
          trackSerialMap: { 'SKU-001': true },
        })}
      />,
    );
    expect(screen.queryByLabelText('retail-serial-aria')).toBeNull();
  });

  it('omits the serial input for skus that are not tracked', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          isSerialTracking: true,
          trackSerialMap: {}, // SKU-001 not in the tracked map
        })}
      />,
    );
    expect(screen.queryByLabelText('retail-serial-aria')).toBeNull();
  });
});

// ── Manager override ────────────────────────────────────────────

describe('RetailCartPanel — manager override', () => {
  it('shows the override button only for managers', () => {
    const { unmount } = render(<RetailCartPanel {...makeProps({ isManager: true })} />);
    expect(screen.getByLabelText('retail-override-aria')).toBeInTheDocument();
    unmount();

    render(<RetailCartPanel {...makeProps({ isManager: false })} />);
    expect(screen.queryByLabelText('retail-override-aria')).toBeNull();
  });

  it('opens the override target with the line identity and ensures the cart', () => {
    const onSetOverrideTarget = vi.fn();
    const onEnsureCart = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          isManager: true,
          lines: [makeLine({ qty: 2, unit_price: money(15000) })],
          lineActions: { ...makeProps().lineActions, onSetOverrideTarget },
          onEnsureCart,
        })}
      />,
    );
    fireEvent.click(screen.getByLabelText('retail-override-aria'));

    expect(onSetOverrideTarget).toHaveBeenCalledWith({
      id: 'line-1',
      name: 'Nasi Goreng',
      unit_price: money(15000),
    });
    expect(onEnsureCart).toHaveBeenCalledWith('IDR');
  });
});

// ── Modifier badge ──────────────────────────────────────────────

describe('RetailCartPanel — modifier badge', () => {
  it('shows a +N badge when the line carries modifiers', () => {
    render(<RetailCartPanel {...makeProps({ lines: [makeLine({ modifiers: MODIFIERS })] })} />);
    const badge = document.querySelector('.retail-cart-modifier-badge');
    expect(badge).toBeInTheDocument();
    expect(badge?.textContent).toBe('+1');
  });

  it('omits the badge for lines without modifiers', () => {
    render(<RetailCartPanel {...makeProps()} />);
    expect(document.querySelector('.retail-cart-modifier-badge')).toBeNull();
  });
});

// ── Grand total and the exclusive/inclusive tax rule ─────────────
//
// `grandTotal()` is the amount the customer actually pays, and it is the one
// money computation in the cart that has no arithmetic test anywhere. The
// PosScreen integration suite has `it.skip('includes tax in payment total when
// tax is exclusive')`, and even that skipped body only asserted
// `getByText(/total/i)` exists -- which passes whether or not tax was added, so
// un-skipping it would not have tested anything.
//
// Expected values are extracted from the rendered rows and compared
// numerically rather than against a literal string, because formatMoney is
// locale- and separator-dependent (id-ID groups with '.', and the decimal
// separator is a per-store receipt setting). Calling formatMoney here to build
// the expectation would assert the helper against itself -- the same tautology
// removed from AnalyticsScreen in f069cd2e.
//
// The exclusive/inclusive distinction is the whole point: inclusive tax is
// already embedded in the line prices, so adding it again over-charges.

const digitsOf = (el: Element | null): number =>
  Number((el?.textContent ?? '').replace(/[^\d]/g, ''));

function grandRow(): Element | null {
  return document.querySelector('.retail-total-row--grand');
}
function subtotalRow(): Element | null {
  return document.querySelectorAll('.retail-total-row')[0] ?? null;
}

describe('RetailCartPanel — grand total tax arithmetic', () => {
  it('adds exclusive tax to the grand total', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: money(50000),
            total: money(50000),
            discountPercent: 0,
            discountAmount: null,
            cartTax: 5000,
            cartTaxExclusive: true,
          },
        })}
      />,
    );
    expect(digitsOf(subtotalRow())).toBe(50000);
    expect(digitsOf(grandRow())).toBe(55000);
  });

  it('does NOT add inclusive tax, which is already in the prices', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: money(50000),
            total: money(50000),
            discountPercent: 0,
            discountAmount: null,
            cartTax: 5000,
            cartTaxExclusive: false,
          },
        })}
      />,
    );
    // Same tax amount, opposite outcome: the flag is what decides, so a
    // regression that dropped the `cartTaxExclusive` test would fail here
    // rather than at the previous one.
    expect(digitsOf(grandRow())).toBe(50000);
    expect(digitsOf(grandRow())).toBe(digitsOf(subtotalRow()));
  });

  it('shows the tax row only when there is tax to show', () => {
    const { unmount } = render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: money(50000), total: money(50000), discountPercent: 0,
            discountAmount: null, cartTax: 5000, cartTaxExclusive: true,
          },
        })}
      />,
    );
    expect(screen.getByText('retail-total-tax')).toBeInTheDocument();
    unmount();

    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: money(50000), total: money(50000), discountPercent: 0,
            discountAmount: null, cartTax: 0, cartTaxExclusive: false,
          },
        })}
      />,
    );
    expect(screen.queryByText('retail-total-tax')).toBeNull();
  });

  // Pins CURRENT behaviour, which is a hazard rather than a goal: when the
  // computeCartTax IPC fails the callers set cartTax 0 / exclusive false, and
  // the panel then renders the pre-tax amount as the amount due with nothing on
  // screen distinguishing "this cart has no tax" from "we could not work out the
  // tax". See R36-19 -- the assertion exists so that changing the behaviour
  // breaks a test loudly instead of silently fixing itself.
  it('renders the pre-tax amount as the grand total when tax is unknown (R36-19)', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: money(50000), total: money(50000), discountPercent: 0,
            discountAmount: null, cartTax: 0, cartTaxExclusive: false,
          },
        })}
      />,
    );
    expect(digitsOf(grandRow())).toBe(50000);
    // Nothing in the panel says the lookup failed -- there is no such state.
    expect(document.querySelector('.retail-total-row--grand')?.textContent)
      .not.toMatch(/retail-total-tax|—/);
  });

  // F2-3 follow-up: the retail twin of PosScreen's estimate/stale banner.
  // The panel renders the localized retry affordance whenever the screen
  // threads a non-'ok' severity on a non-empty cart; without the props
  // (or with an empty cart) nothing changes, so the R36-19 isolation pin
  // above still holds.
  it('shows the estimate banner on warn severity and fires the retry', () => {
    const onRetryTaxEstimate = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({ taxSeverity: 'warn', onRetryTaxEstimate })}
      />,
    );
    const banner = screen.getByTestId('retail-tax-estimate-banner');
    expect(banner).toHaveAttribute('role', 'status');
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(onRetryTaxEstimate).toHaveBeenCalledTimes(1);
  });

  it('shows the estimate banner on unknown severity after a failed compute', () => {
    render(
      <RetailCartPanel
        {...makeProps({ taxSeverity: 'unknown', onRetryTaxEstimate: vi.fn() })}
      />,
    );
    expect(screen.getByTestId('retail-tax-estimate-banner')).toBeInTheDocument();
  });

  it('hides the estimate banner when fresh or when the cart is empty', () => {
    const { unmount } = render(
      <RetailCartPanel
        {...makeProps({ taxSeverity: 'ok', onRetryTaxEstimate: vi.fn() })}
      />,
    );
    expect(screen.queryByTestId('retail-tax-estimate-banner')).toBeNull();
    unmount();
    // Empty cart: even a non-ok severity renders nothing (PosScreen parity —
    // its banner is also guarded by lines.length > 0).
    render(
      <RetailCartPanel
        {...makeProps({ taxSeverity: 'warn', onRetryTaxEstimate: vi.fn(), lines: [] })}
      />,
    );
    expect(screen.queryByTestId('retail-tax-estimate-banner')).toBeNull();
  });

// ── Resize handle keyboard, unattributed lines, customer badge ──
//
// The drag was already driven by RetailPosScreen's interactions suite, but the
// separator's KEYBOARD path (ArrowLeft / ArrowRight) had never run: the handle
// is focusable and advertises aria-valuenow, so a keyboard user must be able to
// move it, and neither the 20px step nor the viewport clamp was pinned.
//
// Same round: the `name ?? sku` / `category ?? ''` fallbacks and the optional
// spread fields on a hand-built legacy line, the em dash for a cart whose
// subtotal/total is not known yet, and the attached-customer badge (never
// rendered in any case before).

describe('RetailCartPanel — resize handle keyboard', () => {
  const updaterOf = (onResizeWidth: ReturnType<typeof vi.fn>, index = 0) =>
    onResizeWidth.mock.calls[index]?.[0] as (w: number) => number;

  it('steps the width by 20px in each direction', () => {
    const onResizeWidth = vi.fn();
    render(<RetailCartPanel {...makeProps({ retailCartWidth: 340, onResizeWidth })} />);
    const handle = screen.getByRole('separator');

    fireEvent.keyDown(handle, { key: 'ArrowLeft' });
    expect(updaterOf(onResizeWidth, 0)(340)).toBe(320);

    fireEvent.keyDown(handle, { key: 'ArrowRight' });
    expect(updaterOf(onResizeWidth, 1)(340)).toBe(360);
  });

  it('clamps the step at the minimum width and at half the viewport', () => {
    const onResizeWidth = vi.fn();
    render(<RetailCartPanel {...makeProps({ onResizeWidth })} />);
    const handle = screen.getByRole('separator');

    fireEvent.keyDown(handle, { key: 'ArrowLeft' });
    // jsdom's window.innerWidth is 1024, so the cap is half of it (512) and the
    // floor is RETAIL_CART_WIDTH_MIN (280).
    expect(updaterOf(onResizeWidth, 0)(300)).toBe(280);

    fireEvent.keyDown(handle, { key: 'ArrowRight' });
    expect(updaterOf(onResizeWidth, 1)(505)).toBe(512);
  });

  it('ignores every other key so the page keeps its own shortcuts', () => {
    const onResizeWidth = vi.fn();
    render(<RetailCartPanel {...makeProps({ onResizeWidth })} />);
    const handle = screen.getByRole('separator');

    for (const key of ['Enter', 'ArrowUp', 'a', ' ']) fireEvent.keyDown(handle, { key });
    expect(onResizeWidth).not.toHaveBeenCalled();
  });

  it('advertises its current width and the clamped bounds to assistive tech', () => {
    render(<RetailCartPanel {...makeProps({ retailCartWidth: 420, cartWidthMin: 300 })} />);
    const handle = screen.getByRole('separator');
    expect(handle).toHaveAttribute('aria-orientation', 'vertical');
    expect(handle).toHaveAttribute('aria-valuenow', '420');
    expect(handle).toHaveAttribute('aria-valuemin', '300');
    expect(handle).toHaveAttribute('aria-valuemax', '512');
  });
});

describe('RetailCartPanel — unnamed legacy lines', () => {
  it('falls back to the SKU wherever the line has no display name', () => {
    const onEditModifiers = vi.fn();
    const onSetOverrideTarget = vi.fn();
    const line = makeLine({ name: undefined as unknown as string, category: undefined as unknown as string });
    render(
      <RetailCartPanel
        {...makeProps({
          lines: [line],
          isManager: true,
          isSerialTracking: true,
          trackSerialMap: { 'SKU-001': true },
          lineActions: { ...makeProps().lineActions, onEditModifiers, onSetOverrideTarget },
        })}
      />,
    );

    // The visible name, the modifier button's name and the serial field's name are
    // all the SKU: a line imported from an older cart may carry only a SKU.
    expect(document.querySelector('.retail-cart-line-name')?.textContent).toBe('SKU-001');
    expect(screen.getByLabelText(/retail-cart-modifier-aria/)).toBeInTheDocument();
    expect(screen.getByLabelText(/retail-serial-aria/)).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText(/retail-override-aria/));
    expect(onSetOverrideTarget).toHaveBeenCalledWith({
      id: 'line-1',
      name: 'SKU-001',
      unit_price: money(25000),
    });
  });

  it('omits courseId and modifiers from the remove payload when the line lacks them', () => {
    const onRemoveLine = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          lines: [makeLine({ name: undefined as unknown as string, category: undefined as unknown as string })],
          lineActions: { ...makeProps().lineActions, onRemoveLine },
        })}
      />,
    );
    fireEvent.click(screen.getByLabelText('retail-cart-remove-aria'));

    const payload = onRemoveLine.mock.calls[0]?.[1] as Record<string, unknown>;
    expect(payload).toMatchObject({ sku: 'SKU-001', name: '', category: '' });
    // Absent, not undefined: the undo entry is stored as JSON, and a present
    // undefined key would resurrect a course the retail line never had.
    expect(payload).not.toHaveProperty('courseId');
    expect(payload).not.toHaveProperty('modifiers');
  });

  it('decreases a qty-1 unnamed line by removing it with the same empty-name payload', () => {
    const onRemoveLine = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          lines: [makeLine({ qty: 1, name: undefined as unknown as string })],
          lineActions: { ...makeProps().lineActions, onRemoveLine },
        })}
      />,
    );
    fireEvent.click(screen.getByLabelText('retail-cart-qty-decrease-aria'));
    const payload = onRemoveLine.mock.calls[0]?.[1] as Record<string, unknown>;
    expect(payload['name']).toBe('');
  });
});

describe('RetailCartPanel — unknown totals and the customer badge', () => {
  it('shows an em dash for a subtotal that is not known yet', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: null, total: money(50000), discountPercent: 0,
            discountAmount: null, cartTax: 0, cartTaxExclusive: false,
          },
        })}
      />,
    );
    expect(subtotalRow()?.textContent).toContain('—');
  });
  it('shows an em dash for a grand total that is not known yet', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: money(50000), total: null, discountPercent: 0,
            discountAmount: null, cartTax: 0, cartTaxExclusive: false,
          },
        })}
      />,
    );
    expect(digitsOf(grandRow())).toBe(0);
    expect(grandRow()?.textContent).toContain('—');
  });
  it('renders the tax row in IDR when the subtotal cannot name its currency', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: null, total: money(50000), discountPercent: 0,
            discountAmount: null, cartTax: 5000, cartTaxExclusive: true,
          },
        })}
      />,
    );
    // formatMoney falls back to the IDR grouping rather than rendering NaN when
    // the only currency carrier on the totals is missing.
    expect(screen.getByText('retail-total-tax')).toBeInTheDocument();
    expect(digitsOf(grandRow())).toBe(55000);
  });
  it('shows the attached customer and detaches them from the badge', () => {
    const onClearCustomer = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          selectedCustomer: { id: 'cust-1', name: 'Ana Sofia' } as unknown as RetailCartPanelProps['selectedCustomer'],
          onClearCustomer,
        })}
      />,
    );
    expect(document.querySelector('.retail-customer-badge-name')?.textContent).toBe('Ana Sofia');
    fireEvent.click(screen.getByLabelText('payment-customer-remove-aria'));
    expect(onClearCustomer).toHaveBeenCalledTimes(1);
  });
  it('keeps the customer name but offers no remove control without a handler', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          selectedCustomer: { id: 'cust-1', name: 'Ana Sofia' } as unknown as RetailCartPanelProps['selectedCustomer'],
        })}
      />,
    );
    expect(document.querySelector('.retail-customer-badge-name')?.textContent).toBe('Ana Sofia');
    expect(screen.queryByLabelText('payment-customer-remove-aria')).toBeNull();
  });
  it('omits the badge entirely with no customer attached', () => {
    render(<RetailCartPanel {...makeProps()} />);
    expect(document.querySelector('.retail-customer-badge')).toBeNull();
  });
});

// ── Discount row, held-cart relabelling, undo out animation, mixed optional fields ──

describe('RetailCartPanel — discount row, held cart and partial line fields', () => {
  it('shows the discount row with its amount only when a discount is applied', () => {
    const onShowDiscount = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: money(50000), total: money(45000), discountPercent: 10,
            discountAmount: money(5000), cartTax: 0, cartTaxExclusive: false,
          },
          panelActions: { ...makeProps().panelActions, onShowDiscount },
        })}
      />,
    );
    expect(screen.getByText('retail-total-discount')).toBeInTheDocument();
    // The row is minus-prefixed: a discount that read as a positive line item
    // would be added to the bill instead of taken off it.
    expect(document.querySelector('.retail-total-discount')?.textContent).toMatch(/^−/);
    expect(digitsOf(document.querySelector('.retail-total-discount'))).toBe(5000);
    expect(digitsOf(grandRow())).toBe(45000);
  });

  it('hides the discount row when a percent is set but no amount came back', () => {
    render(
      <RetailCartPanel
        {...makeProps({
          totals: {
            subtotal: money(50000), total: money(50000), discountPercent: 10,
            discountAmount: null, cartTax: 0, cartTaxExclusive: false,
          },
        })}
      />,
    );
    expect(screen.queryByText('retail-total-discount')).toBeNull();
  });

  it('relabels the hold button as Resume when a tab is already held', () => {
    render(<RetailCartPanel {...makeProps({ heldCartId: 'held-7' })} />);
    // One physical button serves both verbs, so the held state must swap BOTH the
    // accessible name and the visible label — a mismatch there tells a screen
    // reader "Hold" while the tap actually resumes.
    const resume = screen.getByLabelText('retail-resume-button');
    expect(resume).toBeEnabled();
    expect(resume.textContent).toBe('retail-resume-button');
    expect(screen.queryByLabelText('pos-cart-hold')).toBeNull();
  });

  it('marks the undo bar as exiting during its dismiss animation', () => {
    const undoStack: RetailCartPanelProps['undoStack'] = [
      { sku: 'SKU-001' as Sku, name: 'Nasi Goreng', category: 'food', unit_price: money(25000), qty: 2 },
    ];
    render(
      <RetailCartPanel
        {...makeProps({
          undoStack,
          undoBarExit: { shouldRender: true, exiting: true, requestClose: vi.fn() },
        })}
      />,
    );
    expect(screen.getByRole('status').className).toContain('retail-undo-bar--exiting');
  });

  it('carries the optional fields on a qty-1 decrease that removes the line', () => {
    const onRemoveLine = vi.fn();
    render(
      <RetailCartPanel
        {...makeProps({
          lines: [makeLine({ qty: 1, name: undefined as unknown as string, category: undefined as unknown as string, courseId: 'main' as CourseId, modifiers: MODIFIERS })],
          lineActions: { ...makeProps().lineActions, onRemoveLine },
        })}
      />,
    );
    fireEvent.click(screen.getByLabelText('retail-cart-qty-decrease-aria'));
    const payload = onRemoveLine.mock.calls[0]?.[1] as Record<string, unknown>;
    expect(payload).toMatchObject({ name: '', category: '', courseId: 'main' });
    expect(payload['modifiers']).toEqual(MODIFIERS);
  });

  it('carries only the optional fields a line actually has', () => {
    const onRemoveLine = vi.fn();
    const courseOnly = makeLine({ id: 'l-course' as CartLine['id'], courseId: 'main' as CourseId });
    const modifiersOnly = makeLine({ id: 'l-mods' as CartLine['id'], modifiers: MODIFIERS });
    render(
      <RetailCartPanel
        {...makeProps({
          lines: [courseOnly, modifiersOnly],
          lineActions: { ...makeProps().lineActions, onRemoveLine },
        })}
      />,
    );
    const removes = screen.getAllByLabelText('retail-cart-remove-aria');
    fireEvent.click(removes[0]!);
    fireEvent.click(removes[1]!);

    const first = onRemoveLine.mock.calls[0]?.[1] as Record<string, unknown>;
    const second = onRemoveLine.mock.calls[1]?.[1] as Record<string, unknown>;
    expect(first['courseId']).toBe('main');
    expect(first).not.toHaveProperty('modifiers');
    expect(second['modifiers']).toEqual(MODIFIERS);
    expect(second).not.toHaveProperty('courseId');
  });
});
});
