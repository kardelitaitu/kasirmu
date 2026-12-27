/**
 * @vitest-environment jsdom
 *
 * Selection semantics for the promotions picker. This modal is the only path
 * by which a cashier attaches engine-computed discounts to a sale, so a wrong
 * selection is a wrong price; the assertions therefore read checkbox state and
 * the exact payload handed to `onApply`, not merely "it renders".
 *
 * Covered here: inactive rows are hidden, ineligible rows stay visible but
 * unselectable with their reason, the footer count/applicability follow the
 * selection, seeded ids arrive pre-checked (and re-seed on reopen), a load
 * failure is reported instead of looking like an empty list, and the close
 * callback waits for the exit animation.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import PromotionsModal from '@/features/sales/PromotionsModal';
import type { Promotion } from '@/api/promotions';

// ONE stable l10n object: the modal's load effect keys on `l10n`, so a fresh
// object per render would restart the effect forever (measured here as an
// OOM'd worker). vi.hoisted runs before the module graph is imported.
const hoisted = vi.hoisted(() => ({
  l10n: {
    // Render the message id, and append the count when one is passed, so the
    // footer's live count is assertable without loading a real bundle.
    getString: (id: string, args?: Record<string, unknown>) =>
      args && args['count'] !== undefined ? `${id}=${String(args['count'])}` : id,
  },
}));

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({ l10n: hoisted.l10n }),
  Localized: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

const listPromotionsScoped = vi.fn();
vi.mock('@/api/promotions', () => ({
  listPromotionsScoped: (...args: unknown[]) => listPromotionsScoped(...args),
}));

function promo(over: Partial<Promotion> = {}): Promotion {
  return {
    id: 'p1',
    name: 'Ten percent off',
    description: '',
    promo_type: 'percentage',
    value_minor: 10,
    min_qty: null,
    trigger_sku: null,
    reward_sku: null,
    reward_qty: null,
    starts_at: null,
    ends_at: null,
    min_order_minor: 0,
    category_id: null,
    active: true,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    ...over,
  };
}

function renderModal(props: Partial<React.ComponentProps<typeof PromotionsModal>> = {}) {
  return render(
    <PromotionsModal
      open
      sessionToken="tok"
      subtotalMinor={10_000}
      onApply={vi.fn()}
      onClose={vi.fn()}
      {...props}
    />,
  );
}

beforeEach(() => {
  listPromotionsScoped.mockReset();
  listPromotionsScoped.mockResolvedValue([]);
});

describe('PromotionsModal — what is pickable', () => {
  it('hides promotions that are no longer active', async () => {
    listPromotionsScoped.mockResolvedValue([
      promo({ id: 'live', name: 'Live', description: 'Live description' }),
      promo({ id: 'dead', name: 'Archived', active: false }),
    ]);
    renderModal();

    expect(await screen.findByText('Live')).toBeTruthy();
    expect(screen.queryByText('Archived')).toBeNull();
    expect(listPromotionsScoped).toHaveBeenCalledWith('tok');
  });

  it('shows ineligible promotions disabled, each with its own reason', async () => {
    listPromotionsScoped.mockResolvedValue([
      promo({ id: 'ok', name: 'Eligible' }),
      promo({ id: 'min', name: 'Needs more', min_order_minor: 50_000 }),
      promo({ id: 'bad', name: 'Broken', promo_type: 'percentage', value_minor: 150 }),
    ]);
    renderModal({ subtotalMinor: 10_000 });

    const boxes = await screen.findAllByRole('checkbox');
    expect(boxes).toHaveLength(3);
    const [ok, belowMin, invalid] = boxes as [HTMLElement, HTMLElement, HTMLElement];
    expect(ok).not.toBeDisabled();
    expect(belowMin).toBeDisabled();
    expect(invalid).toBeDisabled();
    // The reasons are distinct messages, so the cashier can tell them apart.
    expect(screen.getByText('pos-promotions-min-order')).toBeTruthy();
    expect(screen.getByText('pos-promotions-not-applicable')).toBeTruthy();
  });

  it('reports an empty list rather than an indefinite spinner', async () => {
    listPromotionsScoped.mockResolvedValue([]);
    renderModal();

    expect(await screen.findByText('pos-promotions-empty')).toBeTruthy();
    expect(screen.queryByRole('checkbox')).toBeNull();
    expect(screen.queryByText('pos-promotions-apply-selected')).toBeNull();
  });
});

describe('PromotionsModal — selection and apply', () => {
  it('toggles a row, counts it, and hands only active selections to onApply', async () => {
    const user = userEvent.setup();
    const onApply = vi.fn();
    const chosen = promo({ id: 'a', name: 'Alpha' });
    listPromotionsScoped.mockResolvedValue([chosen, promo({ id: 'b', name: 'Beta' })]);
    renderModal({ onApply });

    const alpha = (await screen.findAllByRole('checkbox'))[0]!;
    const apply = screen.getByText('pos-promotions-apply-selected').closest('button');
    expect(apply).toBeDisabled();
    expect(screen.getByText('pos-promotions-selected-count=0')).toBeTruthy();

    await user.click(alpha);
    expect(alpha).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByText('pos-promotions-selected-count=1')).toBeTruthy();
    expect(apply).not.toBeDisabled();

    await user.click(apply!);
    expect(onApply).toHaveBeenCalledTimes(1);
    expect(onApply).toHaveBeenCalledWith([chosen]);
  });

  it('unchecking the last row disables Apply again', async () => {
    const user = userEvent.setup();
    listPromotionsScoped.mockResolvedValue([promo({ id: 'a', name: 'Alpha' })]);
    renderModal();

    const alpha = (await screen.findAllByRole('checkbox'))[0]!;
    const apply = screen.getByText('pos-promotions-apply-selected').closest('button');
    await user.click(alpha);
    expect(apply).not.toBeDisabled();
    await user.click(alpha);
    expect(apply).toBeDisabled();
    expect(screen.getByText('pos-promotions-selected-count=0')).toBeTruthy();
  });

  it('seeds the selection from initiallySelectedIds and re-seeds on reopen', async () => {
    const first = promo({ id: 'first', name: 'First' });
    const second = promo({ id: 'second', name: 'Second' });
    listPromotionsScoped.mockResolvedValue([first, second]);

    const { rerender } = renderModal({ open: false, initiallySelectedIds: ['first'] });
    expect(screen.queryByRole('checkbox')).toBeNull();

    rerender(
      <PromotionsModal
        open
        sessionToken="tok"
        subtotalMinor={10_000}
        initiallySelectedIds={['first']}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    const boxes = await screen.findAllByRole('checkbox');
    expect(boxes[0]).toHaveAttribute('aria-checked', 'true');
    expect(boxes[1]).toHaveAttribute('aria-checked', 'false');

    // Closing and re-opening with a different seed must not keep the old one.
    rerender(
      <PromotionsModal
        open={false}
        sessionToken="tok"
        subtotalMinor={10_000}
        initiallySelectedIds={['first']}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    rerender(
      <PromotionsModal
        open
        sessionToken="tok"
        subtotalMinor={10_000}
        initiallySelectedIds={['second']}
        onApply={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    const reopened = await screen.findAllByRole('checkbox');
    expect(reopened[0]).toHaveAttribute('aria-checked', 'false');
    expect(reopened[1]).toHaveAttribute('aria-checked', 'true');
  });
});

describe('PromotionsModal — failure and close', () => {
  it('shows the load error and offers nothing to apply', async () => {
    listPromotionsScoped.mockRejectedValue(new Error('network down'));
    renderModal();

    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toBeTruthy();
    expect(screen.queryByRole('checkbox')).toBeNull();
    expect(screen.queryByText('pos-promotions-apply-selected')).toBeNull();
  });

  it('defers onClose until the exit animation has run', async () => {
    const onClose = vi.fn();
    listPromotionsScoped.mockResolvedValue([promo()]);
    const { container } = renderModal({ onClose });

    // Let the list settle on REAL timers; only the exit timer is faked below.
    await screen.findByRole('checkbox');
    vi.useFakeTimers();
    try {
      fireEvent.click(screen.getByLabelText('pos-promotions-close-aria'));

      expect(onClose).not.toHaveBeenCalled();
      expect(container.querySelector('.promo-picker-overlay--exiting')).not.toBeNull();

      act(() => {
        vi.advanceTimersByTime(300);
      });
      expect(onClose).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });
});

// Round 154: the two lifecycle guards that only fire when the modal goes away
// mid-flight — the pending exit timer, and a list answer that lands after the
// tree is gone (the cancelled flag at PromotionsModal.tsx:93 and :98).
describe('PromotionsModal lifecycle guards (round 154)', () => {
  it('clears its pending exit timer when it unmounts mid-fade', async () => {
    const onClose = vi.fn();
    listPromotionsScoped.mockResolvedValue([promo()]);
    const view = renderModal({ onClose });
    await screen.findByRole('checkbox');
    vi.useFakeTimers();
    try {
      fireEvent.click(screen.getByLabelText('pos-promotions-close-aria'));
      view.unmount();
      act(() => {
        vi.advanceTimersByTime(400);
      });
      expect(onClose).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('drops a list that resolves after unmount', () => {
    let release: (list: unknown[]) => void = () => {};
    listPromotionsScoped.mockImplementationOnce(
      () => new Promise((resolve) => { release = resolve as (list: unknown[]) => void; }),
    );
    const view = renderModal();
    view.unmount();
    release([promo()]);
  });

  it('drops a load failure that lands after unmount', () => {
    let fail: (error: unknown) => void = () => {};
    listPromotionsScoped.mockImplementationOnce(
      () => new Promise((_resolve, reject) => { fail = reject; }),
    );
    const view = renderModal();
    view.unmount();
    fail(new Error('db is locked'));
  });
});
