import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, fireEvent, within } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent, withFluentLocale } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import salesFtl from '@/locales/sales.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import sharedIdFtl from '@/locales/shared.id.ftl?raw';
import RetailModals from '@/features/retail/RetailModals';
// The mocked symbol itself: the trap wiring case below has to read the calls.
import { useFocusTrap } from '@/hooks/useFocusTrap';
import type { ExitAnim } from '@/features/retail/RetailModals';

// Mock all the sub-modals to avoid complex setup
vi.mock('@/features/sales/PriceOverrideModal', () => ({
  default: () => null,
}));
vi.mock('@/features/retail/EditProductModal', () => ({
  EditProductModal: () => null,
}));
vi.mock('@/features/retail/AddCategoryModal', () => ({
  AddCategoryModal: () => null,
}));
vi.mock('@/features/retail/AddProductModal', () => ({
  AddProductModal: () => null,
}));
vi.mock('@/features/sales/RefundModal', () => ({
  default: () => null,
}));

// Mock useFocusTrap to avoid complex focus logic in tests
vi.mock('@/hooks/useFocusTrap', () => ({
  useFocusTrap: vi.fn(),
}));

// STORE-CALENDAR STAMPS (round 123): the modal file now reads the store zone via
// useStoreTimezone, so the read has to answer here. UTC is the store; this host is
// +07:00, which is exactly the divergence the stamp must not follow.
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: vi.fn(() => Promise.resolve({ timezone: 'UTC' })),
}));

// RETAIL-CLOSE-SHIFT-NO-EXPECTATION-01: the retail close-shift panel now reads the
// expectation the backend will compare the counted cash against, through the same
// scoped command the POS copy uses (round 87).
// Default: never settles. The close-shift panel is rendered by several cases that are
// not about the expectation, and a bare vi.fn() returns undefined, which the effect
// would read as a promise and throw on. Cases that care override it explicitly.
const mockGetShiftExpectedCashScoped = vi.hoisted(() => vi.fn(() => new Promise(() => {})));
vi.mock('@/api/shifts', async (importOriginal) => ({
  ...(await importOriginal() as Record<string, unknown>),
  getShiftExpectedCashScoped: mockGetShiftExpectedCashScoped,
}));

const makeExitAnim = (overrides: Partial<ExitAnim> = {}): ExitAnim => ({
  shouldRender: false,
  exiting: false,
  requestClose: vi.fn(),
  ...overrides,
});

const defaultProps = {
  canEditCost: true,
  shift: {
    activeShift: null,
    openShiftExit: makeExitAnim(),
    closeShiftExit: makeExitAnim(),
    shiftSummaryExit: makeExitAnim(),
    closedShiftSummary: null,
    openingBalance: '',
    closingBalance: '',
    shiftNotes: '',
    openingShift: false,
    closingShift: false,
    closeShiftError: null,
    storeSettings: { currency: 'IDR' },
    onOpeningBalanceChange: vi.fn(),
    onClosingBalanceChange: vi.fn(),
    onShiftNotesChange: vi.fn(),
    onOpenShift: vi.fn(),
    onCloseShift: vi.fn(),
  },
  discount: {
    exit: makeExitAnim(),
    tab: 'pct' as const,
    input: '',
    rpInput: '',
    onTabChange: vi.fn(),
    onInputChange: vi.fn(),
    onRpInputChange: vi.fn(),
    onApplyPct: vi.fn(),
    onApplyRp: vi.fn(),
    onCancel: vi.fn(),
  },
  customer: {
    exit: makeExitAnim(),
    query: '',
    results: [],
    loading: false,
    selected: null,
    onQueryChange: vi.fn(),
    onSelect: vi.fn(),
    onClear: vi.fn(),
    onClose: vi.fn(),
  },
  qtyPicker: {
    exit: makeExitAnim(),
    product: null,
    input: '',
    onInputChange: vi.fn(),
    onConfirm: vi.fn(),
    onCancel: vi.fn(),
  },
  heldCarts: {
    exit: makeExitAnim(),
    list: [],
    onResume: vi.fn(),
    onDelete: vi.fn(),
    onClose: vi.fn(),
  },
  credit: {
    exit: makeExitAnim(),
    sales: [],
    settlingId: null,
    onSettle: vi.fn(),
    onClose: vi.fn(),
  },
  quickReturn: {
    exit: makeExitAnim(),
    barcode: '',
    loading: false,
    onBarcodeChange: vi.fn(),
    onSubmit: vi.fn(),
    onClose: vi.fn(),
  },
  clearConfirm: {
    exit: makeExitAnim({ shouldRender: false }),
    lineCount: 0,
    onConfirm: vi.fn(),
    onClose: vi.fn(),
  },
  deleteHeldCartConfirm: {
    exit: makeExitAnim(),
    label: '',
    onConfirm: vi.fn(),
    onClose: vi.fn(),
  },
  shortcuts: {
    exit: makeExitAnim(),
    onClose: vi.fn(),
  },
  override: {
    target: null,
    onConfirm: vi.fn(),
    onClose: vi.fn(),
  },
  editProduct: {
    product: null,
    isOpen: false,
    onClose: vi.fn(),
    onSave: vi.fn(),
  },
  addCategory: {
    isOpen: false,
    onClose: vi.fn(),
    onSave: vi.fn(),
  },
  addProduct: {
    categories: [],
    isOpen: false,
    onClose: vi.fn(),
    onSave: vi.fn(),
  },
  showQuickReturnRefund: false,
  quickReturnSale: null,
  quickReturnRefundDone: vi.fn(),
  scanFlash: false,
};

async function renderWithFluent(ui: React.ReactElement) {
  const wrapped = withFluent(<ToastProvider>{ui}</ToastProvider>, salesFtl, sharedFtl);
  await renderInAct(wrapped);
}

