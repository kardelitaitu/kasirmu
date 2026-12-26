import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor, fireEvent, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import { HardwareAccelProvider } from '@/contexts/HardwareAccelContext';
import KdsScreen from '@/features/kds/KdsScreen';
import kdsFtl from '@/locales/kds.ftl?raw';
import type { KdsOrder, KdsLineItem } from '@/api/kds';

// ── Why this file exists ────────────────────────────────────────────
// KdsScreen.test.tsx drives the board through the REAL layout components
// (ticket cards, headers, banners). That is the right shape for what the
// kitchen sees, but it leaves every handler BODY on the screen itself
// unexecuted: the offline queue arm of advanceStatus, the item-status
// outcome contract, the picker merge, the message-only banner retry with no
// session token, the dead-letter replay, the reconnect flush, the
// auto-acknowledge effect and the generic confirm dialog.
//
// This file drives those bodies at their seam: the six layout components are
// replaced by probes that call the props the screen wires, so a failure names
// the screen's own handler instead of a child's markup. The children's
// rendering is owned by their own suites — this is the screen's logic, not a
// second copy of theirs.

const { offline, realtime, tokenRef, mockUpdateKdsStatus, mockUpdateKdsLineItemStatus, mockGetKdsOrderLines, mockUpdateKdsOrderItems, mockGetKdsQueue, mockRetryPending, mockSpeak, mockPlayBeep, mockConfirmOk, mockGoToPicker, mockRequeueDeadLetter, mockClearDeadLetter } = vi.hoisted(() => {
  const state = {
    online: true,
    pendingQueueLength: 0,
    deadLetterLength: 0,
    storageUnavailable: false,
    fromCache: false,
    forceRetry: 0,
    cachedOrders: [] as KdsOrder[],
    token: 'session-1',
  };
  return {
    offline: state,
    realtime: {
      fetch: null as null | (() => Promise<void>),
      course: null as null | ((p: { course?: string; display_number?: number }) => void),
      onOrdersChanged: null as null | (() => void),
    },
    tokenRef: { current: 'session-1' },
    mockUpdateKdsStatus: vi.fn<(id: string, status: string) => Promise<unknown>>(),
    mockUpdateKdsLineItemStatus: vi.fn<(id: string, status: string) => Promise<unknown>>(),
    mockGetKdsOrderLines: vi.fn<() => Promise<unknown[]>>(),
    mockUpdateKdsOrderItems: vi.fn<(args: Record<string, unknown>) => Promise<unknown>>(),
    mockGetKdsQueue: vi.fn<() => Promise<KdsOrder[]>>(),
    mockRetryPending: vi.fn<(fn: (action: { orderId: string; targetStatus: string }) => Promise<boolean>) => Promise<number>>(),
    mockSpeak: vi.fn(),
    mockPlayBeep: vi.fn(),
    mockConfirmOk: vi.fn(),
    mockGoToPicker: vi.fn(),
    mockRequeueDeadLetter: vi.fn<() => number>(() => 1),
    mockClearDeadLetter: vi.fn(),
  };
});

const prefsState = { kdsZone: '', autoAcknowledge: false, acknowledgeDelayMin: 2 };

vi.mock('@/features/kds/useKdsRealtime', async () => {
  const { useEffect, useRef } = await import('react');
  return {
    // Mirrors the real hook's contract: fetch once on mount through a ref (the
    // real hook keeps fetchOrdersRef so a subscription rebuild never costs two
    // WebView2 IPC round trips), and expose the callbacks the test drives.
    useKdsRealtime: ({ fetchOrders, onCourseFired }: { fetchOrders: () => Promise<void>; onCourseFired: (p: { course?: string; display_number?: number }) => void }) => {
      realtime.fetch = fetchOrders;
      realtime.course = onCourseFired;
      realtime.onOrdersChanged = () => { void fetchOrders(); };
      const ref = useRef(fetchOrders);
      ref.current = fetchOrders;
      useEffect(() => { void ref.current(); }, []);
    },
  };
});

vi.mock('@/hooks/useKdsOffline', () => ({
  useKdsOffline: () => ({
    online: offline.online,
    cachedOrders: null,
    lastSyncAt: null,
    pendingQueueLength: offline.pendingQueueLength,
    pendingActions: [],
    deadLetterActions: [],
    deadLetterLength: offline.deadLetterLength,
    initialLoading: false,
    storageUnavailable: offline.storageUnavailable,
    // The real wrapFetch calls the fetch it is handed (and falls back to the
    // cache when that throws); the mock must do the same or the screen's own
    // read path — including its no-token guard — never executes.
    wrapFetch: async (fn: () => Promise<KdsOrder[]>) => {
      if (offline.fromCache) return { orders: offline.cachedOrders, fromCache: true };
      try {
        return { orders: await fn(), fromCache: false };
      } catch {
        return { orders: offline.cachedOrders, fromCache: true };
      }
    },
    // wrapUpdate's FALSE return IS the queued signal: the real hook queues the
    // action and reports the projection as landed-but-unconfirmed.
    wrapUpdate: async (_id: string, _status: string, fn: () => Promise<unknown>) => {
      try { await fn(); return true; } catch { return false; }
    },
    retryPending: (fn: (action: { orderId: string; targetStatus: string }) => Promise<boolean>) => mockRetryPending(fn),
    clearPending: vi.fn(),
    clearDeadLetter: mockClearDeadLetter,
    requeueDeadLetter: mockRequeueDeadLetter,
    forceRetryCounter: offline.forceRetry,
  }),
}));

