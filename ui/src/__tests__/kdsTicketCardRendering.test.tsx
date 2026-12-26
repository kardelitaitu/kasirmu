/**
 * KdsTicketCard — the ticket a line cook actually taps.
 *
 * The card had no suite of its own that rendered it: three siblings drive exported helpers
 * and the rollback suite pins the per-item contract, but the display component's own
 * handler layer — the lines fetch and its sequence guard, the edit box, the header and
 * category collapses, both alert effects — had never executed. Measured over
 * KdsLayoutMasonry + KdsTicketCardItemAdvanceRollback + KdsScreen: 109/161 statements,
 * 26/40 functions, 101/170 branches.
 *
 * Two harness choices worth naming:
 *
 *  - useTicketSla is replaced by a controllable object. The real hook runs a 1 s interval
 *    off the clock, so the red transition the alert effects key on cannot be driven
 *    without fake timers; the hook itself is covered by its own suites.
 *  - getKdsOrderLinesScoped answers from per-case deferreds so the sequence guard (a slow
 *    first fetch losing to a fast second one) can be driven deterministically rather than
 *    hoped for.
 *
 * MEASURED CEILING: two statements cannot run through the UI.
 *
 *  - KdsTicketCard.tsx:288 (`if (editing) return;` inside the advance cooldown wrapper):
 *    the wrapper is recreated per render with `editing` in its dependency list, and the
 *    button that calls it renders only when `!editing`, so no render exists in which an
 *    advance is dispatched while editing is true.
 *  - KdsTicketCard.tsx:315 (`if (!next) return;` in the per-item advance): the row component
 *    (KdsTicketLineItem) stops calling back once the dish is served, and nextKdsStatus answers
 *    null for exactly those terminal statuses — both halves guard the same input.
 */
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { withFluent } from '@/i18n/test-utils';
import { KdsTicketCard, courseL10nKey, groupByCourse, nextActionKey } from '@/features/kds/components/KdsTicketCard';
import kdsFtl from '@/locales/kds.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import type { KdsOrder, KdsLineItem } from '@/api/kds';

const h = vi.hoisted(() => ({
  sla: { level: 'green' as 'green' | 'yellow' | 'red', urgent: false, display: '0s' },
  playAlert: vi.fn(),
  /** Per-case answer for getKdsOrderLinesScoped; defaults to an empty ticket. */
  lines: vi.fn<(token: string, orderId: string) => Promise<KdsLineItem[]>>(),
}));

vi.mock('@/features/kds/hooks/useTicketSla', () => ({
  useTicketSla: () => ({ ...h.sla, elapsedSeconds: 0 }),
}));

vi.mock('@/components/useSound', () => ({
  useSound: () => ({ playAlert: h.playAlert }),
}));

vi.mock('@/api/kds', () => ({
  getKdsOrderLinesScoped: (token: string, orderId: string) => h.lines(token, orderId),
}));