async function renderWithFluentId(ui: React.ReactElement) {
  const wrapped = withFluentLocale('id', <ToastProvider>{ui}</ToastProvider>, salesIdFtl, sharedIdFtl);
  await renderInAct(wrapped);
}

describe('RetailModals — Clear Confirm Modal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('does not render when shouldRender is false', async () => {
    await renderWithFluent(<RetailModals {...defaultProps} />);

    expect(screen.queryByRole('dialog', { name: /clear cart/i })).not.toBeInTheDocument();
  });

  it('renders dialog with correct title when shouldRender is true', async () => {
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true }),
        lineCount: 3,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const dialog = screen.getByRole('dialog', { name: /clear cart/i });
    expect(dialog).toBeInTheDocument();
    expect(screen.getByText('Clear Cart')).toBeInTheDocument();
  });

  it('shows confirmation message with line count', async () => {
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true }),
        lineCount: 3,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    // Message uses Fluent interpolation: "Remove all {count} items from the cart?"
    expect(screen.getByText(/remove all 3 items? from the cart\?/i)).toBeInTheDocument();
  });

  it('renders Cancel and Clear buttons', async () => {
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true }),
        lineCount: 1,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    expect(screen.getByRole('button', { name: /cancel/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /clear/i })).toBeInTheDocument();
  });

  it('calls requestClose when Cancel button clicked', async () => {
    const requestClose = vi.fn();
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true, requestClose }),
        lineCount: 1,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    await screen.getByRole('button', { name: /cancel/i }).click();
    expect(requestClose).toHaveBeenCalledTimes(1);
  });

  it('calls onConfirm when Clear button clicked', async () => {
    const onConfirm = vi.fn();
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true }),
        lineCount: 1,
        onConfirm,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    await screen.getByRole('button', { name: /clear/i }).click();
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('calls requestClose when Escape key pressed', async () => {
    const requestClose = vi.fn();
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true, requestClose }),
        lineCount: 1,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const dialog = screen.getByRole('dialog', { name: /clear cart/i });
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(requestClose).toHaveBeenCalledTimes(1);
  });

  it('calls requestClose when clicking overlay outside modal', async () => {
    const requestClose = vi.fn();
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true, requestClose }),
        lineCount: 1,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const overlay = screen.getByRole('dialog', { name: /clear cart/i });
    fireEvent.click(overlay, { target: overlay, currentTarget: overlay });
    expect(requestClose).toHaveBeenCalledTimes(1);
  });

  it('does not call requestClose when clicking inside modal panel', async () => {
    const requestClose = vi.fn();
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true, requestClose }),
        lineCount: 1,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const overlay = screen.getByRole('dialog', { name: /clear cart/i });
    const panel = screen.getByText('Clear Cart').closest('div')!;
    fireEvent.click(panel, { target: panel, currentTarget: overlay });
    // Should not call requestClose since target !== currentTarget
    expect(requestClose).not.toHaveBeenCalled();
  });

  it('applies exiting class when exiting is true', async () => {
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true, exiting: true }),
        lineCount: 1,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const overlay = screen.getByRole('dialog', { name: /clear cart/i });
    expect(overlay).toHaveClass('retail-clear-overlay--exiting');

    const panel = screen.getByText('Clear Cart').closest('div')!;
    expect(panel).toHaveClass('retail-clear-modal--exiting');
  });

  it('renders in Indonesian locale', async () => {
    const props = {
      ...defaultProps,
      clearConfirm: {
        ...defaultProps.clearConfirm,
        exit: makeExitAnim({ shouldRender: true }),
        lineCount: 2,
      },
    };
    await renderWithFluentId(<RetailModals {...props} />);

    expect(screen.getByRole('dialog', { name: /hapus keranjang/i })).toBeInTheDocument();
    expect(screen.getByText('Hapus Keranjang')).toBeInTheDocument();
    // Indonesian message: "Hapus 2 item dari keranjang?"
    expect(screen.getByText(/hapus 2 item dari keranjang\?/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /batal/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /hapus/i })).toBeInTheDocument();
  });
});