vi.mock('@/api/kds', () => ({
  getKdsQueueScoped: () => mockGetKdsQueue(),
  updateKdsStatusScoped: (_t: string, id: string, status: string) => mockUpdateKdsStatus(id, status),
  updateKdsOrderItemsScoped: (_t: string, args: Record<string, unknown>) => mockUpdateKdsOrderItems(args),
  updateKdsLineItemStatusScoped: (_t: string, id: string, status: string) => mockUpdateKdsLineItemStatus(id, status),
  getKdsOrderLinesScoped: () => mockGetKdsOrderLines(),
}));

vi.mock('@/features/kds/hooks/useKdsPreferences', () => ({
  useKdsPreferences: () => ({
    prefs: {
      layout: 'kanban',
      showOrderId: true,
      showTableNumber: true,
      kdsZone: prefsState.kdsZone,
      autoAcknowledge: prefsState.autoAcknowledge,
      acknowledgeDelayMin: prefsState.acknowledgeDelayMin,
    },
    setLayout: vi.fn(),
    setShowOrderId: vi.fn(),
    setShowTableNumber: vi.fn(),
    setAutoAcknowledge: vi.fn(),
    setKdsZone: vi.fn(),
    loading: false,
  }),
}));

vi.mock('@/features/kds/hooks/useNewTicketSound', () => ({ useNewTicketSound: vi.fn() }));

vi.mock('@/components/useSound', () => ({
  useSound: () => ({
    playAlert: vi.fn(),
    playBeep: mockPlayBeep,
    playError: vi.fn(),
    playSuccess: vi.fn(),
    speak: mockSpeak,
    setSoundEnabled: vi.fn(),
  }),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspaceScope: () => null,
  useWorkspace: () => ({
    activeWorkspace: 'kds', setActiveWorkspace: vi.fn(), activeInstance: null, setActiveInstance: vi.fn(),
    availableWorkspaces: [], workspaceScreens: [], loading: false, error: null, retry: vi.fn(),
    lastWorkspace: null, switchStore: vi.fn(), resolvedStoreId: 'default',
    sessionToken: tokenRef.current, swapSessionToken: vi.fn(), terminalId: 'pos-1',
  }),
}));

vi.mock('@/hooks/useWorkspaceNav', () => ({
  useWorkspaceNav: () => ({ goToWorkspacePicker: mockGoToPicker }),
}));

// ── Probes standing in for the layout components ────────────────────
vi.mock('@/features/kds/components/KdsMainContent', () => ({
  KdsMainContent: (p: {
    initialLoading: boolean;
    filteredOrders: KdsOrder[];
    onAdvance: (o: KdsOrder) => void;
    onAdvanceItem: (i: KdsLineItem) => Promise<boolean>;
    onSaveItems: (id: string, summary: string, count: number) => Promise<void>;
    onAddItems: (id: string) => void;
    onReopen: () => void;
    newOrderIds: ReadonlySet<string>;
  }) => (
    <div data-testid="main">
      <span data-testid="main-loading">{String(p.initialLoading)}</span>
      <span data-testid="main-orders">{p.filteredOrders.map((o) => o.id + ':' + o.status).join(',')}</span>
      <span data-testid="main-new">{Array.from(p.newOrderIds).join(',')}</span>
      {p.filteredOrders.map((o) => (
        <button key={o.id} data-testid={'adv-' + o.id} onClick={() => p.onAdvance(o)}>{o.status}</button>
      ))}
      <button data-testid="item-pending" onClick={() => { void p.onAdvanceItem({ id: 'li-1', item_status: 'pending', display_name: 'Burger' } as KdsLineItem).then((ok) => { document.getElementById('item-result')!.textContent = String(ok); }); }}>item</button>
      <button data-testid="item-preparing" onClick={() => { void p.onAdvanceItem({ id: 'li-3', item_status: 'preparing', display_name: 'Latte' } as KdsLineItem).then((ok) => { document.getElementById('item-result')!.textContent = String(ok); }); }}>item-preparing</button>
      <button data-testid="item-served" onClick={() => { void p.onAdvanceItem({ id: 'li-2', item_status: 'served', display_name: 'Fries' } as KdsLineItem).then((ok) => { document.getElementById('item-result')!.textContent = String(ok); }); }}>item-served</button>
      <span data-testid="item-result" id="item-result" />
      <button data-testid="save-items" onClick={() => { void p.onSaveItems('o-1', 'Burger x2', 2); }}>save</button>
      <button data-testid="add-items" onClick={() => p.onAddItems('o-1')}>add</button>
      <button data-testid="reopen" onClick={() => p.onReopen()}>reopen</button>
    </div>
  ),
}));

