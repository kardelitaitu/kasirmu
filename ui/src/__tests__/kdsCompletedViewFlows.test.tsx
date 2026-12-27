// ── KdsCompletedView: the load loop, the filters and the bucket columns ──
//
// The sibling KdsCompletedView.test.tsx pins the happy render and the reopen
// button. Everything else on the pane had never run: the pane is mounted by
// KdsMainContent with a live token and never hidden, so the no-session guard,
// the inactive guard, both stale-read guards, the failure banner, both order-
// type filters, the bucket collapse and the timestamp fallbacks were all dark.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, waitFor } from '@testing-library/react';
import { useEffect, useState } from 'react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { KdsCompletedView } from '@/features/kds/KdsCompletedView';
import kdsFtl from '@/locales/kds.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const tokenBox = vi.hoisted(() => {
  const listeners = new Set<() => void>();
  const box = {
    token: 'tok-1',
    set(t: string) {
      box.token = t;
      listeners.forEach((l) => l());
    },
    subscribe(l: () => void) {
      listeners.add(l);
      return () => {
        listeners.delete(l);
      };
    },
  };
  return box;
});

const mockList = vi.hoisted(() => vi.fn());

// The store zone arrives from the location profile AFTER the orders do; a null
// answer is what the pane sees in that window (and forever if the read fails).
const tzBox = vi.hoisted(() => ({ value: '+07:00' as string | null }));

vi.mock('@/api/kds', () => ({
  listKdsOrdersScoped: (token: string, status?: string) => mockList(token, status),
}));

// Deterministic store calendar: every fixture is built around 'now', so a zone
// change here would only move which column a ticket lands in.
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => tzBox.value }));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => ({
      sessionToken: useSyncExternalStore(tokenBox.subscribe, () => tokenBox.token),
    }),
  };
});

type OrderOverrides = Partial<{
  id: string;
  display_number: number | null;
  table_number: string | null;
  items_summary: string;
  received_at: string;
  served_at: string | null;
}>;

function makeOrder(over: OrderOverrides = {}) {
  const now = Date.now();
  return {
    id: 'o-1',
    sale_id: 's-1',
    store_id: null,
    status: 'served',
    items_summary: 'Latte x2',
    item_count: 2,
    display_number: 101,
    received_at: new Date(now - 10 * 60000).toISOString(),
    started_at: null,
    ready_at: null,
    served_at: new Date(now).toISOString(),
    prep_time_seconds: 0,
    kitchen_zone: null,
    notes: '',
    table_number: null,
    priority: false,
    ...over,
  };
}