function baseOrder(overrides: Partial<KdsOrder> = {}): KdsOrder {
  return {
    id: 'order-1',
    sale_id: 'sale-1',
    store_id: null,
    target_instance_id: null,
    status: 'preparing',
    items_summary: '1x Nasi Goreng',
    item_count: 1,
    display_number: 42,
    ticket_prefix: '',
    received_at: new Date(Date.now() - 60_000).toISOString(),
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

function line(overrides: Partial<KdsLineItem> = {}): KdsLineItem {
  return {
    id: 'li-1',
    kds_order_id: 'order-1',
    sku: 'SKU-001',
    display_name: 'Nasi Goreng',
    qty: 1,
    course: 'main',
    modifiers: [],
    line_position: 0,
    item_status: 'preparing',
    started_at: null,
    ready_at: null,
    served_at: null,
    created_at: new Date().toISOString(),
    ...overrides,
  };
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason?: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

const CARD = 'kds-order-card-42';

function q(testId: string): HTMLElement | null {
  return document.querySelector(`[data-testid="${testId}"]`);
}

function card(): HTMLElement {
  const el = q(CARD);
  if (!el) throw new Error('the ticket card was not rendered');
  return el as HTMLElement;
}

function header(): HTMLElement {
  const el = q(`${CARD}-header`);
  if (!el) throw new Error('the card header was not rendered');
  return el as HTMLElement;
}

function cardElement(order: KdsOrder, props: Partial<React.ComponentProps<typeof KdsTicketCard>> = {}) {
  return withFluent(
    <KdsTicketCard order={order} onAdvance={vi.fn()} sessionToken="tok-1" {...props} />,
    sharedFtl,
    kdsFtl,
  );
}

function renderCard(order: KdsOrder, props: Partial<React.ComponentProps<typeof KdsTicketCard>> = {}) {
  return renderWithFluentSync(
    <KdsTicketCard order={order} onAdvance={vi.fn()} sessionToken="tok-1" {...props} />,
    sharedFtl,
    kdsFtl,
  );
}

/**
 * Re-render with the Fluent provider still in place: RenderResult.rerender swaps the tree
 * verbatim, so handing it a bare element drops the provider and the card throws.
 */
function rerenderCard(
  view: { rerender: (ui: React.ReactElement) => void },
  order: KdsOrder,
  props: Partial<React.ComponentProps<typeof KdsTicketCard>> = {},
) {
  view.rerender(cardElement(order, props));
}

/** Let the settled promises inside the card's effects land before asserting. */
async function settle() {
  await act(async () => { await Promise.resolve(); });
}

beforeEach(() => {
  h.sla.level = 'green';
  h.sla.urgent = false;
  h.sla.display = '0s';
  h.playAlert.mockReset();
  h.lines.mockReset();
  h.lines.mockResolvedValue([]);
});

describe('KdsTicketCard — fallback bodies', () => {
  it('says the lines are loading, then falls back to the flat summary when there are none', async () => {
    const first = deferred<KdsLineItem[]>();
    h.lines.mockReturnValue(first.promise);

    renderCard(baseOrder({ items_summary: '2x Es Teh' }));

    await waitFor(() => expect(document.querySelector('.kds-ticket-items')?.textContent).toBe('Loading items...'));

    await act(async () => { first.resolve([]); });

    await waitFor(() => expect(document.querySelector('.kds-ticket-items')?.textContent).toBe('2x Es Teh'));
  });

  it('shows the flat summary when the lines read fails', async () => {
    h.lines.mockRejectedValue(new Error('no session'));

    renderCard(baseOrder({ items_summary: '1x Mie Goreng' }));

    await waitFor(() => expect(document.querySelector('.kds-ticket-items')?.textContent).toBe('1x Mie Goreng'));
    expect(q(`${CARD}-cat-main`)).toBeNull();
  });
});

describe('KdsTicketCard — course grouping', () => {
  it('keeps the house course order and puts courses it does not know last', async () => {
    h.lines.mockResolvedValue([
      line({ id: 'a', course: null }),
      line({ id: 'b', course: 'beverage' }),
      line({ id: 'c', course: 'main' }),
      line({ id: 'd', course: 'drinks' }),
    ]);

    renderCard(baseOrder());

    await waitFor(() => expect(q(`${CARD}-cat-beverage`)).not.toBeNull());
    const order = Array.from(document.querySelectorAll('.kds-category-header')).map(
      (el) => el.getAttribute('data-testid')?.replace(`${CARD}-cat-`, '') ?? '',
    );
    // Known courses first; the unknowns keep their Map insertion order, and a missing
    // course counts as unknown rather than as a separate rung.
    expect(order).toEqual(['main', 'beverage', '__other__', 'drinks']);
    // Both an unknown course and a missing one resolve to the OTHER label.
    expect(q(`${CARD}-cat-drinks`)?.textContent).toContain('OTHER');
    expect(q(`${CARD}-cat-__other__`)?.textContent).toContain('OTHER');
  });

  it('orders the known courses and appends the leftovers, as a pure function', () => {
    const grouped = groupByCourse([
      line({ id: 'a', course: null }),
      line({ id: 'b', course: 'main' }),
      line({ id: 'c', course: 'appetizer' }),
    ]);
    expect(grouped.map((g) => g.course)).toEqual(['appetizer', 'main', null]);
    expect(courseL10nKey(null)).toBe('kds-course-other');
    expect(courseL10nKey('dessert')).toBe('kds-course-dessert');
    expect(courseL10nKey('drinks')).toBe('kds-course-other');
  });
});

describe('KdsTicketCard — collapse controls', () => {
  it('collapses the whole body from the header and names the collapsed state', async () => {
    h.lines.mockResolvedValue([line()]);
    renderCard(baseOrder());

    await waitFor(() => expect(q(`${CARD}-cat-main`)).not.toBeNull());
    expect(header().getAttribute('aria-expanded')).toBe('true');

    fireEvent.click(header());

    expect(header().getAttribute('aria-expanded')).toBe('false');
    expect(card().className).toContain('collapsed');
    expect(header().getAttribute('aria-label')).toContain('(collapsed)');
  });

  it('collapses one category without touching its siblings', async () => {
    h.lines.mockResolvedValue([line({ id: 'a', course: 'main' }), line({ id: 'b', course: 'dessert' })]);
    renderCard(baseOrder());

    await waitFor(() => expect(q(`${CARD}-cat-main`)).not.toBeNull());
    fireEvent.click(q(`${CARD}-cat-main`)!);

    expect(q(`${CARD}-cat-main`)?.getAttribute('aria-expanded')).toBe('false');
    expect(q(`kds-order-card-42-item-a`)).toBeNull();
    expect(q(`kds-order-card-42-item-b`)).not.toBeNull();

    // Tapping the same header again brings the category back.
    fireEvent.click(q(`${CARD}-cat-main`)!);
    expect(q(`${CARD}-cat-main`)?.getAttribute('aria-expanded')).toBe('true');
    expect(q(`kds-order-card-42-item-a`)).not.toBeNull();
  });
});

describe('KdsTicketCard — the lines fetch sequence guard', () => {
  it('keeps the newer answer when the older fetch lands second', async () => {
    const first = deferred<KdsLineItem[]>();
    const second = deferred<KdsLineItem[]>();
    h.lines.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const view = renderCard(baseOrder({ items_summary: '1x old' }));
    rerenderCard(view, baseOrder({ items_summary: '1x new' }));

    await act(async () => { second.resolve([line({ display_name: 'Newer Dish' })]); });
    await waitFor(() => expect(q(`kds-order-card-42-item-li-1`)?.textContent).toContain('Newer Dish'));

    await act(async () => { first.resolve([line({ display_name: 'Stale Dish' })]); });
    await settle();

    expect(document.body.textContent).toContain('Newer Dish');
    expect(document.body.textContent).not.toContain('Stale Dish');
  });

  it('ignores a failed fetch that lost the race to a newer one', async () => {
    const first = deferred<KdsLineItem[]>();
    const second = deferred<KdsLineItem[]>();
    h.lines.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const view = renderCard(baseOrder({ items_summary: '1x old' }));
    rerenderCard(view, baseOrder({ items_summary: '1x new' }));

    await act(async () => { second.resolve([line({ display_name: 'Newer Dish' })]); });
    await waitFor(() => expect(document.body.textContent).toContain('Newer Dish'));

    await act(async () => { first.reject(new Error('timed out')); });
    await settle();

    // A stale rejection must not blank the rows the newer answer installed.
    expect(document.body.textContent).toContain('Newer Dish');
    expect(document.querySelector('.kds-ticket-items')).toBeNull();
  });
});

describe('KdsTicketCard — aging alerts', () => {
  it('beeps as a ticket crosses into red, then again when it goes urgent', async () => {
    h.lines.mockResolvedValue([]);
    h.sla.level = 'yellow';
    const view = renderCard(baseOrder());

    expect(h.playAlert).not.toHaveBeenCalled();

    h.sla.level = 'red';
    rerenderCard(view, baseOrder());
    expect(h.playAlert).toHaveBeenCalledTimes(1);

    h.sla.urgent = true;
    rerenderCard(view, baseOrder());
    expect(h.playAlert).toHaveBeenCalledTimes(2);

    // The red class follows the level; urgent adds its own.
    expect(card().className).toContain('kds-ticket--red');
    expect(card().className).toContain('kds-ticket--urgent');
  });

  it('never beeps for a finished ticket, however late it is read', async () => {
    h.lines.mockResolvedValue([]);
    h.sla.level = 'red';
    h.sla.urgent = true;

    renderCard(baseOrder({ status: 'served' }));

    await settle();
    expect(h.playAlert).not.toHaveBeenCalled();
  });
});

describe('KdsTicketCard — footer advance', () => {
  it('advances once per tap even when the cook double-taps', async () => {
    h.lines.mockResolvedValue([]);
    const onAdvance = vi.fn();
    renderCard(baseOrder(), { onAdvance });

    const btn = q(`${CARD}-status-advance`)!;
    fireEvent.click(btn);
    fireEvent.click(btn);

    expect(onAdvance).toHaveBeenCalledTimes(1);
    expect(onAdvance.mock.calls[0]![0]).toMatchObject({ id: 'order-1' });
  });

  it('offers no advance on a terminal ticket', async () => {
    h.lines.mockResolvedValue([]);
    for (const status of ['served', 'cancelled'] as Array<KdsOrder['status']>) {
      const view = renderCard(baseOrder({ status }));
      expect(q(`${CARD}-status-advance`)).toBeNull();
      view.unmount();
    }
    expect(nextActionKey('served')).toBeNull();
    expect(nextActionKey('cancelled')).toBeNull();
    expect(nextActionKey('pending')).toBe('kds-advance-start');
    expect(nextActionKey('ready')).toBe('kds-advance-serve');
  });
});

describe('KdsTicketCard — per-item advance outcomes that are not promises', () => {
  const ROW = '[data-testid="kds-order-card-42-item-li-1"]';

  function row(): HTMLElement {
    const el = document.querySelector(ROW);
    if (!el) throw new Error('the line item row was not rendered');
    return el as HTMLElement;
  }

  function statusLabel(): string | null {
    return row().querySelector('.kds-ticket-item-status-label')?.textContent ?? null;
  }

  it('puts the row back when the handler throws synchronously', async () => {
    h.lines.mockResolvedValue([line({ item_status: 'preparing' })]);
    renderCard(baseOrder(), {
      onAdvanceItem: () => { throw new Error('ipc unavailable'); },
    });

    await waitFor(() => expect(q('kds-order-card-42-item-li-1')).not.toBeNull());
    expect(statusLabel()).toBe('Preparing');

    fireEvent.click(row());

    await waitFor(() => expect(statusLabel()).toBe('Preparing'));
  });

  it('puts the row back when the handler answers false without a promise', async () => {
    h.lines.mockResolvedValue([line({ item_status: 'ready' })]);
    renderCard(baseOrder(), { onAdvanceItem: () => false });

    await waitFor(() => expect(q('kds-order-card-42-item-li-1')).not.toBeNull());
    expect(statusLabel()).toBe('Ready');

    fireEvent.click(row());

    await waitFor(() => expect(statusLabel()).toBe('Ready'));
  });

  it('does not call back for a dish that is already served', async () => {
    h.lines.mockResolvedValue([line({ item_status: 'served' })]);
    const onAdvanceItem = vi.fn();
    renderCard(baseOrder(), { onAdvanceItem });

    await waitFor(() => expect(q('kds-order-card-42-item-li-1')).not.toBeNull());
    fireEvent.click(row());
    await settle();

    expect(onAdvanceItem).not.toHaveBeenCalled();
  });

  it('renders the rows inert when no per-item handler is wired', async () => {
    h.lines.mockResolvedValue([line({ item_status: 'preparing' })]);
    renderCard(baseOrder());

    await waitFor(() => expect(q('kds-order-card-42-item-li-1')).not.toBeNull());
    expect(() => fireEvent.click(row())).not.toThrow();
    expect(statusLabel()).toBe('Preparing');
  });
});

describe('KdsTicketCard — edit mode', () => {
  it('focuses the summary, refuses a zero count and saves the trimmed payload', async () => {
    h.lines.mockResolvedValue([]);
    const onSaveItems = vi.fn();
    renderCard(baseOrder({ items_summary: '1x Nasi Goreng', item_count: 1 }), { onSaveItems });

    fireEvent.click(q(`${CARD}-edit-items`)!);

    const summary = q(`${CARD}-edit-input`) as HTMLInputElement;
    await waitFor(() => expect(document.activeElement).toBe(summary));

    fireEvent.change(summary, { target: { value: '  3x Mie Goreng  ' } });
    const count = q(`${CARD}-edit-count`) as HTMLInputElement;
    fireEvent.change(count, { target: { value: '0' } });
    expect(count.value).toBe('1');
    fireEvent.change(count, { target: { value: '3' } });
    expect(count.value).toBe('3');

    fireEvent.keyDown(summary, { key: 'Enter' });

    expect(onSaveItems).toHaveBeenCalledTimes(1);
    expect(onSaveItems).toHaveBeenCalledWith('order-1', '3x Mie Goreng', 3);
    // Saved edits re-read the structured lines.
    await waitFor(() => expect(h.lines.mock.calls.length).toBeGreaterThanOrEqual(2));
    expect(q(`${CARD}-edit-input`)).toBeNull();
  });

  it('disables Save while the summary is blank', async () => {
    h.lines.mockResolvedValue([]);
    renderCard(baseOrder(), { onSaveItems: vi.fn() });

    fireEvent.click(q(`${CARD}-edit-items`)!);
    const summary = q(`${CARD}-edit-input`) as HTMLInputElement;
    fireEvent.change(summary, { target: { value: '   ' } });

    const save = document.querySelector('.kds-ticket-edit-save') as HTMLButtonElement;
    expect(save.disabled).toBe(true);

    // The disabled button is not the only way in: Enter on the summary calls the same
    // handler, so the handler's own guard has to refuse the blank itself.
    fireEvent.keyDown(summary, { key: 'Enter' });
    expect(document.querySelector('.kds-ticket-edit-input')).not.toBeNull();
  });

  it('cancels with Escape on the input and on the edit box, changing nothing', async () => {
    h.lines.mockResolvedValue([]);
    const onSaveItems = vi.fn();
    renderCard(baseOrder({ items_summary: '1x Nasi Goreng' }), { onSaveItems });
    await waitFor(() => expect(document.body.textContent).toContain('1x Nasi Goreng'));

    fireEvent.click(q(`${CARD}-edit-items`)!);
    const summary = q(`${CARD}-edit-input`) as HTMLInputElement;
    fireEvent.change(summary, { target: { value: 'junk' } });
    fireEvent.keyDown(summary, { key: 'Escape' });
    expect(q(`${CARD}-edit-input`)).toBeNull();

    fireEvent.click(q(`${CARD}-edit-items`)!);
    const box = document.querySelector('.kds-ticket-edit') as HTMLElement;
    fireEvent.click(box);
    fireEvent.keyDown(box, { key: 'Escape' });

    expect(q(`${CARD}-edit-input`)).toBeNull();
    expect(onSaveItems).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain('1x Nasi Goreng');
  });
});

describe('KdsTicketCard — what the header and footer show', () => {
  it('carries the table, the rush badge and the arrival/selection classes', async () => {
    h.lines.mockResolvedValue([]);
    renderCard(baseOrder({ table_number: 'T5', priority: true }), { selected: true, isNew: true });

    await settle();
    expect(card().className).toContain('kds-ticket--selected');
    expect(card().className).toContain('kds-ticket--new');
    expect(card().className).toContain('kds-ticket--rush');
    expect(document.querySelector('.kds-ticket-table')?.textContent).toBe('T5');
    expect(document.querySelector('.kds-rush-badge')?.textContent).toBe('RUSH');
    expect(document.querySelector('.kds-service-icon')).not.toBeNull();
  });

  it('hides the order number and table when the board asks it to', async () => {
    h.lines.mockResolvedValue([]);
    renderCard(baseOrder({ table_number: 'T5' }), { showOrderId: false, showTableNumber: false });

    await settle();
    expect(document.querySelector('.order-no')).toBeNull();
    expect(document.querySelector('.kds-ticket-table')).toBeNull();
  });

  it('falls back to the order id when the ticket has no display number', async () => {
    h.lines.mockResolvedValue([]);
    renderCard(baseOrder({ display_number: null }));

    await waitFor(() => expect(q('kds-order-card-order-1')).not.toBeNull());
    expect(q('kds-order-card-order-1-header')).not.toBeNull();
  });
});