vi.mock('@/features/kds/components/KdsHeaderLeft', () => ({
  KdsHeaderLeft: (p: {
    boardFiltered: boolean;
    filterMode: string;
    completedFilter: string;
    activeTab: string;
    showFilter: boolean;
    setFilterMode: (m: 'all' | 'prepared') => void;
    setCompletedFilter: (f: 'all' | 'dinein' | 'takeaway') => void;
    setShowFilter: (v: boolean) => void;
    goToWorkspacePicker: () => void;
  }) => (
    <div data-testid="header-left">
      <span data-testid="board-filtered">{String(p.boardFiltered)}</span>
      <span data-testid="filter-mode">{p.filterMode}</span>
      <span data-testid="completed-filter">{p.completedFilter}</span>
      <button data-testid="to-prepared" onClick={() => p.setFilterMode('prepared')}>prepared</button>
      <button data-testid="to-dinein" onClick={() => p.setCompletedFilter('dinein')}>dinein</button>
      <button data-testid="toggle-filter" onClick={() => p.setShowFilter(!p.showFilter)}>filter</button>
      <button data-testid="header-back" onClick={() => p.goToWorkspacePicker()}>back</button>
    </div>
  ),
}));

vi.mock('@/features/kds/components/KdsHeaderTabs', () => ({
  KdsHeaderTabs: (p: { activeTab: string; setActiveTab: (t: 'open' | 'completed') => void; openCount: number }) => (
    <div data-testid="tabs">
      <span data-testid="active-tab">{p.activeTab}</span>
      <span data-testid="open-count">{p.openCount}</span>
      <button data-testid="tab-open" onClick={() => p.setActiveTab('open')}>open</button>
      <button data-testid="tab-completed" onClick={() => p.setActiveTab('completed')}>completed</button>
    </div>
  ),
}));

vi.mock('@/features/kds/components/KdsHeaderRight', () => ({
  KdsHeaderRight: (p: {
    setConfirm: (c: { title: string; message: string; onOk: () => void; danger?: boolean } | null) => void;
    setCardAnimations: (v: boolean) => void;
    setShowEnrollment: (v: boolean) => void;
  }) => (
    <div data-testid="header-right">
      <button data-testid="open-confirm" onClick={() => p.setConfirm({ title: 'End shift?', message: 'Close the counter.', onOk: mockConfirmOk, danger: true })}>confirm</button>
      <button data-testid="anim-off" onClick={() => p.setCardAnimations(false)}>anim</button>
      <button data-testid="open-enroll" onClick={() => p.setShowEnrollment(true)}>enroll</button>
    </div>
  ),
}));

vi.mock('@/features/kds/components/KdsNoticeBanners', () => ({
  KdsNoticeBanners: (p: {
    error: string | null;
    storageUnavailable: boolean;
    deadLetterLength: number;
    pendingQueueLength: number;
    online: boolean;
    offlineDismissed: boolean;
    onRetryError: () => void;
    onDismissError: () => void;
    onRetryDeadLetter: () => void;
    onClearDeadLetter: () => void;
    onRetryPending: () => void;
    onDismissOffline: () => void;
  }) => (
    <div data-testid="banners">
      <span data-testid="banner-error">{p.error ?? ''}</span>
      <span data-testid="banner-offline-dismissed">{String(p.offlineDismissed)}</span>
      <span data-testid="banner-online">{String(p.online)}</span>
      <span data-testid="banner-pending">{p.pendingQueueLength}</span>
      <span data-testid="banner-dead">{p.deadLetterLength}</span>
      <span data-testid="banner-storage">{String(p.storageUnavailable)}</span>
      <button data-testid="retry-error" onClick={p.onRetryError}>retry</button>
      <button data-testid="dismiss-error" onClick={p.onDismissError}>dismiss</button>
      <button data-testid="retry-dead" onClick={p.onRetryDeadLetter}>retry-dead</button>
      <button data-testid="clear-dead" onClick={p.onClearDeadLetter}>clear-dead</button>
      <button data-testid="retry-pending" onClick={p.onRetryPending}>retry-pending</button>
      <button data-testid="dismiss-offline" onClick={p.onDismissOffline}>dismiss-offline</button>
    </div>
  ),
}));

vi.mock('@/features/kds/components/KdsZoneChips', () => ({
  KdsZoneChips: (p: { zones: string[]; activeZone: string }) => (
    <div data-testid="zones">{p.zones.join('|')}#{p.activeZone}</div>
  ),
}));

vi.mock('@/features/kds/components/KdsProductPickerModal', () => ({
  KdsProductPickerModal: (p: {
    isOpen: boolean;
    pending: boolean;
    onConfirm: (r: { orderId: string; items: Array<Record<string, unknown>> }) => Promise<void>;
    onClose: () => void;
  }) => p.isOpen ? (
    <div data-testid="picker">
      <span data-testid="picker-pending">{String(p.pending)}</span>
      <button data-testid="picker-confirm" onClick={() => { void p.onConfirm({ orderId: 'o-1', items: [{ sku: 'new-1', display_name: 'Latte', qty: 1, course: null, modifiers: [] }] }); }}>confirm</button>
      <button data-testid="picker-close" onClick={p.onClose}>close</button>
    </div>
  ) : null,
}));