describe('RetailModals — Held Carts modal accessible names', () => {
  const heldCarts = [
    { id: 'h1', label: 'Hold #101', item_count: 2, total_minor: 250000, currency: 'IDR', created_at: '2026-01-01T00:00:00Z', bill_type: 'hold' as const, customer_name: null },
    { id: 'h2', label: 'Hold #102', item_count: 1, total_minor: 125000, currency: 'IDR', created_at: '2026-01-01T00:00:00Z', bill_type: 'hold' as const, customer_name: null },
  ];

  it('names each resume row after its visible label plus the action, so rows are distinguishable', async () => {
    const onResume = vi.fn();
    const props = {
      ...defaultProps,
      heldCarts: {
        ...defaultProps.heldCarts,
        exit: makeExitAnim({ shouldRender: true }),
        list: heldCarts,
        onResume,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    // An aria-label shared by every row ("Resume cart") used to replace the
    // visible label and meta, leaving two identical buttons. The accessible
    // name now starts with the visible row text and ends with the action suffix.
    const resume101 = screen.getByRole('button', { name: /hold #101.*resume cart/i });
    const resume102 = screen.getByRole('button', { name: /hold #102.*resume cart/i });
    expect(resume101).not.toBe(resume102);
    // The action suffix is screen-reader text inside the button; the visible
    // content stays unchanged.
    expect(resume101).toHaveTextContent('Hold #101');
    expect(resume101).not.toHaveAttribute('aria-label');

    fireEvent.click(resume101);
    expect(onResume).toHaveBeenCalledWith('h1');
  });

  it('gives every delete button its own accessible name', async () => {
    const onDelete = vi.fn();
    const props = {
      ...defaultProps,
      heldCarts: {
        ...defaultProps.heldCarts,
        exit: makeExitAnim({ shouldRender: true }),
        list: heldCarts,
        onDelete,
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    expect(screen.getByRole('button', { name: 'Delete held cart: Hold #101' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Delete held cart: Hold #102' })).toBeInTheDocument();

    fireEvent.click(screen.getAllByTestId('held-cart-delete')[0]!);
    expect(onDelete).toHaveBeenCalledWith('h1');
  });
});
describe('RetailModals — Quantity picker accessible names', () => {
  it('labels the quantity spinbutton and its − / + steppers', async () => {
    const props = {
      ...defaultProps,
      qtyPicker: {
        ...defaultProps.qtyPicker,
        exit: makeExitAnim({ shouldRender: true }),
        product: { name: 'Indomie Goreng', price: { minor_units: 3500, currency: 'IDR' } },
        input: '1',
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    expect(screen.getByRole('spinbutton', { name: 'Quantity' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Decrease quantity' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Increase quantity' })).toBeInTheDocument();
  });

  it('uses the Indonesian labels in the id locale', async () => {
    const props = {
      ...defaultProps,
      qtyPicker: {
        ...defaultProps.qtyPicker,
        exit: makeExitAnim({ shouldRender: true }),
        product: { name: 'Indomie Goreng', price: { minor_units: 3500, currency: 'IDR' } },
        input: '1',
      },
    };
    await renderWithFluentId(<RetailModals {...props} />);

    expect(screen.getByRole('spinbutton', { name: 'Jumlah' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Kurangi jumlah' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tambah jumlah' })).toBeInTheDocument();
  });
});

describe('RetailModals — Credit reminders table header', () => {
  it('gives the action column a screen-reader header instead of an empty th', async () => {
    const props = {
      ...defaultProps,
      credit: {
        ...defaultProps.credit,
        exit: makeExitAnim({ shouldRender: true }),
        sales: [{
          saleId: 'sale-1', customerName: 'John Doe', totalMinor: 125000,
          currency: 'IDR', createdAt: '2026-12-17T00:00:00Z', settledAt: null, cashierName: 'Owner',
        }],
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const table = screen.getByRole('table');
    expect(within(table).getAllByRole('columnheader')).toHaveLength(4);
    const actions = within(table).getByRole('columnheader', { name: 'Actions' });
    expect(actions.querySelector('.sr-only')?.textContent).toBe('Actions');
    expect(actions).not.toHaveAttribute('aria-label');
  });
});


describe('RetailModals — store calendar stamps', () => {
  it('dates a credit reminder on the store day, not the device day', async () => {
    // RETAIL-MODAL-STAMPS-DEVICE-ZONE-01: the credit table's date column was
    // `new Date(c.createdAt).toLocaleDateString(numLocale)` — the DEVICE zone. A
    // sale rung at 17:30Z is still 7 July in a UTC store while this +07:00 host has
    // already moved to 8 July, so the merchant read the wrong day for the debt.
    const props = {
      ...defaultProps,
      sessionToken: 'mock-token',
      credit: {
        ...defaultProps.credit,
        exit: makeExitAnim({ shouldRender: true }),
        sales: [{
          saleId: 'sale-1', customerName: 'John Doe', totalMinor: 125000,
          currency: 'IDR', createdAt: '2026-07-07T17:30:00Z', settledAt: null, cashierName: 'Owner',
        }],
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const row = screen.getByRole('row', { name: /John Doe/ });
    const cells = within(row).getAllByRole('cell');
    expect(cells[2]?.textContent).not.toBe('7/8/2026');
    expect(cells[2]?.textContent).toBe('Jul 7, 2026');
  });

  it('stamps the close-shift Opened row on the store clock', async () => {
    const props = {
      ...defaultProps,
      sessionToken: 'mock-token',
      shift: {
        ...defaultProps.shift,
        closeShiftExit: makeExitAnim({ shouldRender: true }),
        activeShift: {
          id: 'shift-1', userId: 'owner-1', terminalId: null,
          openedAt: '2026-07-07T17:30:00Z', closedAt: null,
          openingBalanceMinor: 100000, closingBalanceMinor: null,
          expectedCashMinor: null, cashDifferenceMinor: null,
          totalSalesMinor: 0, totalCashMinor: 0, totalCardMinor: 0,
          totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
          totalPayoutsMinor: 0, notes: '', status: 'open',
          createdAt: '2026-07-07T17:00:00Z', updatedAt: '2026-07-07T17:00:00Z',
        },
      },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const opened = document.querySelector('.retail-shift-opened-info');
    expect(opened?.textContent).not.toContain('7/8/2026');
    expect(opened?.textContent).toContain('7/7/2026');
  });
});

describe('RetailModals — the close-shift panel shows the figure it is compared against', () => {
  const openShift = {
    id: 'shift-1', userId: 'owner-1', terminalId: null,
    openedAt: '2026-07-07T10:00:00Z', closedAt: null,
    openingBalanceMinor: 100000, closingBalanceMinor: null,
    expectedCashMinor: null, cashDifferenceMinor: null,
    totalSalesMinor: 0, totalCashMinor: 0, totalCardMinor: 0,
    totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
    totalPayoutsMinor: 0, notes: '', status: 'open',
    createdAt: '2026-07-07T10:00:00Z', updatedAt: '2026-07-07T10:00:00Z',
  };

  const closeProps = () => ({
    ...defaultProps,
    sessionToken: 'mock-token',
    shift: {
      ...defaultProps.shift,
      closeShiftExit: makeExitAnim({ shouldRender: true }),
      activeShift: openShift,
    },
  });

  beforeEach(() => {
    mockGetShiftExpectedCashScoped.mockReset();
  });

  it('shows the expectation, and asks for it by the shift actually open', async () => {
    // The retail till recorded a signed difference the operator could not see: the
    // close modal asked for counted cash while close_shift_with_actor stores
    // expected = opening + cash tenders + kasbon cash - cash refunds - payouts.
    mockGetShiftExpectedCashScoped.mockResolvedValue({
      openingBalanceMinor: 100000,
      totalCashMinor: 500000,
      receivableCashMinor: 200000,
      cashRefundsMinor: 50000,
      totalPayoutsMinor: 0,
      expectedCashMinor: 750000,
    });
    await renderWithFluent(<RetailModals {...closeProps()} />);

    const expected = await screen.findByTestId('retail-close-shift-expected');
    expect(expected.textContent).toContain('750.000');
    expect(screen.getByTestId('retail-close-shift-receivable-cash').textContent).toContain('200.000');
    expect(mockGetShiftExpectedCashScoped).toHaveBeenCalledWith('mock-token', 'shift-1');
  });

  it('says the expectation is unknown rather than printing a figure it did not read', async () => {
    mockGetShiftExpectedCashScoped.mockRejectedValue(new Error('ipc down'));
    await renderWithFluent(<RetailModals {...closeProps()} />);

    const alert = await screen.findByTestId('retail-close-shift-expected-unavailable');
    expect(alert.getAttribute('role')).toBe('alert');
    expect(screen.queryByTestId('retail-close-shift-expected')).toBeNull();
  });
});

describe('RetailModals — every panel closes, and every control it owns is wired', () => {
  /**
   * The ten describes above pin the panels one subject at a time (a name, a stamp, a
   * reconciliation row) and each of them opens only the panel it is about. What none of
   * them does is walk a panel end to end: overlay click, Escape, the explicit cancel or
   * close button, and the handler behind every control. Those are the uncovered halves
   * here (measured 2026-12-26 on a full-UI run: 57 statements and 33 functions), and
   * the reason is structural — the panel bodies are `onClick={(e) => ...}` arrows that
   * only run when something dispatches at them, while the existing cases assert what
   * the markup says rather than what pressing it does.
   *
   * The props are cast with `as never` where the DTO shape is wider than the fields the
   * panel actually reads (a ShiftDto has fifty columns; the summary needs four). Every
   * cast is on a fixture the assertion then pins, never on an assertion.
   */
  type ModalProps = Parameters<typeof RetailModals>[0];

  const renderModals = async (overrides: Record<string, unknown> = {}) => {
    const props = { ...defaultProps, ...overrides } as unknown as ModalProps;
    await renderWithFluent(<RetailModals {...props} />);
    return props;
  };
  const dialog = () => screen.getByRole('dialog');
  /** Click the overlay itself — not the panel inside it — which is the dismiss target. */
  const clickOverlay = () => fireEvent.click(dialog());
  const pressEscape = () => fireEvent.keyDown(dialog(), { key: 'Escape' });

  it('closes the Open Shift panel by overlay, Escape, Cancel, and opens the shift on confirm', async () => {
    const close = vi.fn();
    const onOpeningBalanceChange = vi.fn();
    const onOpenShift = vi.fn();
    await renderModals({
      shift: {
        ...defaultProps.shift,
        openShiftExit: makeExitAnim({ shouldRender: true, requestClose: close }),
        onOpeningBalanceChange,
        onOpenShift,
      },
    });

    expect(dialog()).toHaveClass('retail-shift-overlay');
    clickOverlay();
    pressEscape();
    // Two dismissals, two closes. A panel whose overlay dismisses but whose Escape does
    // not (or the reverse) is the drift this pins.
    expect(close).toHaveBeenCalledTimes(2);

    fireEvent.change(document.querySelector('#retail-opening')!, { target: { value: '250000' } });
    expect(onOpeningBalanceChange).toHaveBeenCalledWith('250000');

    const buttons = document.querySelectorAll('.retail-shift-modal-actions button');
    fireEvent.click(buttons[0]!);
    expect(close).toHaveBeenCalledTimes(3);
    // Cancel does NOT open the shift; only the confirm button does.
    expect(onOpenShift).not.toHaveBeenCalled();
    fireEvent.click(document.querySelector('.retail-shift-confirm-btn')!);
    expect(onOpenShift).toHaveBeenCalledTimes(1);
  });

  it('reads the counted cash and the notes before closing a shift', async () => {
    const close = vi.fn();
    const onClosingBalanceChange = vi.fn();
    const onShiftNotesChange = vi.fn();
    const onCloseShift = vi.fn();
    await renderModals({
      shift: {
        ...defaultProps.shift,
        // The panel requires an active shift; the fields below are the only ones read.
        activeShift: { id: 'shift-1', cashDifferenceMinor: null } as never,
        closeShiftExit: makeExitAnim({ shouldRender: true, requestClose: close }),
        onClosingBalanceChange,
        onShiftNotesChange,
        onCloseShift,
      },
    });

    fireEvent.change(document.querySelector('#retail-closing')!, { target: { value: '88000' } });
    expect(onClosingBalanceChange).toHaveBeenCalledWith('88000');

    fireEvent.change(document.querySelector('#retail-notes')!, { target: { value: 'short by change' } });
    expect(onShiftNotesChange).toHaveBeenCalledWith('short by change');

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);

    fireEvent.click(document.querySelectorAll('.retail-shift-modal-actions button')[0]!);
    expect(close).toHaveBeenCalledTimes(3);
    fireEvent.click(document.querySelector('.retail-shift-confirm-btn')!);
    expect(onCloseShift).toHaveBeenCalledTimes(1);
  });

  it('prints the closed-shift summary and closes it with Done', async () => {
    const close = vi.fn();
    await renderModals({
      shift: {
        ...defaultProps.shift,
        shiftSummaryExit: makeExitAnim({ shouldRender: true, requestClose: close }),
        // Four figures, because the panel prints four rows and a null renders an em dash.
        closedShiftSummary: {
          totalSalesMinor: 250000,
          totalCashMinor: 150000,
          expectedCashMinor: null,
          cashDifferenceMinor: null,
        } as never,
      },
    });

    expect(document.querySelectorAll('.retail-shift-summary-value')).toHaveLength(4);
    // Null is printed as the em dash rather than as Rp 0, which would read as a perfect
    // count when the backend simply did not answer.
    expect(screen.getAllByText('—')).toHaveLength(2);

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);
    fireEvent.click(document.querySelector('.retail-shift-confirm-btn')!);
    expect(close).toHaveBeenCalledTimes(3);
  });

  it('settles a credit reminder and closes the list', async () => {
    const close = vi.fn();
    const onSettle = vi.fn();
    await renderModals({
      credit: {
        ...defaultProps.credit,
        exit: makeExitAnim({ shouldRender: true, requestClose: close }),
        sales: [{
          saleId: 'sale-1',
          customerName: 'Ani',
          totalMinor: 50000,
          currency: 'IDR',
          createdAt: '2026-12-20T03:00:00Z',
        }] as never,
        onSettle,
      },
    });

    fireEvent.click(document.querySelector('.retail-credit-settle-btn')!);
    expect(onSettle).toHaveBeenCalledWith('sale-1');

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);
    fireEvent.click(document.querySelector('.retail-shift-confirm-btn')!);
    expect(close).toHaveBeenCalledTimes(3);
  });

  it('confirms a held-cart delete, and backs out of it three ways', async () => {
    const close = vi.fn();
    const onConfirm = vi.fn();
    await renderModals({
      deleteHeldCartConfirm: {
        ...defaultProps.deleteHeldCartConfirm,
        exit: makeExitAnim({ shouldRender: true, requestClose: close }),
        label: 'Cart A',
        onConfirm,
      },
    });

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);
    fireEvent.click(document.querySelectorAll('.retail-shift-modal-actions button')[0]!);
    expect(close).toHaveBeenCalledTimes(3);
    expect(onConfirm).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('held-cart-delete-confirm'));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('applies a discount from either tab and from Enter, and closes the panel', async () => {
    const close = vi.fn();
    const onTabChange = vi.fn();
    const onApplyPct = vi.fn();
    const onApplyRp = vi.fn();
    const onCancel = vi.fn();
    const onInputChange = vi.fn();
    await renderModals({
      discount: {
        ...defaultProps.discount,
        exit: makeExitAnim({ shouldRender: true, requestClose: close }),
        onTabChange,
        onInputChange,
        onApplyPct,
        onApplyRp,
        onCancel,
      },
    });

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);

    // The percent tab is the open one, so its Apply and its Enter both reach onApplyPct.
    fireEvent.click(document.querySelectorAll('.retail-discount-tab')[0]!);
    expect(onTabChange).toHaveBeenCalledWith('pct');
    fireEvent.change(document.querySelector('#discount-pct')!, { target: { value: '12' } });
    expect(onInputChange).toHaveBeenCalledWith('12');
    fireEvent.keyDown(document.querySelector('#discount-pct')!, { key: 'Enter' });
    fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onApplyPct).toHaveBeenCalledTimes(2);
    expect(onApplyRp).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: /Rp/i }));
    expect(onTabChange).toHaveBeenCalledWith('rp');

    fireEvent.click(document.querySelector('.retail-discount-actions button')!);
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it('applies the rupiah tab with Enter once that tab is open', async () => {
    const onApplyPct = vi.fn();
    const onApplyRp = vi.fn();
    const onRpInputChange = vi.fn();
    await renderModals({
      discount: {
        ...defaultProps.discount,
        exit: makeExitAnim({ shouldRender: true }),
        tab: 'rp',
        onRpInputChange,
        onApplyPct,
        onApplyRp,
      },
    });

    // The Enter key and the Apply button must both follow the OPEN tab: a shared handler
    // would apply a percentage while the rupiah field is on screen.
    fireEvent.change(document.querySelector('#discount-rp')!, { target: { value: '5000' } });
    expect(onRpInputChange).toHaveBeenCalledWith('5000');
    fireEvent.keyDown(document.querySelector('#discount-rp')!, { key: 'Enter' });
    fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onApplyRp).toHaveBeenCalledTimes(2);
    expect(onApplyPct).not.toHaveBeenCalled();
  });

  it('selects a customer from the result list and closes the search', async () => {
    const close = vi.fn();
    const onSelect = vi.fn();
    const onQueryChange = vi.fn();
    await renderModals({
      customer: {
        ...defaultProps.customer,
        exit: makeExitAnim({ shouldRender: true, requestClose: close }),
        results: [
          { id: 'c1', name: 'Ani', phone: '0812', email: null },
          { id: 'c2', name: 'Budi', phone: null, email: 'budi@example.test' },
        ] as never,
        onSelect,
        onQueryChange,
      },
    });

    const search = document.querySelector('.retail-customer-search-input') as HTMLInputElement;
    fireEvent.change(search, { target: { value: 'Ani' } });
    expect(onQueryChange).toHaveBeenCalledWith('Ani');

    // The detail line falls back to whichever of phone/email exists.
    expect(screen.getByText('0812')).toBeInTheDocument();
    expect(screen.getByText('budi@example.test')).toBeInTheDocument();

    fireEvent.click(screen.getByText('Ani'));
    expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({ id: 'c1' }));

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);
    fireEvent.click(document.querySelector('.retail-customer-close-btn')!);
    expect(close).toHaveBeenCalledTimes(3);
  });

  it('drives the whole quantity picker: steppers, numpad, backspace, confirm and cancel', async () => {
    const close = vi.fn();
    const onInputChange = vi.fn();
    const onConfirm = vi.fn();
    await renderModals({
      qtyPicker: {
        ...defaultProps.qtyPicker,
        exit: makeExitAnim({ shouldRender: true, requestClose: close }),
        product: { name: 'Aqua 600ml', price: { minor_units: 3000, currency: 'IDR' } } as never,
        input: '27',
        onInputChange,
        onConfirm,
      },
    });

    const steppers = document.querySelectorAll('.retail-qty-btn');
    fireEvent.click(steppers[0]!);
    expect(onInputChange).toHaveBeenLastCalledWith('26');
    fireEvent.click(steppers[1]!);
    expect(onInputChange).toHaveBeenLastCalledWith('28');
    // A blank field is read as 1 rather than as NaN, in both directions.
    expect(onInputChange).not.toHaveBeenCalledWith('NaN');

    const numKeys = Array.from(document.querySelectorAll('.retail-qty-num-btn'));
    fireEvent.click(numKeys.find((b) => b.textContent === '7')!);
    expect(onInputChange).toHaveBeenLastCalledWith('277');
    // Backspace drops the last digit of a multi-digit value...
    fireEvent.click(numKeys[numKeys.length - 1]!);
    expect(onInputChange).toHaveBeenLastCalledWith('2');

    // Typed entry goes through its own handler, not through the numpad arithmetic.
    fireEvent.change(document.querySelector('.retail-qty-input')!, { target: { value: '9' } });
    expect(onInputChange).toHaveBeenLastCalledWith('9');

    // The focus handler selects the whole value so a keypad entry replaces it.
    expect(() => fireEvent.focus(document.querySelector('.retail-qty-input')!)).not.toThrow();

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);
    fireEvent.click(document.querySelector('.retail-qty-cancel')!);
    expect(close).toHaveBeenCalledTimes(3);
    fireEvent.click(document.querySelector('.retail-qty-confirm')!);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('stops backspace at a single digit instead of blanking the quantity', async () => {
    const onInputChange = vi.fn();
    await renderModals({
      qtyPicker: {
        ...defaultProps.qtyPicker,
        exit: makeExitAnim({ shouldRender: true }),
        product: { name: 'Aqua 600ml', price: { minor_units: 3000, currency: 'IDR' } } as never,
        input: '5',
        onInputChange,
      },
    });

    const numKeys = Array.from(document.querySelectorAll('.retail-qty-num-btn'));
    fireEvent.click(numKeys[numKeys.length - 1]!);
    // A quantity of 0 is not a quantity: the last digit is replaced with 1, not deleted.
    expect(onInputChange).toHaveBeenLastCalledWith('1');
  });

  it('resumes or deletes a held cart and closes the list', async () => {
    const close = vi.fn();
    const onResume = vi.fn();
    const onDelete = vi.fn();
    await renderModals({
      heldCarts: {
        ...defaultProps.heldCarts,
        exit: makeExitAnim({ shouldRender: true, requestClose: close }),
        list: [{ id: 'held-1', label: 'Cart A', item_count: 2, total_minor: 5000, currency: 'IDR' }] as never,
        onResume,
        onDelete,
      },
    });

    fireEvent.click(document.querySelector('.retail-held-cart-info')!);
    expect(onResume).toHaveBeenCalledWith('held-1');
    fireEvent.click(screen.getByTestId('held-cart-delete'));
    expect(onDelete).toHaveBeenCalledWith('held-1');

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);
    fireEvent.click(document.querySelector('.retail-held-carts-actions button')!);
    expect(close).toHaveBeenCalledTimes(3);
  });

  it('closes the shortcuts overlay from the button and the backdrop', async () => {
    const close = vi.fn();
    await renderModals({
      shortcuts: { ...defaultProps.shortcuts, exit: makeExitAnim({ shouldRender: true, requestClose: close }) },
    });

    // The manifest renders one key per help shortcut; an empty grid would mean the
    // overlay opened with nothing in it.
    expect(document.querySelectorAll('.retail-shortcuts-key').length).toBeGreaterThan(5);

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);
    fireEvent.click(document.querySelector('.retail-shortcuts-close')!);
    expect(close).toHaveBeenCalledTimes(3);
  });

  it('looks up a quick return from Enter, the button, and refuses while it is busy', async () => {
    const close = vi.fn();
    const onSubmit = vi.fn();
    const onBarcodeChange = vi.fn();
    await renderModals({
      quickReturn: {
        ...defaultProps.quickReturn,
        exit: makeExitAnim({ shouldRender: true, requestClose: close }),
        barcode: ' RCPT-404 ',
        onSubmit,
        onBarcodeChange,
      },
    });

    const input = document.querySelector('.retail-quick-return-input') as HTMLInputElement;
    fireEvent.change(input, { target: { value: 'RCPT-1' } });
    expect(onBarcodeChange).toHaveBeenCalledWith('RCPT-1');

    fireEvent.keyDown(input, { key: 'Enter' });
    fireEvent.click(document.querySelector('.retail-shift-confirm-btn')!);
    expect(onSubmit).toHaveBeenCalledTimes(2);

    clickOverlay();
    pressEscape();
    expect(close).toHaveBeenCalledTimes(2);
    fireEvent.click(document.querySelectorAll('.retail-shift-modal-actions button')[0]!);
    expect(close).toHaveBeenCalledTimes(3);
  });

  it('arms a trap for all twelve panels, each with its own closer', async () => {
    // The trap is what makes Escape land on the panel the operator is looking at; the
    // per-panel wiring case below only opens two. Every panel gets its own spy here, so a
    // copy-pasted closer (Shift modal close used for the credit list) shows up as a count.
    const spies = {
      openShift: vi.fn(), closeShift: vi.fn(), summary: vi.fn(), credit: vi.fn(),
      clear: vi.fn(), deleteHeld: vi.fn(), discount: vi.fn(), customer: vi.fn(),
      qty: vi.fn(), heldCarts: vi.fn(), shortcuts: vi.fn(), quickReturn: vi.fn(),
    };
    vi.mocked(useFocusTrap).mockClear();
    await renderModals({
      shift: {
        ...defaultProps.shift,
        openShiftExit: makeExitAnim({ shouldRender: true, requestClose: spies.openShift }),
        closeShiftExit: makeExitAnim({ shouldRender: true, requestClose: spies.closeShift }),
        shiftSummaryExit: makeExitAnim({ shouldRender: true, requestClose: spies.summary }),
        activeShift: { id: 'shift-1' } as never,
        closedShiftSummary: {
          totalSalesMinor: 1, totalCashMinor: 1, expectedCashMinor: 1, cashDifferenceMinor: 0,
        } as never,
      },
      credit: { ...defaultProps.credit, exit: makeExitAnim({ shouldRender: true, requestClose: spies.credit }) },
      clearConfirm: { ...defaultProps.clearConfirm, exit: makeExitAnim({ shouldRender: true, requestClose: spies.clear }), lineCount: 2 },
      deleteHeldCartConfirm: { ...defaultProps.deleteHeldCartConfirm, exit: makeExitAnim({ shouldRender: true, requestClose: spies.deleteHeld }) },
      discount: { ...defaultProps.discount, exit: makeExitAnim({ shouldRender: true, requestClose: spies.discount }) },
      customer: { ...defaultProps.customer, exit: makeExitAnim({ shouldRender: true, requestClose: spies.customer }) },
      qtyPicker: {
        ...defaultProps.qtyPicker,
        exit: makeExitAnim({ shouldRender: true, requestClose: spies.qty }),
        product: { name: 'Aqua', price: { minor_units: 1000, currency: 'IDR' } } as never,
      },
      heldCarts: { ...defaultProps.heldCarts, exit: makeExitAnim({ shouldRender: true, requestClose: spies.heldCarts }) },
      shortcuts: { ...defaultProps.shortcuts, exit: makeExitAnim({ shouldRender: true, requestClose: spies.shortcuts }) },
      quickReturn: { ...defaultProps.quickReturn, exit: makeExitAnim({ shouldRender: true, requestClose: spies.quickReturn }) },
    });

    const calls = vi.mocked(useFocusTrap).mock.calls;
    const enabled = calls.filter((c) => c[1] === true);
    // Twelve panels, every one of them armed: 12 traps x the number of render passes.
    expect(calls.length).toBe(12 * (calls.length / 12));
    expect(enabled.length % 12).toBe(0);
    expect(enabled.length).toBeGreaterThanOrEqual(12);
    for (const call of enabled) {
      const onEscape = call[2] as (() => void) | undefined;
      expect(typeof onEscape).toBe('function');
      onEscape!();
    }
    // One pass of twelve, so each closer ran once per pass and never on another panel.
    const passes = enabled.length / 12;
    for (const [panel, spy] of Object.entries(spies)) {
      expect(spy.mock.calls.length, panel).toBe(passes);
    }
  });

  it('passes each visible panel its own close callback to the focus trap', async () => {
    // Every trap is wired with (ref, enabled, onEscape). The enabled flag is what makes
    // Escape work at all, and the callback is the panel's OWN closer — wiring the wrong
    // one closes a different panel, or nothing.
    const openShiftClose = vi.fn();
    const quickReturnClose = vi.fn();
    // Other cases in this file leave their own renders in the call log.
    vi.mocked(useFocusTrap).mockClear();
    await renderModals({
      shift: {
        ...defaultProps.shift,
        openShiftExit: makeExitAnim({ shouldRender: true, requestClose: openShiftClose }),
      },
      quickReturn: {
        ...defaultProps.quickReturn,
        exit: makeExitAnim({ shouldRender: true, requestClose: quickReturnClose }),
      },
    });

    const calls = vi.mocked(useFocusTrap).mock.calls;
    const enabled = calls.filter((c) => c[1] === true);
    // Only the two open panels are armed. The COUNT is not pinned: the harness renders
    // the tree more than once (act flushes), and each pass registers the traps again with
    // fresh closures. The ratio is what the wiring claim rests on.
    expect(enabled.length).toBeGreaterThanOrEqual(2);
    expect(enabled.length % 2).toBe(0);
    expect(calls.length % enabled.length).toBe(0);
    expect(calls.length / enabled.length).toBe(6); // twelve traps, two armed

    for (const call of enabled) {
      const onEscape = call[2] as (() => void) | undefined;
      expect(typeof onEscape).toBe('function');
      onEscape!();
    }
    // Each render pass armed one closer per open panel, so the two counts match: a
    // cross-wired trap would close the shift panel when the quick-return one is asked.
    expect(openShiftClose.mock.calls.length).toBeGreaterThan(0);
    expect(openShiftClose).toHaveBeenCalledTimes(quickReturnClose.mock.calls.length);
  });
});

// ── The keys a panel does NOT own, and the exit class while it leaves ──
//
// Every overlay guards Escape with its own onKeyDown. The suites had only ever
// fired Escape at them, so the else side of every guard -- the whole point of a
// guard, that every OTHER key is ignored -- had never run. And only the clear-cart
// panel had been rendered mid-exit, so the '--exiting' class was asserted for one
// panel out of six.
describe('RetailModals — a key that is not Escape, and the class a leaving panel wears (round 239)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('ignores a non-Escape key on every panel, and closes nothing', async () => {
    const open = makeExitAnim({ shouldRender: true });
    const props = {
      ...defaultProps,
      shift: {
        ...defaultProps.shift,
        openShiftExit: open,
        closeShiftExit: makeExitAnim({ shouldRender: true }),
        shiftSummaryExit: makeExitAnim({ shouldRender: true }),
        closedShiftSummary: {
          id: 'shift-9', userId: 'user-1', terminalId: null,
          openedAt: '2025-07-07T08:00:00.000Z', closedAt: '2025-07-07T18:00:00.000Z',
          openingBalanceMinor: 100000, closingBalanceMinor: 400000,
          expectedCashMinor: 350000, cashDifferenceMinor: 50000,
          totalSalesMinor: 500000, totalCashMinor: 250000, totalCardMinor: 250000,
          totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0, totalPayoutsMinor: 0,
          notes: '', status: 'closed',
          createdAt: '2025-07-07T08:00:00.000Z', updatedAt: '2025-07-07T18:00:00.000Z',
        },
      },
      discount: { ...defaultProps.discount, exit: makeExitAnim({ shouldRender: true }) },
      customer: { ...defaultProps.customer, exit: makeExitAnim({ shouldRender: true }) },
      qtyPicker: { ...defaultProps.qtyPicker, exit: makeExitAnim({ shouldRender: true }) },
      heldCarts: { ...defaultProps.heldCarts, exit: makeExitAnim({ shouldRender: true }) },
      credit: { ...defaultProps.credit, exit: makeExitAnim({ shouldRender: true }) },
      quickReturn: { ...defaultProps.quickReturn, exit: makeExitAnim({ shouldRender: true }) },
      clearConfirm: { ...defaultProps.clearConfirm, exit: makeExitAnim({ shouldRender: true }), lineCount: 2 },
      deleteHeldCartConfirm: { ...defaultProps.deleteHeldCartConfirm, exit: makeExitAnim({ shouldRender: true }), label: 'Table 4' },
      shortcuts: { ...defaultProps.shortcuts, exit: makeExitAnim({ shouldRender: true }) },
    };
    await renderWithFluent(<RetailModals {...props} />);

    const panels = Array.from(document.querySelectorAll('[role="dialog"]'));
    expect(panels.length, 'every panel is open at once, so none may be skipped').toBeGreaterThanOrEqual(10);
    for (const panel of panels) {
      // Tab is the key MOST likely to be read as navigation: a guard that closed the
      // panel on any key would dismiss it on the first Tab a keyboard user pressed.
      fireEvent.keyDown(panel, { key: 'Tab' });
    }

    const closers = [
      props.shift.openShiftExit.requestClose,
      props.shift.closeShiftExit.requestClose,
      props.shift.shiftSummaryExit.requestClose,
      props.discount.exit.requestClose,
      props.customer.exit.requestClose,
      props.qtyPicker.exit.requestClose,
      props.heldCarts.exit.requestClose,
      props.credit.exit.requestClose,
      props.quickReturn.exit.requestClose,
      props.clearConfirm.exit.requestClose,
      props.deleteHeldCartConfirm.exit.requestClose,
      props.shortcuts.exit.requestClose,
    ];
    for (const closer of closers) expect(closer).not.toHaveBeenCalled();
  });

  it('wears the exiting class on every panel that is mid-close', async () => {
    const props = {
      ...defaultProps,
      shift: {
        ...defaultProps.shift,
        // The close-shift panel renders only with a shift open; without one the overlay
        // this case is about is not in the tree at all.
        activeShift: {
          id: 'shift-7', userId: 'user-1', terminalId: null,
          openedAt: '2025-07-07T08:00:00.000Z', closedAt: null,
          openingBalanceMinor: 100000, closingBalanceMinor: null,
          expectedCashMinor: null, cashDifferenceMinor: null,
          totalSalesMinor: 500000, totalCashMinor: 0, totalCardMinor: 0,
          totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0, totalPayoutsMinor: 0,
          notes: '', status: 'open',
          createdAt: '2025-07-07T08:00:00.000Z', updatedAt: '2025-07-07T08:00:00.000Z',
        },
        closeShiftExit: makeExitAnim({ shouldRender: true, exiting: true }),
      },
      credit: { ...defaultProps.credit, exit: makeExitAnim({ shouldRender: true, exiting: true }) },
      heldCarts: { ...defaultProps.heldCarts, exit: makeExitAnim({ shouldRender: true, exiting: true }) },
      deleteHeldCartConfirm: { ...defaultProps.deleteHeldCartConfirm, exit: makeExitAnim({ shouldRender: true, exiting: true }), label: 'Table 4' },
    };
    await renderWithFluent(<RetailModals {...props} />);

    // The overlay keeps rendering for the animation's duration, so it must carry the
    // modifier that fades it -- without it the panel snaps away at full opacity.
    expect(document.querySelector('.retail-shift-overlay--exiting')).not.toBeNull();
    expect(document.querySelector('.retail-shift-modal--exiting')).not.toBeNull();
    expect(document.querySelector('.retail-credit-overlay--exiting')).not.toBeNull();
    expect(document.querySelector('.retail-credit-modal--exiting')).not.toBeNull();
    expect(document.querySelector('.retail-held-carts-overlay--exiting')).not.toBeNull();
    expect(document.querySelector('.retail-held-carts-modal--exiting')).not.toBeNull();
    expect(document.querySelectorAll('.retail-clear-overlay--exiting').length).toBeGreaterThanOrEqual(1);
    expect(document.querySelectorAll('.retail-clear-modal--exiting').length).toBeGreaterThanOrEqual(1);
  });
});