function deferred<T>() {
  let resolve: (v: T) => void = () => {};
  let reject: (e: unknown) => void = () => {};
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

type Props = {
  active?: boolean;
  completedFilter?: 'all' | 'dinein' | 'takeaway';
};

// Prop-driven re-renders need the Fluent provider to survive, and
// rerenderWithProviders would drag in Theme/Toast/Zoom; this harness keeps the
// component instance (and its state) while swapping the props under test.
let setProps: (p: Props) => void = () => {};

function Harness({ initial, onReopen }: { initial: Props; onReopen?: ((id: string) => void) | undefined }) {
  const [state, setState] = useState<Props>(initial);
  // Published from an effect, not during render: reassigning a module binding in
  // render is a side effect the lint rules (rightly) refuse.
  useEffect(() => {
    setProps = (p) => setState((s) => ({ ...s, ...p }));
  }, []);
  return onReopen
    ? <KdsCompletedView {...state} onReopen={onReopen} />
    : <KdsCompletedView {...state} />;
}

function renderView(initial: Props = {}, onReopen?: (id: string) => void) {
  return renderWithFluentSync(<Harness initial={initial} onReopen={onReopen} />, sharedFtl, kdsFtl);
}

function column(id: string): HTMLElement {
  const el = document.querySelector(`[data-testid="kds-completed-col-${id}"]`);
  if (!(el instanceof HTMLElement)) throw new Error(`no column ${id}`);
  return el;
}

beforeEach(() => {
  mockList.mockReset();
  tokenBox.token = 'tok-1';
  tzBox.value = '+07:00';
  mockList.mockResolvedValue([makeOrder()]);
});

describe('KdsCompletedView - the load loop', () => {
  it('issues no read without a session and starts one when the token lands', async () => {
    tokenBox.token = '';
    renderView();

    // The pane paints its spinner and stops: a token-less mount must not fire a
    // scoped read that would answer a permission error.
    expect(document.querySelector('.kds-completed-view--loading')).not.toBeNull();
    expect(mockList).not.toHaveBeenCalled();

    await act(async () => {
      tokenBox.set('tok-2');
    });

    await waitFor(() => expect(mockList).toHaveBeenCalledTimes(1));
    expect(mockList.mock.calls[0]![0]).toBe('tok-2');
    expect(mockList.mock.calls[0]![1]).toBe('served');
    await waitFor(() => expect(document.body.textContent).toContain('101'));
  });

  it('does not fetch while the pane is hidden, and fetches when it becomes visible', async () => {
    renderView({ active: false });
    expect(mockList).not.toHaveBeenCalled();

    await act(async () => {
      setProps({ active: true });
    });

    await waitFor(() => expect(mockList).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(document.body.textContent).toContain('101'));
  });

  it('drops a stale success that lands after a newer read', async () => {
    const first = deferred<ReturnType<typeof makeOrder>[]>();
    const second = deferred<ReturnType<typeof makeOrder>[]>();
    mockList.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    renderView({ active: true });
    await waitFor(() => expect(mockList).toHaveBeenCalledTimes(1));

    // Hiding and re-showing the pane starts a second read while the first is
    // still in flight -- the shape a real tab switch produces.
    await act(async () => {
      setProps({ active: false });
    });
    await act(async () => {
      setProps({ active: true });
    });
    await waitFor(() => expect(mockList).toHaveBeenCalledTimes(2));

    await act(async () => {
      second.resolve([makeOrder({ id: 'new', display_number: 202 })]);
    });
    await waitFor(() => expect(document.body.textContent).toContain('202'));

    await act(async () => {
      first.resolve([makeOrder({ id: 'old', display_number: 909 })]);
    });
    expect(document.body.textContent).not.toContain('909');
    expect(document.body.textContent).toContain('202');
  });

  it('drops a stale failure so it cannot paint over a good read', async () => {
    const first = deferred<ReturnType<typeof makeOrder>[]>();
    const second = deferred<ReturnType<typeof makeOrder>[]>();
    mockList.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    renderView({ active: true });
    await waitFor(() => expect(mockList).toHaveBeenCalledTimes(1));
    await act(async () => {
      setProps({ active: false });
    });
    await act(async () => {
      setProps({ active: true });
    });
    await waitFor(() => expect(mockList).toHaveBeenCalledTimes(2));

    await act(async () => {
      second.resolve([makeOrder({ id: 'new', display_number: 202 })]);
    });
    await waitFor(() => expect(document.body.textContent).toContain('202'));

    await act(async () => {
      first.reject(new Error('late boom'));
    });
    expect(document.querySelector('[role="alert"]')).toBeNull();
    expect(document.body.textContent).toContain('202');
  });

  it('reports a failed read and retries from the banner', async () => {
    mockList.mockRejectedValueOnce(new Error('offline')).mockResolvedValueOnce([makeOrder({ display_number: 303 })]);

    renderView();

    const banner = await waitFor(() => {
      const el = document.querySelector('.kds-completed-error');
      if (!el) throw new Error('no banner yet');
      return el as HTMLElement;
    });
    expect(banner.getAttribute('role')).toBe('alert');
    expect(banner.textContent).toContain('Failed to load completed orders');

    await act(async () => {
      (document.querySelector('[data-testid="kds-completed-retry"]') as HTMLButtonElement).click();
    });

    await waitFor(() => expect(mockList).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(document.body.textContent).toContain('303'));
    expect(document.querySelector('[role="alert"]')).toBeNull();
  });
});

describe('KdsCompletedView - filters, buckets and rows', () => {
  it('splits dine-in from takeaway on the table number', async () => {
    mockList.mockResolvedValue([
      makeOrder({ id: 'a', display_number: 31, table_number: 'Table 90' }),
      makeOrder({ id: 'b', display_number: 32, table_number: null }),
      makeOrder({ id: 'c', display_number: 33, table_number: '   ' }),
    ]);

    renderView({ completedFilter: 'dinein' });
    await waitFor(() => expect(document.body.textContent).toContain('31'));
    expect(document.body.textContent).toContain('Table 90');
    expect(document.body.textContent).not.toContain('32');
    expect(document.body.textContent).not.toContain('33');
  });

  it('shows only the table-less tickets for the takeaway filter', async () => {
    mockList.mockResolvedValue([
      makeOrder({ id: 'a', display_number: 31, table_number: 'Table 90' }),
      makeOrder({ id: 'b', display_number: 32, table_number: null }),
      makeOrder({ id: 'c', display_number: 33, table_number: '   ' }),
    ]);

    renderView({ completedFilter: 'takeaway' });
    await waitFor(() => expect(document.body.textContent).toContain('32'));
    expect(document.body.textContent).toContain('33');
    expect(document.body.textContent).not.toContain('31');
  });

  it('collapses a bucket and expands it again', async () => {
    renderView();
    await waitFor(() => expect(document.body.textContent).toContain('101'));

    const head = column('today');
    expect(head.getAttribute('aria-expanded')).toBe('true');
    expect(document.querySelectorAll('.kds-completed-ticket')).toHaveLength(1);

    await act(async () => {
      head.click();
    });
    expect(column('today').getAttribute('aria-expanded')).toBe('false');
    expect(document.querySelectorAll('.kds-completed-ticket')).toHaveLength(0);

    await act(async () => {
      column('today').click();
    });
    expect(column('today').getAttribute('aria-expanded')).toBe('true');
    expect(document.querySelectorAll('.kds-completed-ticket')).toHaveLength(1);
  });

  it('buckets a ticket by its received_at when served_at is missing', async () => {
    const now = Date.now();
    mockList.mockResolvedValue([
      makeOrder({
        display_number: 401,
        received_at: new Date(now - 90_000).toISOString(),
        served_at: null,
      }),
    ]);

    renderView();
    // served_at is what the DURATION is measured to and what the bucket prefers;
    // with it missing the ticket still files under today via received_at, and the
    // duration degenerates to the zero pad rather than a negative or a crash.
    await waitFor(() => expect(document.body.textContent).toContain('401'));
    expect(column('today').textContent).toContain('(1)');
    expect(column('yesterday').textContent).toContain('(0)');
    expect(document.querySelector('.kds-ticket-time')?.textContent).toBe('0s');
  });

  it('drops a ticket whose timestamps cannot be read at all', async () => {
    mockList.mockResolvedValue([
      makeOrder({ id: 'bad', display_number: 501, received_at: 'not-a-date', served_at: 'nope' }),
      makeOrder({ id: 'good', display_number: 502 }),
    ]);

    renderView();
    await waitFor(() => expect(document.body.textContent).toContain('502'));
    expect(document.body.textContent).not.toContain('501');
    expect(document.querySelectorAll('.kds-completed-ticket')).toHaveLength(1);
  });

  it('falls back to the id for a ticket without a display number, and stays quiet without a reopen handler', async () => {
    mockList.mockResolvedValue([makeOrder({ id: 'o-77', display_number: null })]);

    renderView();

    const reopen = await waitFor(() => {
      const el = document.querySelector('[data-testid="kds-order-card-o-77-status-reopen"]');
      if (!el) throw new Error('no reopen button yet');
      return el as HTMLElement;
    });
    expect(reopen?.getAttribute('aria-label')).toContain('0');
    // No onReopen passed: the button is rendered but the optional call is a no-op.
    // No onReopen passed: the button is rendered, its aria names order 0, and the
    // optional call is a no-op rather than a throw.
    await act(async () => {
      (reopen as HTMLButtonElement).click();
    });
    expect(document.querySelectorAll('.kds-completed-ticket')).toHaveLength(1);
  });

  it('omits the table chip for a table-less ticket', async () => {
    renderView();
    await waitFor(() => expect(document.body.textContent).toContain('101'));
    expect(document.querySelector('.kds-ticket-table')).toBeNull();
  });

  it('says so in every empty bucket', async () => {
    mockList.mockResolvedValue([]);
    renderView();

    await waitFor(() => expect(document.querySelectorAll('.kds-completed-view__empty')).toHaveLength(4));
    expect(document.body.textContent).toContain('No orders');
    expect(column('older').textContent).toContain('(0)');
  });
});
describe('KdsCompletedView - the duration ladder and the missing zone', () => {
  it('prints hours and leftover minutes for a long ticket', async () => {
    const now = Date.now();
    const received = new Date(now - (2 * 60 + 5) * 60_000).toISOString();
    mockList.mockResolvedValue([
      makeOrder({ id: 'long', display_number: 601, received_at: received, served_at: new Date(now).toISOString() }),
    ]);

    renderView();
    await waitFor(() => expect(document.body.textContent).toContain('601'));
    expect(document.querySelector('.kds-ticket-time')?.textContent).toBe('2h 5m');
    // Two hours back is still the store's today, which is the point of the
    // store-calendar buckets rather than a rolling 24h window.
    expect(column('today').textContent).toContain('(1)');
  });

  it('falls back to the UTC calendar while the store zone is unknown', async () => {
    tzBox.value = null;
    renderView();

    // FALLBACK_STORE_TZ keeps the pane filing tickets deterministically instead of
    // reading the host zone, which is the defect the fallback exists to prevent.
    await waitFor(() => expect(document.body.textContent).toContain('101'));
    expect(column('today').textContent).toContain('(1)');
  });
});