vi.mock('@/features/kds/components/KdsEnrollmentModal', () => ({
  KdsEnrollmentModal: (p: { isOpen: boolean; onEnrolled: () => void; onClose: () => void }) => p.isOpen ? (
    <div data-testid="enroll">
      <button data-testid="enroll-done" onClick={p.onEnrolled}>done</button>
      <button data-testid="enroll-close" onClick={p.onClose}>close</button>
    </div>
  ) : null,
}));

vi.mock('@/features/kds/KdsScreenFooter', () => ({ KdsScreenFooter: () => null }));

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(kdsFtl));
const l10n = new ReactLocalization([bundle]);

/** Read a message straight out of the bundle so no English is retyped here. */
function ftl(key: string): string {
  // FluentPattern.value is a string for a message with no placeable selectors —
  // which is the only kind of copy this screen compares against verbatim.
  const value = bundle.getMessage(key)?.value;
  return typeof value === 'string' ? value : key;
}

function renderScreen() {
  return render(
    <LocalizationProvider l10n={l10n}>
      <HardwareAccelProvider>
        <KdsScreen />
      </HardwareAccelProvider>
    </LocalizationProvider>,
  );
}

function makeOrder(overrides: Partial<KdsOrder> = {}): KdsOrder {
  return {
    id: 'o-1',
    sale_id: 's-1',
    store_id: null,
    target_instance_id: null,
    status: 'pending',
    items_summary: 'Burger x1',
    item_count: 1,
    display_number: 101,
    ticket_prefix: '',
    received_at: new Date().toISOString(),
    started_at: null,
    ready_at: null,
    served_at: null,
    prep_time_seconds: 0,
    kitchen_zone: null,
    notes: '',
    table_number: null,
    priority: false,
    ...overrides,
  };
}

async function renderWithOrders(orders: KdsOrder[]) {
  mockGetKdsQueue.mockResolvedValue(orders);
  renderScreen();
  await waitFor(() => expect(document.querySelector('[data-testid="main-orders"]')!.textContent).toBe(orders.map((o) => o.id + ':' + o.status).join(',')));
}

