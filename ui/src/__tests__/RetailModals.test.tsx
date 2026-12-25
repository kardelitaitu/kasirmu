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
