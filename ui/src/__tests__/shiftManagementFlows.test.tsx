/**
 * ShiftManagementScreen write paths, dismissal paths and cancelled reads.
 *
 * The sibling ShiftManagementScreen.test.tsx covers the read contracts (the three
 * unanswered-read states and the backend drawer expectation). It never submits a
 * write, so every handler body was unexecuted: opening a shift, closing one,
 * the closed-shift summary, and every way out of a modal. These cases drive them.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within, fireEvent, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { withFluent } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import shiftsFtl from '@/locales/shifts.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const {
  mockListShifts,
  mockGetActiveShift,
  mockOpenShift,
  mockCloseShift,
  mockGetShiftReport,
  mockCreateCashPayout,
  mockGetShiftExpectedCash,
  workspaceState,
} = vi.hoisted(() => ({
  workspaceState: { token: 'tok-1' },
  mockListShifts: vi.fn(),
  mockGetActiveShift: vi.fn(),
  mockOpenShift: vi.fn(),
  mockCloseShift: vi.fn(),
  mockGetShiftReport: vi.fn(),
  mockCreateCashPayout: vi.fn(),
  mockGetShiftExpectedCash: vi.fn(),
}));

vi.mock('@/api/shifts', () => ({
  listShiftsScoped: (...args: unknown[]) => mockListShifts(...args),
  getActiveShiftScoped: (...args: unknown[]) => mockGetActiveShift(...args),
  openShiftScoped: (...args: unknown[]) => mockOpenShift(...args),
  closeShiftScoped: (...args: unknown[]) => mockCloseShift(...args),
  getShiftReportScoped: (...args: unknown[]) => mockGetShiftReport(...args),
  createCashPayoutScoped: (...args: unknown[]) => mockCreateCashPayout(...args),
  getShiftExpectedCashScoped: (...args: unknown[]) => mockGetShiftExpectedCash(...args),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({ session: { user_id: 'user-1', display_name: 'Cashier', role_name: 'cashier' } }),
}));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: workspaceState.token }),
}));
vi.mock('@/contexts/CurrencyContext', () => ({
  useCurrency: () => ({ currency: 'IDR', setCurrency: vi.fn(), loading: false }),
}));

import ShiftManagementScreen from '@/features/shifts/ShiftManagementScreen';

const TOKEN = 'tok-1';

const activeShift = {
  id: 'shift-1', userId: 'user-1', terminalId: null,
  openedAt: '2026-07-07T08:00:00.000Z', closedAt: null as string | null,
  openingBalanceMinor: 50000, closingBalanceMinor: null as number | null,
  expectedCashMinor: 55000, cashDifferenceMinor: null as number | null,
  totalSalesMinor: 150000, totalCashMinor: 80000, totalCardMinor: 70000,
  totalOtherMinor: 0, totalVoidsMinor: 0, totalRefundsMinor: 0,
  totalPayoutsMinor: 0, notes: '', status: 'open',
  createdAt: '2026-07-07T08:00:00.000Z', updatedAt: '2026-07-07T08:00:00.000Z',
};

const closedShift = {
  ...activeShift,
  status: 'closed',
  closedAt: '2026-07-07T18:00:00.000Z',
  closingBalanceMinor: 60000,
  cashDifferenceMinor: -5000,
  notes: 'short by change',
};

// The shift the NEXT session (tok-2) has open. Its opening float differs
// from shift-1's so a stale write landing on tok-2's screen is visible as
// the wrong till's figures, not just a missing card.
const otherSessionShift = {
  ...activeShift,
  id: 'shift-9',
  userId: 'user-2',
  openingBalanceMinor: 99000,
};

const reportPayload = {
  paymentBreakdown: [{ method: 'cash', count: 2, totalMinor: 100000 }],
  hourlyBreakdown: [{ hour: 9, saleCount: 1, totalMinor: 50000 }],
  cashPayouts: [{ id: 'payout-1', shiftId: 'shift-2', amountMinor: 20000, reason: 'bank drop', createdAt: '2026-07-06T21:00:00.000Z' }],
  saleCount: 2, voidCount: 0, refundCount: 0,
  cogsMinor: 30000, grossProfitMinor: 70000, grossMarginPercent: 70,
};

const expectedCashPayload = {
  openingBalanceMinor: 50000,
  totalCashMinor: 80000,
  receivableCashMinor: 0,
  cashRefundsMinor: 0,
  totalPayoutsMinor: 0,
  expectedCashMinor: 130000,
};

function renderScreen() {
  return renderWithFluentSync(
    <ToastProvider><ShiftManagementScreen /></ToastProvider>,
    shiftsFtl,
    sharedFtl,
  );
}

const modalCloseButton = (root: HTMLElement) => {
  const btn = root.querySelector('.shift-mgmt-modal-close');
  if (!btn) throw new Error('no modal close button');
  return btn as HTMLElement;
};

beforeEach(() => {
  vi.clearAllMocks();
  workspaceState.token = TOKEN;
  mockListShifts.mockResolvedValue([]);
  mockGetActiveShift.mockResolvedValue(null);
  mockOpenShift.mockResolvedValue(activeShift);
  mockCloseShift.mockResolvedValue(closedShift);
  mockGetShiftReport.mockResolvedValue(reportPayload);
  mockCreateCashPayout.mockResolvedValue(undefined);
  mockGetShiftExpectedCash.mockResolvedValue(expectedCashPayload);
});

describe('ShiftManagementScreen write and dismissal flows', () => {
  // ── Opening a shift ───────────────────────────────────────────────

  /** Render with no active shift and open the Open Shift dialog. */
  async function openOpenDialog() {
    const user = userEvent.setup();
    renderScreen();
    await user.click(await screen.findByRole('button', { name: 'Open Shift' }));
    const dialog = await screen.findByRole('dialog', { name: 'Open shift' });
    return { user, dialog };
  }

  it('ignores a superseded load that answers after a session switch', async () => {
    // A store/cashier switch changes the session token while the first load
    // is still in flight, so a second load starts. If the slower FIRST load
    // lands last it must not resurrect the previous session's active shift:
    // the card's Payout/Close actions would then act on a shift that does
    // not belong to the signed-in session. Same stale-read class the POS
    // shift hook guards with its sequence ref.
    let resolveFirstList: ((v: unknown) => void) | undefined;
    let resolveFirstActive: ((v: unknown) => void) | undefined;
    mockListShifts.mockImplementationOnce(
      () => new Promise((resolve) => { resolveFirstList = resolve; }),
    );
    mockGetActiveShift.mockImplementationOnce(
      () => new Promise((resolve) => { resolveFirstActive = resolve; }),
    );

    const result = renderScreen();
    await waitFor(() => {
      expect(mockGetActiveShift).toHaveBeenCalledWith(TOKEN);
    });

    // Session switches; the new session has no open shift.
    workspaceState.token = 'tok-2';
    result.rerender(
      withFluent(
        <ToastProvider><ShiftManagementScreen /></ToastProvider>,
        shiftsFtl,
        sharedFtl,
      ),
    );
    expect(await screen.findByText('No active shift')).toBeTruthy();
    expect(mockGetActiveShift).toHaveBeenCalledWith('tok-2');

    // The superseded first load finally answers, carrying an open shift.
    await act(async () => {
      resolveFirstList?.([activeShift]);
      resolveFirstActive?.(activeShift);
    });

    expect(screen.getByText('No active shift')).toBeTruthy();
    expect(screen.queryByText('Active Shift')).toBeNull();
  });

  // -- Stale write outcomes after a session switch -------------------
  // The load above is sequence-guarded, but the three write handlers
  // adopted their outcome unconditionally: a write started under tok-1
  // that resolved after a hot-swap to tok-2 applied tok-1's result to
  // tok-2's till. Same stale-write class usePosShifts guards with its
  // session-identity ref; the write itself already happened server-side
  // under tok-1, only its adoption by tok-2's screen is refused.

  function switchSession(result: ReturnType<typeof renderScreen>) {
    workspaceState.token = 'tok-2';
    result.rerender(
      withFluent(
        <ToastProvider><ShiftManagementScreen /></ToastProvider>,
        shiftsFtl,
        sharedFtl,
      ),
    );
  }

  /** Reads answer per session: tok-1 sees shift-1, tok-2 sees shift-9
   *  active with an empty history, so shift-9's float renders once. */
  function readsPerSession() {
    mockListShifts.mockImplementation(async (token: string) =>
      token === 'tok-2' ? [] : [activeShift]);
    mockGetActiveShift.mockImplementation(async (token: string) =>
      token === 'tok-2' ? otherSessionShift : activeShift);
  }

  it('does not reload under the previous session when its open lands late', async () => {
    // tok-2 has no open shift. If tok-1's late open success is adopted it
    // calls the load captured under tok-1, which re-reads with tok-1 and
    // installs tok-1's newly opened shift as tok-2's active till.
    let tok1Opened = false;
    mockListShifts.mockImplementation(async (token: string) =>
      token === 'tok-2' ? [] : tok1Opened ? [activeShift] : []);
    mockGetActiveShift.mockImplementation(async (token: string) =>
      token === 'tok-2' ? null : tok1Opened ? activeShift : null);
    let releaseOpen: ((v: unknown) => void) | undefined;
    mockOpenShift.mockImplementation(
      () => new Promise((resolve) => { releaseOpen = resolve; }),
    );

    const user = userEvent.setup();
    const result = renderScreen();
    await user.click(await screen.findByRole('button', { name: 'Open Shift' }));
    const dialog = await screen.findByRole('dialog', { name: 'Open shift' });
    fireEvent.change(screen.getByLabelText('Opening balance'), { target: { value: '250000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Open Shift' }));
    expect(mockOpenShift).toHaveBeenCalledWith(TOKEN, 250000);

    switchSession(result);
    expect(await screen.findByText('No active shift')).toBeTruthy();

    tok1Opened = true;
    await act(async () => { releaseOpen?.(activeShift); });

    expect(screen.getByText('No active shift')).toBeTruthy();
    expect(screen.queryByText('Active Shift')).toBeNull();
    // The only tok-1 list read is the initial load: no stale reload.
    expect(mockListShifts.mock.calls.filter(([t]) => t === TOKEN)).toHaveLength(1);
  });

  it('does not null the new session shift when the previous close lands late', async () => {
    readsPerSession();
    let releaseClose: ((v: unknown) => void) | undefined;
    mockCloseShift.mockImplementation(
      () => new Promise((resolve) => { releaseClose = resolve; }),
    );

    const user = userEvent.setup();
    const result = renderScreen();
    await user.click(await screen.findByLabelText('Close active shift'));
    const dialog = await screen.findByRole('dialog', { name: 'Close shift' });
    fireEvent.change(screen.getByLabelText('Closing balance'), { target: { value: '60000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Close Shift' }));
    expect(mockCloseShift).toHaveBeenCalledWith(TOKEN, 'shift-1', 60000, null);

    switchSession(result);
    // tok-2's own till is on screen now, opening float and all.
    expect(await screen.findByText(/Rp 99[.,]000/)).toBeTruthy();

    await act(async () => { releaseClose?.(closedShift); });

    // No summary for tok-1's close, and tok-2's shift was not nulled.
    expect(screen.queryByRole('dialog', { name: 'Shift closed summary' })).toBeNull();
    expect(screen.getByText('Active Shift')).toBeTruthy();
    expect(screen.getByText(/Rp 99[.,]000/)).toBeTruthy();
  });

  it('does not reload under the previous session when its payout lands late', async () => {
    readsPerSession();
    let releasePayout: ((v: unknown) => void) | undefined;
    mockCreateCashPayout.mockImplementation(
      () => new Promise((resolve) => { releasePayout = resolve; }),
    );

    const user = userEvent.setup();
    const result = renderScreen();
    await user.click(await screen.findByLabelText('Record cash payout'));
    const dialog = await screen.findByRole('dialog', { name: 'Record cash payout' });
    fireEvent.change(screen.getByLabelText('Payout amount'), { target: { value: '20000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Record Payout' }));
    expect(mockCreateCashPayout).toHaveBeenCalledWith(TOKEN, 'shift-1', 20000, 'safe drop');

    switchSession(result);
    expect(await screen.findByText(/Rp 99[.,]000/)).toBeTruthy();

    await act(async () => { releasePayout?.(undefined); });

    // tok-2's till stays on screen; the payout's captured tok-1 load
    // never re-reads, so shift-1's figures cannot replace shift-9's.
    expect(screen.getByText('Active Shift')).toBeTruthy();
    expect(screen.getByText(/Rp 99[.,]000/)).toBeTruthy();
    expect(mockListShifts.mock.calls.filter(([t]) => t === TOKEN)).toHaveLength(1);
  });

  it('does not surface the previous session payout refusal after a switch', async () => {
    readsPerSession();
    let rejectPayout: ((e: unknown) => void) | undefined;
    mockCreateCashPayout.mockImplementation(
      () => new Promise((_resolve, reject) => { rejectPayout = reject; }),
    );

    const user = userEvent.setup();
    const result = renderScreen();
    await user.click(await screen.findByLabelText('Record cash payout'));
    const dialog = await screen.findByRole('dialog', { name: 'Record cash payout' });
    fireEvent.change(screen.getByLabelText('Payout amount'), { target: { value: '20000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Record Payout' }));
    expect(mockCreateCashPayout).toHaveBeenCalledWith(TOKEN, 'shift-1', 20000, 'safe drop');

    switchSession(result);
    expect(await screen.findByText(/Rp 99[.,]000/)).toBeTruthy();

    await act(async () => { rejectPayout?.(new Error('db busy')); });

    // tok-1's refusal must not banner tok-2's screen as its own failure.
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.getByText('Active Shift')).toBeTruthy();
  });

  it('closes a payout dialog typed under the previous session instead of paying out of the new shift', async () => {
    // The write guards above refuse to ADOPT a tok-1 write that lands after
    // the switch. A dialog merely OPEN across the switch was not covered:
    // the amount/reason typed against shift-1 stayed on screen while the
    // active shift underneath became tok-2's shift-9, so pressing Record
    // Payout then removed tok-1's figure from tok-2's drawer.
    readsPerSession();
    const user = userEvent.setup();
    const result = renderScreen();
    await user.click(await screen.findByLabelText('Record cash payout'));
    const dialog = await screen.findByRole('dialog', { name: 'Record cash payout' });
    fireEvent.change(screen.getByLabelText('Payout amount'), { target: { value: '20000' } });
    fireEvent.change(screen.getByLabelText('Payout reason'), { target: { value: 'bank drop' } });
    expect(within(dialog).getByRole('button', { name: 'Record Payout' })).toBeEnabled();

    switchSession(result);

    // tok-2's till is on screen and tok-1's form left with its session:
    // no submit remains that could pay the typed 20000 out of shift-9.
    expect(await screen.findByText(/Rp 99[.,]000/)).toBeTruthy();
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Record cash payout' })).not.toBeInTheDocument();
    });
    expect(mockCreateCashPayout).not.toHaveBeenCalled();
  });

  it('does not show the previous session closed-shift summary to the new session', async () => {
    // Same carryover, read side: the summary is tok-1's reconciliation and
    // it also gates tok-2's active/no-active banners, so leaving it up
    // hides tok-2's own till behind tok-1's figures until Done is pressed.
    readsPerSession();
    const user = userEvent.setup();
    const result = renderScreen();
    await user.click(await screen.findByLabelText('Close active shift'));
    const dialog = await screen.findByRole('dialog', { name: 'Close shift' });
    fireEvent.change(screen.getByLabelText('Closing balance'), { target: { value: '60000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Close Shift' }));
    await screen.findByRole('dialog', { name: 'Shift closed summary' });

    switchSession(result);

    expect(await screen.findByText(/Rp 99[.,]000/)).toBeTruthy();
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Shift closed summary' })).not.toBeInTheDocument();
    });
    expect(screen.getByText('Active Shift')).toBeTruthy();
  });

  it('opens a shift with the typed float and re-reads the screen', async () => {
    const { user, dialog } = await openOpenDialog();

    fireEvent.change(screen.getByLabelText('Opening balance'), { target: { value: '250000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Open Shift' }));

    await waitFor(() => {
      expect(mockOpenShift).toHaveBeenCalledWith(TOKEN, 250000);
    });
    // Success closes the dialog and reloads, so the new active shift is shown
    // from the backend rather than from the row the write happened to return.
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Open shift' })).not.toBeInTheDocument();
    });
    expect(mockListShifts.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it('opens a shift with an empty float as zero', async () => {
    const { user, dialog } = await openOpenDialog();
    await user.click(within(dialog).getByRole('button', { name: 'Open Shift' }));

    await waitFor(() => {
      expect(mockOpenShift).toHaveBeenCalledWith(TOKEN, 0);
    });
  });

  it('refuses a negative float instead of sending it', async () => {
    const { user, dialog } = await openOpenDialog();

    // fireEvent, not userEvent: type=number filters keystrokes, while a negative
    // opening balance is exactly the value the handler must reject.
    fireEvent.change(screen.getByLabelText('Opening balance'), { target: { value: '-5' } });
    await user.click(within(dialog).getByRole('button', { name: 'Open Shift' }));

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Opening balance must be a whole, non-negative number',
      );
    });
    expect(mockOpenShift).not.toHaveBeenCalled();
    // The dialog stays open so the typed value is not lost.
    expect(screen.getByRole('dialog', { name: 'Open shift' })).toBeInTheDocument();
  });

  it('keeps the open dialog and the typed float when the write fails', async () => {
    const { user, dialog } = await openOpenDialog();
    mockOpenShift.mockRejectedValue(new Error('db busy'));

    fireEvent.change(screen.getByLabelText('Opening balance'), { target: { value: '250000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Open Shift' }));

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to open shift');
    });
    expect(screen.getByLabelText('Opening balance')).toHaveValue(250000);
    expect(mockListShifts).toHaveBeenCalledTimes(1);
  });

  it('surfaces a load failure that throws before any promise exists', async () => {
    // The two reads are handed to settleRead, which cannot reject -- but the
    // call itself can throw synchronously (a missing session token does). That
    // throw never becomes a promise, so it reaches load()'s catch, not the
    // settled-read branches. Neither read was answered, so the catch must
    // record BOTH as unknown: a toast beside the no-active banner still
    // invites opening a second shift, and beside the empty history it still
    // claims the store has none.
    const user = userEvent.setup();
    mockListShifts.mockImplementation(() => { throw new Error('no session'); });

    renderScreen();

    await waitFor(() => {
      expect(screen.getAllByText('Failed to load shifts').length).toBeGreaterThanOrEqual(1);
    });
    expect(screen.queryByText('No active shift')).not.toBeInTheDocument();
    expect(screen.queryByText('Open Shift')).not.toBeInTheDocument();
    expect(screen.queryByText('No shifts recorded yet.')).not.toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Retry' })).toHaveLength(2);

    // The unknown state is not sticky: once the read can be asked again and
    // answers "none", the no-active banner is an honest claim again.
    mockListShifts.mockResolvedValue([]);
    await user.click(screen.getAllByRole('button', { name: 'Retry' })[0]!);
    await waitFor(() => {
      expect(screen.getByText('No active shift')).toBeInTheDocument();
    });
  });

  it('records both reads unknown when the SECOND read throws synchronously', async () => {
    // The list call is evaluated first and its promise exists, but the
    // active-shift call throwing while the Promise.all argument is built
    // discards that answer unapplied -- so the list is just as unanswered
    // on screen as the active shift is, and neither empty claim may render.
    mockListShifts.mockResolvedValue([]);
    mockGetActiveShift.mockImplementation(() => { throw new Error('no session'); });

    renderScreen();

    await waitFor(() => {
      expect(screen.getAllByText('Failed to load shifts').length).toBeGreaterThanOrEqual(1);
    });
    expect(screen.queryByText('No active shift')).not.toBeInTheDocument();
    expect(screen.queryByText('Open Shift')).not.toBeInTheDocument();
    expect(screen.queryByText('No shifts recorded yet.')).not.toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Retry' })).toHaveLength(2);
  });

  it('opens a shift once for a double click while the first is in flight', async () => {
    let releaseOpen: ((v: unknown) => void) | undefined;
    mockOpenShift.mockImplementation(() => new Promise((resolve) => { releaseOpen = resolve; }));
    const { dialog } = await openOpenDialog();
    fireEvent.change(screen.getByLabelText('Opening balance'), { target: { value: '250000' } });

    // Two dispatches in ONE task, before React can commit the disabled state:
    // the ref guard is the only thing standing between them and two shifts.
    const confirm = within(dialog).getByRole('button', { name: 'Open Shift' });
    await act(async () => {
      fireEvent.click(confirm);
      confirm.removeAttribute('disabled');
      fireEvent.click(confirm);
    });

    expect(mockOpenShift).toHaveBeenCalledTimes(1);
    releaseOpen?.(activeShift);
    await waitFor(() => {
      expect(mockOpenShift).toHaveBeenCalledTimes(1);
    });
  });

  // ── Closing a shift ───────────────────────────────────────────────

  /** Render with the active shift and open the Close Shift dialog. */
  async function openCloseDialog() {
    mockListShifts.mockResolvedValue([activeShift]);
    mockGetActiveShift.mockResolvedValue(activeShift);
    const user = userEvent.setup();
    renderScreen();
    await user.click(await screen.findByLabelText('Close active shift'));
    const dialog = await screen.findByRole('dialog', { name: 'Close shift' });
    return { user, dialog };
  }

  it('closes the shift, shows the summary the close returned, and Done reloads', async () => {
    const { user, dialog } = await openCloseDialog();

    fireEvent.change(screen.getByLabelText('Closing balance'), { target: { value: '60000' } });
    await user.type(screen.getByLabelText('Shift notes'), 'short by change');
    await user.click(within(dialog).getByRole('button', { name: 'Close Shift' }));

    await waitFor(() => {
      expect(mockCloseShift).toHaveBeenCalledWith(TOKEN, 'shift-1', 60000, 'short by change');
    });

    const summary = await screen.findByRole('dialog', { name: 'Shift closed summary' });
    // Every figure comes from the closed row, not from local arithmetic.
    expect(within(summary).getByText(/Rp 60[.,]000/)).toBeInTheDocument();
    expect(within(summary).getByText('Short')).toBeInTheDocument();
    expect(within(summary).getByText('short by change')).toBeInTheDocument();

    // The active read now answers "none": the summary's reload must show the
    // no-active banner rather than the shift that was just closed.
    mockGetActiveShift.mockResolvedValue(null);
    mockListShifts.mockResolvedValue([closedShift]);
    await user.click(within(summary).getByRole('button', { name: 'Done' }));

    await waitFor(() => {
      expect(screen.getByText('No active shift')).toBeInTheDocument();
    });
    expect(screen.queryByRole('dialog', { name: 'Shift closed summary' })).not.toBeInTheDocument();
  });

  it('closes with null notes when the notes field is blank', async () => {
    const { user, dialog } = await openCloseDialog();

    fireEvent.change(screen.getByLabelText('Closing balance'), { target: { value: '60000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Close Shift' }));

    await waitFor(() => {
      expect(mockCloseShift).toHaveBeenCalledWith(TOKEN, 'shift-1', 60000, null);
    });
  });

  it('keeps Close disabled until counted cash is a whole non-negative count, and a counted zero closes', async () => {
    const { user, dialog } = await openCloseDialog();
    const confirm = () => within(dialog).getByRole('button', { name: 'Close Shift' });
    const counted = screen.getByLabelText('Closing balance');

    // Blank is "not counted yet", not zero: parseBalanceInput('') is 0, so
    // only the explicit blank check keeps an uncounted drawer from closing
    // as an empty one and recording a full-drawer shortfall.
    expect(confirm()).toBeDisabled();
    // Fractional rupiah cannot be counted cash in a 0-decimal currency;
    // truncating it would misstate the reconciliation difference.
    fireEvent.change(counted, { target: { value: '60000.5' } });
    expect(confirm()).toBeDisabled();
    fireEvent.change(counted, { target: { value: '-1' } });
    expect(confirm()).toBeDisabled();
    expect(mockCloseShift).not.toHaveBeenCalled();

    // A counted zero is a real count (empty drawer), distinct from blank.
    fireEvent.change(counted, { target: { value: '0' } });
    expect(confirm()).toBeEnabled();
    await user.click(confirm());
    await waitFor(() => {
      expect(mockCloseShift).toHaveBeenCalledWith(TOKEN, 'shift-1', 0, null);
    });
  });

  it('closes a shift once for a double click while the first is in flight', async () => {
    let releaseClose: ((v: unknown) => void) | undefined;
    mockCloseShift.mockImplementation(() => new Promise((resolve) => { releaseClose = resolve; }));
    const { dialog } = await openCloseDialog();
    fireEvent.change(screen.getByLabelText('Closing balance'), { target: { value: '60000' } });

    const confirm = within(dialog).getByRole('button', { name: 'Close Shift' });
    await act(async () => {
      fireEvent.click(confirm);
      confirm.removeAttribute('disabled');
      fireEvent.click(confirm);
    });

    expect(mockCloseShift).toHaveBeenCalledTimes(1);
    releaseClose?.(closedShift);
    await waitFor(() => {
      expect(mockCloseShift).toHaveBeenCalledTimes(1);
    });
  });

  it('keeps the close dialog and the counted cash when the write fails', async () => {
    const { user, dialog } = await openCloseDialog();
    mockCloseShift.mockRejectedValue(new Error('db busy'));

    fireEvent.change(screen.getByLabelText('Closing balance'), { target: { value: '60000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Close Shift' }));

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to close shift');
    });
    expect(screen.getByLabelText('Closing balance')).toHaveValue(60000);
    expect(screen.queryByRole('dialog', { name: 'Shift closed summary' })).not.toBeInTheDocument();
  });

  it('dismisses the summary with Escape and still reloads', async () => {
    const { user, dialog } = await openCloseDialog();

    fireEvent.change(screen.getByLabelText('Closing balance'), { target: { value: '60000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Close Shift' }));
    await screen.findByRole('dialog', { name: 'Shift closed summary' });

    mockGetActiveShift.mockResolvedValue(null);
    await user.keyboard('{Escape}');

    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Shift closed summary' })).not.toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByText('No active shift')).toBeInTheDocument();
    });
  });

  // ── Every way out of a modal ──────────────────────────────────────

  it('closes the open dialog with its X, with Cancel, and with Escape', async () => {
    const user = userEvent.setup();
    renderScreen();

    const open = async () => {
      await user.click(await screen.findByRole('button', { name: 'Open Shift' }));
      return screen.findByRole('dialog', { name: 'Open shift' });
    };

    let dialog = await open();
    await user.click(modalCloseButton(dialog));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Open shift' })).not.toBeInTheDocument();
    });

    dialog = await open();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Open shift' })).not.toBeInTheDocument();
    });

    // Escape is the focus trap's own onEscape callback, a different handler
    // from the X and Cancel buttons above.
    dialog = await open();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Open shift' })).not.toBeInTheDocument();
    });
  });

  it('closes the payout dialog with its X, with Cancel, and with Escape', async () => {
    mockListShifts.mockResolvedValue([activeShift]);
    mockGetActiveShift.mockResolvedValue(activeShift);
    const user = userEvent.setup();
    renderScreen();

    const open = async () => {
      await user.click(screen.getByLabelText('Record cash payout'));
      return screen.findByRole('dialog', { name: 'Record cash payout' });
    };

    await user.click(await screen.findByLabelText('Record cash payout'));
    let dialog = await screen.findByRole('dialog', { name: 'Record cash payout' });
    await user.click(modalCloseButton(dialog));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Record cash payout' })).not.toBeInTheDocument();
    });

    dialog = await open();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Record cash payout' })).not.toBeInTheDocument();
    });

    dialog = await open();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Record cash payout' })).not.toBeInTheDocument();
    });
  });

  it('closes the close dialog with its X, with Cancel, and with Escape', async () => {
    mockListShifts.mockResolvedValue([activeShift]);
    mockGetActiveShift.mockResolvedValue(activeShift);
    const user = userEvent.setup();
    renderScreen();

    const open = async () => {
      await user.click(await screen.findByLabelText('Close active shift'));
      return screen.findByRole('dialog', { name: 'Close shift' });
    };

    let dialog = await open();
    await user.click(modalCloseButton(dialog));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Close shift' })).not.toBeInTheDocument();
    });

    dialog = await open();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Close shift' })).not.toBeInTheDocument();
    });

    dialog = await open();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Close shift' })).not.toBeInTheDocument();
    });
  });

  it('closes the detail dialog with its X, its footer Close, and Escape', async () => {
    mockListShifts.mockResolvedValue([closedShift]);
    mockGetActiveShift.mockResolvedValue(null);
    const user = userEvent.setup();
    renderScreen();

    const open = async () => {
      await user.click(await screen.findByText('View'));
      return screen.findByRole('dialog', { name: 'Shift details' });
    };

    let dialog = await open();
    await user.click(modalCloseButton(dialog));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Shift details' })).not.toBeInTheDocument();
    });

    dialog = await open();
    // By TEXT: the X button's aria-label is also "Close", so the role query
    // matches both and the footer action is the one carrying visible text.
    await user.click(within(dialog).getByText('Close'));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Shift details' })).not.toBeInTheDocument();
    });

    dialog = await open();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Shift details' })).not.toBeInTheDocument();
    });
  });

  // ── Reads that finish after their consumer is gone ────────────────
  //
  // Both effects keep a `cancelled` flag so a late answer cannot write a report
  // or a drawer total onto a modal the operator has already dismissed.

  it('ignores a report that answers after the detail dialog was closed', async () => {
    mockListShifts.mockResolvedValue([closedShift]);
    mockGetActiveShift.mockResolvedValue(null);
    let resolveReport: ((v: unknown) => void) | undefined;
    mockGetShiftReport.mockReturnValue(new Promise((resolve) => { resolveReport = resolve; }));

    const user = userEvent.setup();
    renderScreen();
    await user.click(await screen.findByText('View'));
    const dialog = await screen.findByRole('dialog', { name: 'Shift details' });

    await user.click(modalCloseButton(dialog));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Shift details' })).not.toBeInTheDocument();
    });

    resolveReport?.(reportPayload);
    // The late answer must not resurrect the dialog or raise an alert.
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Shift details' })).not.toBeInTheDocument();
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('ignores an expectation that answers after the close dialog was closed', async () => {
    mockListShifts.mockResolvedValue([activeShift]);
    mockGetActiveShift.mockResolvedValue(activeShift);
    let resolveExpected: ((v: unknown) => void) | undefined;
    mockGetShiftExpectedCash.mockReturnValue(new Promise((resolve) => { resolveExpected = resolve; }));

    const user = await openCloseDialog();
    await user.user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Close shift' })).not.toBeInTheDocument();
    });

    resolveExpected?.(expectedCashPayload);
    await waitFor(() => {
      expect(screen.queryByText('+ Kasbon cash collected')).not.toBeInTheDocument();
    });
  });

  it('ignores an expectation that FAILS after the close dialog was closed', async () => {
    mockListShifts.mockResolvedValue([activeShift]);
    mockGetActiveShift.mockResolvedValue(activeShift);
    let rejectExpected: ((e: unknown) => void) | undefined;
    mockGetShiftExpectedCash.mockReturnValue(new Promise((_resolve, reject) => { rejectExpected = reject; }));

    const user = await openCloseDialog();
    await user.user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Close shift' })).not.toBeInTheDocument();
    });

    rejectExpected?.(new Error('late failure'));
    await waitFor(() => {
      expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    });
  });

  // ── Coverage ceiling, measured ────────────────────────────────────
  //
  // 229 of the screen's 237 statements and every function are now executed by
  // this file plus its sibling. The eight that remain are unreachable guards,
  // not missing tests:
  //   - ShiftManagementScreen.tsx:308 `if (!activeShift) return;` — the close
  //     handler is bound only inside a dialog rendered under `mClose && activeShift`.
  //   - :311-314 the close handler's own balance validation — the confirm button
  //     is disabled on exactly the same parse (`disabled={...parseBalanceInput...}`),
  //     so a click cannot reach it. Same shape as the payout handler's :376-379.
  //   - :373 `if (!activeShift) return;` in the payout handler — same gating as :308.
  //   - :1112 and :1199 are `return null` after the JSX already tested the same
  //     state (`mClosedSum && closedShiftSummary`, `mDetail && showDetailModal`).

  // ── Payout wiring already covered elsewhere; keep the write valid ──
  it('records a payout with the parsed minor amount', async () => {
    mockListShifts.mockResolvedValue([activeShift]);
    mockGetActiveShift.mockResolvedValue(activeShift);
    const user = userEvent.setup();
    renderScreen();

    await user.click(await screen.findByLabelText('Record cash payout'));
    const dialog = await screen.findByRole('dialog', { name: 'Record cash payout' });
    fireEvent.change(screen.getByLabelText('Payout amount'), { target: { value: '20000' } });
    await user.click(within(dialog).getByRole('button', { name: 'Record Payout' }));

    await waitFor(() => {
      expect(mockCreateCashPayout).toHaveBeenCalledWith(TOKEN, 'shift-1', 20000, 'safe drop');
    });
  });
});