describe('KdsScreen action layer', () => {
  beforeEach(() => {
    offline.online = true;
    offline.pendingQueueLength = 0;
    offline.deadLetterLength = 0;
    offline.storageUnavailable = false;
    offline.fromCache = false;
    offline.forceRetry = 0;
    offline.cachedOrders = [];
    tokenRef.current = 'session-1';
    prefsState.kdsZone = '';
    prefsState.autoAcknowledge = false;
    prefsState.acknowledgeDelayMin = 2;
    mockUpdateKdsStatus.mockReset().mockResolvedValue({});
    mockUpdateKdsLineItemStatus.mockReset().mockResolvedValue({});
    mockGetKdsOrderLines.mockReset().mockResolvedValue([]);
    mockUpdateKdsOrderItems.mockReset().mockResolvedValue({});
    mockGetKdsQueue.mockReset().mockResolvedValue([]);
    mockRetryPending.mockReset().mockResolvedValue(0);
    mockSpeak.mockClear();
    mockPlayBeep.mockClear();
    mockConfirmOk.mockClear();
    mockGoToPicker.mockClear();
    document.body.classList.remove('no-anim');
  });

  afterEach(() => {
    document.body.classList.remove('no-anim');
  });

  it('does not read the queue at all without a session token', async () => {
    tokenRef.current = '';
    renderScreen();
    await Promise.resolve();
    expect(mockGetKdsQueue).not.toHaveBeenCalled();
    expect(screen.getByTestId('main-loading').textContent).toBe('true');
  });

  it('keeps the newest payload when an older fetch lands after it', async () => {
    const requests: Array<(orders: KdsOrder[]) => void> = [];
    mockGetKdsQueue.mockImplementation(() => new Promise<KdsOrder[]>((resolve) => { requests.push(resolve); }));
    renderScreen();
    await waitFor(() => expect(requests.length).toBe(1));

    await act(async () => { realtime.onOrdersChanged!(); });
    expect(requests.length).toBe(2);

    // The SECOND request (newest) answers first, then the stale one lands.
    await act(async () => { requests[1]!([makeOrder({ id: 'o-new', status: 'preparing' })]); });
    await waitFor(() => expect(screen.getByTestId('main-orders').textContent).toBe('o-new:preparing'));

    await act(async () => { requests[0]!([makeOrder({ id: 'o-stale', status: 'pending' })]); });
    expect(screen.getByTestId('main-orders').textContent).toBe('o-new:preparing');
  });

  it('announces newly arrived tickets', async () => {
    await renderWithOrders([makeOrder({ id: 'o-1' })]);
    mockGetKdsQueue.mockResolvedValue([makeOrder({ id: 'o-1' }), makeOrder({ id: 'o-2', display_number: 102 })]);
    await act(async () => { realtime.onOrdersChanged!(); });
    await waitFor(() => expect(screen.getByTestId('main-new').textContent).toBe('o-2'));
    expect(screen.getByTestId('kds-new-orders-live').textContent).toMatch(/1/);
  });

  it('flushes the pending queue after a live fetch and speaks for a ready replay', async () => {
    offline.pendingQueueLength = 2;
    await renderWithOrders([]);
    expect(mockRetryPending).toHaveBeenCalledTimes(1);
    const run = mockRetryPending.mock.calls[0]![0];
    const ok = await run({ orderId: 'o-1', targetStatus: 'ready' });
    expect(ok).toBe(true);
    expect(mockUpdateKdsStatus).toHaveBeenCalledWith('o-1', 'ready');
    // kds-order-up-tts + kds-ready-tts read "Order" + "up".
    expect(mockSpeak).toHaveBeenCalledWith(expect.stringContaining('Order up'));
  });

  it('reports a failed replay instead of pretending it landed', async () => {
    offline.pendingQueueLength = 1;
    await renderWithOrders([]);
    mockUpdateKdsStatus.mockRejectedValueOnce(new Error('offline'));
    const run = mockRetryPending.mock.calls[0]![0];
    expect(await run({ orderId: 'o-1', targetStatus: 'preparing' })).toBe(false);
  });

  it('skips the pending flush for a cache-served payload', async () => {
    offline.pendingQueueLength = 1;
    offline.fromCache = true;
    await renderWithOrders([]);
    expect(mockRetryPending).not.toHaveBeenCalled();
  });

  it('beeps and names the course when the kitchen fires one', async () => {
    await renderWithOrders([]);
    act(() => { realtime.course!({ course: 'Grill', display_number: 7 }); });
    expect(mockPlayBeep).toHaveBeenCalledTimes(1);
    expect(mockSpeak).toHaveBeenCalledWith('Grill fired!');
  });

  it('beeps without speaking when the fired event carries no course', async () => {
    await renderWithOrders([]);
    act(() => { realtime.course!({ display_number: 7 }); });
    expect(mockPlayBeep).toHaveBeenCalledTimes(1);
    expect(mockSpeak).not.toHaveBeenCalled();
  });

  it('patches the board and calls the order out when it reaches ready', async () => {
    await renderWithOrders([makeOrder({ status: 'preparing' })]);
    await userEvent.click(screen.getByTestId('adv-o-1'));
    expect(mockUpdateKdsStatus).toHaveBeenCalledWith('o-1', 'ready');
    await waitFor(() => expect(screen.getByTestId('main-orders').textContent).toBe('o-1:ready'));
    expect(mockSpeak).toHaveBeenCalledWith(expect.stringContaining('101'));
  });

  it('refuses to advance a ticket that has no next rung', async () => {
    await renderWithOrders([makeOrder({ status: 'served' })]);
    await userEvent.click(screen.getByTestId('adv-o-1'));
    expect(mockUpdateKdsStatus).not.toHaveBeenCalled();
  });

  it('advances optimistically and says the update is queued when the write fails', async () => {
    await renderWithOrders([makeOrder({ status: 'pending' })]);
    mockUpdateKdsStatus.mockRejectedValueOnce(new Error('offline'));
    await userEvent.click(screen.getByTestId('adv-o-1'));
    await waitFor(() => expect(screen.getByTestId('main-orders').textContent).toBe('o-1:preparing'));
    expect(screen.getByTestId('banner-error').textContent).toBe(ftl('kds-offline-queued-update'));
  });
  it('reports the item write as landed and calls the dish out at ready', async () => {
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('item-preparing'));
    expect(mockUpdateKdsLineItemStatus).toHaveBeenCalledWith('li-3', 'ready');
    await waitFor(() => expect(screen.getByTestId('item-result').textContent).toBe('true'));
    expect(mockSpeak).toHaveBeenCalledWith(expect.stringContaining('Latte'));
  });

  it('reports an item write that never landed instead of swallowing it', async () => {
    // The bug this pins: the catch branch used to be silent, so the dot kept
    // saying "Served" over a write the backend never received.
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    await renderWithOrders([]);
    mockUpdateKdsLineItemStatus.mockRejectedValueOnce(new Error('boom'));
    await userEvent.click(screen.getByTestId('item-pending'));
    await waitFor(() => expect(screen.getByTestId('item-result').textContent).toBe('false'));
    expect(screen.getByTestId('banner-error').textContent).toBe(ftl('kds-error-update-failed'));
    expect(errorSpy).toHaveBeenCalled();
    errorSpy.mockRestore();
  });

  it('does not call the backend for an item with no next rung', async () => {
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('item-served'));
    await waitFor(() => expect(screen.getByTestId('item-result').textContent).toBe('false'));
    expect(mockUpdateKdsLineItemStatus).not.toHaveBeenCalled();
  });

  it('saves the edited ticket items with their summary and count', async () => {
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('save-items'));
    await waitFor(() => expect(mockUpdateKdsOrderItems).toHaveBeenCalledWith({ id: 'o-1', items_summary: 'Burger x2', item_count: 2 }));
  });

  it('reports a failed item-summary save through the banner', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    await renderWithOrders([]);
    mockUpdateKdsOrderItems.mockRejectedValueOnce(new Error('boom'));
    await userEvent.click(screen.getByTestId('save-items'));
    await waitFor(() => expect(screen.getByTestId('banner-error').textContent).toBe(ftl('kds-error-update-failed')));
    expect(errorSpy).toHaveBeenCalled();
    errorSpy.mockRestore();
  });

  it('merges the picker selection with the existing line items', async () => {
    await renderWithOrders([]);
    mockGetKdsOrderLines.mockResolvedValueOnce([
      { sku: 'old-1', display_name: 'Old dish', qty: 2, course: 'main', modifiers: [] },
    ]);
    await userEvent.click(screen.getByTestId('add-items'));
    await waitFor(() => expect(screen.getByTestId('picker')).toBeTruthy());
    await userEvent.click(screen.getByTestId('picker-confirm'));

    await waitFor(() => expect(mockUpdateKdsOrderItems).toHaveBeenCalledTimes(1));
    const payload = mockUpdateKdsOrderItems.mock.calls[0]![0];
    expect(payload['id']).toBe('o-1');
    // The summary and count are re-derived from line_items, never trusted.
    expect(payload['items_summary']).toBe('');
    expect(payload['item_count']).toBe(0);
    const lines = payload['line_items'] as Array<{ sku: string; qty: number }>;
    expect(lines.map((l) => l.sku)).toEqual(['old-1', 'new-1']);
    expect(lines[1]!.qty).toBe(1);
    // The modal closes in the finally block whether the write landed or not.
    await waitFor(() => expect(screen.queryByTestId('picker')).toBeNull());
  });

  it('saves the picker merge only once when the button is double-tapped', async () => {
    await renderWithOrders([]);
    let release: (() => void) | null = null;
    mockGetKdsOrderLines.mockImplementation(() => new Promise((resolve) => { release = () => resolve([]); }));
    await userEvent.click(screen.getByTestId('add-items'));
    await waitFor(() => expect(screen.getByTestId('picker')).toBeTruthy());

    const confirm = screen.getByTestId('picker-confirm');
    fireEvent.click(confirm);
    await waitFor(() => expect(screen.getByTestId('picker-pending').textContent).toBe('true'));
    fireEvent.click(confirm);
    await act(async () => { release!(); });

    await waitFor(() => expect(mockUpdateKdsOrderItems).toHaveBeenCalledTimes(1));
  });

  it('reports a failed picker merge and still closes the modal', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    await renderWithOrders([]);
    mockGetKdsOrderLines.mockRejectedValueOnce(new Error('boom'));
    await userEvent.click(screen.getByTestId('add-items'));
    await waitFor(() => expect(screen.getByTestId('picker')).toBeTruthy());
    await userEvent.click(screen.getByTestId('picker-confirm'));

    await waitFor(() => expect(screen.getByTestId('banner-error').textContent).toBe(ftl('kds-error-update-failed')));
    await waitFor(() => expect(screen.queryByTestId('picker')).toBeNull());
    expect(mockUpdateKdsOrderItems).not.toHaveBeenCalled();
    expect(errorSpy).toHaveBeenCalled();
    errorSpy.mockRestore();
  });

  it('closes the picker without writing when dismissed', async () => {
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('add-items'));
    await userEvent.click(await screen.findByTestId('picker-close'));
    await waitFor(() => expect(screen.queryByTestId('picker')).toBeNull());
    expect(mockUpdateKdsOrderItems).not.toHaveBeenCalled();
  });

  it('closes the enrollment modal on both of its exits', async () => {
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('open-enroll'));
    await userEvent.click(await screen.findByTestId('enroll-done'));
    await waitFor(() => expect(screen.queryByTestId('enroll')).toBeNull());

    await userEvent.click(screen.getByTestId('open-enroll'));
    await userEvent.click(await screen.findByTestId('enroll-close'));
    await waitFor(() => expect(screen.queryByTestId('enroll')).toBeNull());
  });

  describe('generic confirm dialog', () => {
    async function openConfirm() {
      await renderWithOrders([]);
      await userEvent.click(screen.getByTestId('open-confirm'));
      return screen.getByRole('dialog');
    }

    it('runs the destructive action only on Confirm', async () => {
      await openConfirm();
      await userEvent.click(screen.getByTestId('kds-confirm-ok'));
      expect(mockConfirmOk).toHaveBeenCalledTimes(1);
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    });

    it('closes on Cancel without running the action', async () => {
      await openConfirm();
      await userEvent.click(screen.getByTestId('kds-confirm-cancel'));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      expect(mockConfirmOk).not.toHaveBeenCalled();
    });

    it('closes on a backdrop press and on Escape', async () => {
      await openConfirm();
      fireEvent.click(document.querySelector('.kds-modal-backdrop')!);
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

      await userEvent.click(screen.getByTestId('open-confirm'));
      await screen.findByRole('dialog');
      fireEvent.keyDown(document, { key: 'Escape' });
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

      // The backdrop's OWN keydown arm, which the focus trap's document-level
      // listener would otherwise mask: a key pressed on the backdrop element.
      await userEvent.click(screen.getByTestId('open-confirm'));
      await screen.findByRole('dialog');
      fireEvent.keyDown(document.querySelector('.kds-modal-backdrop')!, { key: 'Escape' });
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      expect(mockConfirmOk).not.toHaveBeenCalled();
    });
  });

  it('suppresses card animations through the body class and cleans it up on unmount', async () => {
    const view = renderScreen();
    await waitFor(() => expect(screen.getByTestId('anim-off')).toBeTruthy());
    await userEvent.click(screen.getByTestId('anim-off'));
    await waitFor(() => expect(document.body.classList.contains('no-anim')).toBe(true));
    view.unmount();
    expect(document.body.classList.contains('no-anim')).toBe(false);
  });

  it('dismisses the offline banner through its own flag, not the error banner', async () => {
    offline.online = false;
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('dismiss-offline'));
    await waitFor(() => expect(screen.getByTestId('banner-offline-dismissed').textContent).toBe('true'));
    expect(screen.getByTestId('banner-online').textContent).toBe('false');
  });

  it('clears the error banner and re-reads the queue on retry', async () => {
    await renderWithOrders([makeOrder({ status: 'pending' })]);
    mockUpdateKdsStatus.mockRejectedValueOnce(new Error('offline'));
    await userEvent.click(screen.getByTestId('adv-o-1'));
    await waitFor(() => expect(screen.getByTestId('banner-error').textContent).not.toBe(''));

    const before = mockGetKdsQueue.mock.calls.length;
    await userEvent.click(screen.getByTestId('retry-error'));
    await waitFor(() => expect(screen.getByTestId('banner-error').textContent).toBe(''));
    await waitFor(() => expect(mockGetKdsQueue.mock.calls.length).toBeGreaterThan(before));
  });

  it('requeues and replays the dead letters on Retry, and discards them on Clear', async () => {
    offline.deadLetterLength = 2;
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('retry-dead'));
    expect(mockRequeueDeadLetter).toHaveBeenCalledTimes(1);
    expect(mockRetryPending).toHaveBeenCalledTimes(1);

    const run = mockRetryPending.mock.calls[0]![0];
    expect(await run({ orderId: 'o-9', targetStatus: 'preparing' })).toBe(true);
    mockUpdateKdsStatus.mockRejectedValueOnce(new Error('still offline'));
    expect(await run({ orderId: 'o-9', targetStatus: 'ready' })).toBe(false);

    await userEvent.click(screen.getByTestId('clear-dead'));
    expect(mockClearDeadLetter).toHaveBeenCalledTimes(1);
  });

  it('replays the pending queue from its banner, including the failed arm', async () => {
    offline.pendingQueueLength = 1;
    await renderWithOrders([]);
    // The post-fetch flush is the first call; the banner button is the second.
    await userEvent.click(screen.getByTestId('retry-pending'));
    expect(mockRetryPending).toHaveBeenCalledTimes(2);
    const run = mockRetryPending.mock.calls[1]![0];
    expect(await run({ orderId: 'o-3', targetStatus: 'preparing' })).toBe(true);
    mockUpdateKdsStatus.mockRejectedValueOnce(new Error('offline'));
    expect(await run({ orderId: 'o-3', targetStatus: 'ready' })).toBe(false);
  });

  it('auto-acknowledges each eligible ticket once while its write is in flight', async () => {
    // WHAT THE GUARD ACTUALLY IS. autoAckInFlightRef is keyed by ORDER ID and
    // lives only as long as the write: it stops a board refresh from advancing
    // the SAME ticket twice CONCURRENTLY (each duplicate used to overwrite the
    // ticket's started_at on the backend). It is not a "one advance ever" flag —
    // a refetch that still reports pending, after the write settled, will
    // advance again. Asserting the stronger rule would pin behaviour the code
    // does not have, so the deferred write below keeps the first one in flight.
    prefsState.autoAcknowledge = true;
    prefsState.acknowledgeDelayMin = 2;
    const old = new Date(Date.now() - 10 * 60 * 1000).toISOString();
    const release: Array<() => void> = [];
    mockUpdateKdsStatus.mockImplementation(() => new Promise((resolve) => { release.push(() => resolve({})); }));

    await renderWithOrders([makeOrder({ id: 'o-1', status: 'pending', received_at: old })]);
    await waitFor(() => expect(mockUpdateKdsStatus).toHaveBeenCalledWith('o-1', 'preparing'));

    // A second eligible ticket joins the board while o-1's write is still open.
    mockGetKdsQueue.mockResolvedValue([
      makeOrder({ id: 'o-1', status: 'pending', received_at: old }),
      makeOrder({ id: 'o-2', status: 'pending', received_at: old, display_number: 102 }),
    ]);
    await act(async () => { realtime.onOrdersChanged!(); });
    await waitFor(() => expect(mockUpdateKdsStatus).toHaveBeenCalledWith('o-2', 'preparing'));

    expect(mockUpdateKdsStatus.mock.calls.filter((c) => c[0] === 'o-1')).toHaveLength(1);
    expect(mockUpdateKdsStatus.mock.calls.filter((c) => c[0] === 'o-2')).toHaveLength(1);

    await act(async () => { for (const done of release) done(); });
  });

  it('leaves a fresh ticket alone when auto-acknowledge is on but the wait has not passed', async () => {
    prefsState.autoAcknowledge = true;
    prefsState.acknowledgeDelayMin = 2;
    await renderWithOrders([makeOrder({ status: 'pending', received_at: new Date().toISOString() })]);
    await Promise.resolve();
    expect(mockUpdateKdsStatus).not.toHaveBeenCalled();
  });

  it('marks the board filtered for Prepared and for a non-default completed view', async () => {
    await renderWithOrders([makeOrder({ status: 'pending' }), makeOrder({ id: 'o-2', status: 'ready' })]);
    expect(screen.getByTestId('board-filtered').textContent).toBe('false');

    await userEvent.click(screen.getByTestId('to-prepared'));
    await waitFor(() => expect(screen.getByTestId('board-filtered').textContent).toBe('true'));
    expect(screen.getByTestId('main-orders').textContent).toBe('o-2:ready');

    await userEvent.click(screen.getByTestId('tab-completed'));
    // The completed tab ignores the open-tab filter entirely.
    await waitFor(() => expect(screen.getByTestId('board-filtered').textContent).toBe('false'));
    await userEvent.click(screen.getByTestId('to-dinein'));
    await waitFor(() => expect(screen.getByTestId('board-filtered').textContent).toBe('true'));
    expect(screen.getByTestId('completed-filter').textContent).toBe('dinein');
  });

  it('reopens the board from the completed tab and routes Back to the picker', async () => {
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('tab-completed'));
    await waitFor(() => expect(screen.getByTestId('active-tab').textContent).toBe('completed'));
    await userEvent.click(screen.getByTestId('reopen'));
    await waitFor(() => expect(screen.getByTestId('active-tab').textContent).toBe('open'));

    await userEvent.click(screen.getByTestId('header-back'));
    expect(mockGoToPicker).toHaveBeenCalledTimes(1);
  });

  it('clears the arrival highlight when its timer fires', async () => {
    // The 3 s clear is a real setTimeout; waiting it out would cost every future
    // run. Intercept just that delay and let every other timer through.
    const realSetTimeout = globalThis.setTimeout;
    const spy = vi.spyOn(globalThis, 'setTimeout').mockImplementation(((fn: () => void, ms?: number, ...rest: unknown[]) => {
      if (ms === 3000) { fn(); return 0 as unknown as ReturnType<typeof setTimeout>; }
      return realSetTimeout(fn, ms, ...rest);
    }) as typeof setTimeout);

    await renderWithOrders([makeOrder({ id: 'o-1' })]);
    mockGetKdsQueue.mockResolvedValue([makeOrder({ id: 'o-1' }), makeOrder({ id: 'o-2', display_number: 102 })]);
    await act(async () => { realtime.onOrdersChanged!(); });
    await waitFor(() => expect(screen.getByTestId('main-orders').textContent).toBe('o-1:pending,o-2:pending'));
    expect(screen.getByTestId('main-new').textContent).toBe('');
    expect(screen.getByTestId('kds-new-orders-live').textContent).toBe('');
    spy.mockRestore();
  });

  it('never runs two reconnects at once', async () => {
    const requests: Array<(orders: KdsOrder[]) => void> = [];
    mockGetKdsQueue.mockImplementation(() => new Promise<KdsOrder[]>((resolve) => { requests.push(resolve); }));
    renderScreen();
    await waitFor(() => expect(requests.length).toBe(1));
    await act(async () => { requests[0]!([]); });

    offline.forceRetry = 1;
    await userEvent.click(screen.getByTestId('toggle-filter'));
    // The counter moved again while that read is still in flight.
    await waitFor(() => expect(requests.length).toBe(2));
    offline.forceRetry = 2;
    await userEvent.click(screen.getByTestId('toggle-filter'));
    expect(requests.length).toBe(2);

    await act(async () => { requests[1]!([]); });
    // Once it settles, a further bump is allowed through again.
    offline.forceRetry = 3;
    await userEvent.click(screen.getByTestId('toggle-filter'));
    await waitFor(() => expect(requests.length).toBe(3));
    await act(async () => { requests[2]!([]); });
  });

  it('re-runs the read when the reconnect counter moves', async () => {
    await renderWithOrders([]);
    const before = mockGetKdsQueue.mock.calls.length;
    offline.forceRetry = 1;
    // Any render carries the new counter into the effect; the header's filter
    // toggle is the cheapest one that does not disturb the queue.
    await userEvent.click(screen.getByTestId('toggle-filter'));
    await waitFor(() => expect(mockGetKdsQueue.mock.calls.length).toBeGreaterThan(before));
  });

  it('keeps the error banner when a retry has no session to retry with', async () => {
    await renderWithOrders([makeOrder({ status: 'pending' })]);
    mockUpdateKdsStatus.mockRejectedValueOnce(new Error('offline'));
    await userEvent.click(screen.getByTestId('adv-o-1'));
    await waitFor(() => expect(screen.getByTestId('banner-error').textContent).not.toBe(''));

    // Drop the session and force one render so the handler closes over ''.
    tokenRef.current = '';
    await userEvent.click(screen.getByTestId('anim-off'));
    const before = mockGetKdsQueue.mock.calls.length;
    await userEvent.click(screen.getByTestId('retry-error'));
    expect(screen.getByTestId('banner-error').textContent).not.toBe('');
    expect(mockGetKdsQueue.mock.calls.length).toBe(before);
  });

  it('toggles the filter popover through the header wiring', async () => {
    await renderWithOrders([]);
    await userEvent.click(screen.getByTestId('toggle-filter'));
    expect(screen.getByTestId('toggle-filter')).toBeTruthy();
  });
});
