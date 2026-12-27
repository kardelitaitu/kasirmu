// ── CartLineItem — the affordances the main suite never presses ──────
//
// The 22-case sibling covers the row's structure, price override, qty
// controls and the note modal's save/clear. Its own-suite coverage was
// 55/74 statements, and the dark set was every OPTIONAL affordance: the
// add-modifier button (only when onEditModifiers is present and the line has
// no modifiers), the edit-modifiers twin (only when it DOES have some), both
// swipe callbacks, the qty-change flash effect, the note badge's keyboard
// twin, and the modal's own close/cancel paths. Those are driven here.

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import { CartLineItem } from '@/features/sales/components/CartLineItem';
import type { CartLine, LineId, Sku } from '@/types/domain';

const { triggerInteractionMock, swipe } = vi.hoisted(() => ({
  triggerInteractionMock: vi.fn(),
  swipe: { left: null as null | (() => void), right: null as null | (() => void) },
}));

vi.mock('@/utils/interaction', () => ({
  triggerInteraction: (name: string) => triggerInteractionMock(name),
}));

// The real hook listens for touch gestures; capturing its callbacks keeps the
// suite about what the row does when a swipe is reported, not about jsdom's
// touch model.
vi.mock('@/hooks/useSwipe', () => ({
  useSwipe: (handlers: { onSwipeLeft?: () => void; onSwipeRight?: () => void }) => {
    swipe.left = handlers.onSwipeLeft ?? null;
    swipe.right = handlers.onSwipeRight ?? null;
    return { onTouchStart: vi.fn(), onTouchEnd: vi.fn() };
  },
}));

const PRICE = { minor_units: 15000, currency: 'IDR' };

function makeLine(over: Partial<CartLine> = {}): CartLine {
  return {
    id: 'line-1' as LineId,
    sku: 'SKU-1' as Sku,
    qty: 2,
    unit_price: PRICE,
    name: 'Fried Rice',
    ...over,
  } as CartLine;
}

function renderItem(props: Record<string, unknown> = {}) {
  const onRemove = vi.fn();
  const onEditModifiers = vi.fn();
  const onUpdateNote = vi.fn();
  const outerClick = vi.fn();
  const line = (props['line'] as CartLine | undefined) ?? makeLine();
  const result = render(
    <div role="presentation" onClick={outerClick}>
      {withFluent(
        <CartLineItem
          line={line}
          onRemove={onRemove}
          onDecreaseQty={vi.fn()}
          onIncreaseQty={vi.fn()}
          onEditModifiers={onEditModifiers}
          onUpdateNote={onUpdateNote}
          {...(props as Record<string, never>)}
        />,
        salesFtl,
      )}
    </div>,
  );
  return { ...result, line, onRemove, onEditModifiers, onUpdateNote, outerClick };
}

beforeEach(() => {
  triggerInteractionMock.mockClear();
  swipe.left = null;
  swipe.right = null;
});

afterEach(() => {
  vi.useRealTimers();
});

describe('CartLineItem — modifiers', () => {
  it('offers customization only on a line that has no modifiers yet', () => {
    const { onEditModifiers, line, outerClick } = renderItem();
    const button = screen.getByTestId('cart-line-add-modifier-btn');
    fireEvent.click(button);
    expect(onEditModifiers).toHaveBeenCalledWith(line);
    // The button stops propagation, so the row's own click never fires.
    expect(outerClick).not.toHaveBeenCalled();
  });

  it('swaps to the edit button once the line carries modifiers', () => {
    const withMods = makeLine({
      modifiers: [{ groupId: 'g1', modifierId: 'm1', modifierName: 'Extra egg', priceMinor: 2000 }],
    } as Partial<CartLine>);
    const { onEditModifiers, line } = renderItem({ line: withMods });
    expect(screen.queryByTestId('cart-line-add-modifier-btn')).toBeNull();
    const edit = screen.getByTestId('cart-line-edit-modifiers-btn');
    fireEvent.click(edit);
    expect(onEditModifiers).toHaveBeenCalledWith(line);
  });
});

describe('CartLineItem — gestures and the qty flash', () => {
  it('reveals the remove panel on a left swipe and hides it on a right one', () => {
    const { container } = renderItem();
    const wrap = container.querySelector('.pos-cart-line-wrap') as HTMLElement;
    expect(wrap.className).not.toContain('--revealed');
    act(() => (swipe.left as () => void)());
    expect(container.querySelector('.pos-cart-line-wrap')!.className).toContain('--revealed');
    act(() => (swipe.right as () => void)());
    expect(container.querySelector('.pos-cart-line-wrap')!.className).not.toContain('--revealed');
  });

  it('flashes the quantity and clears the flash on its own timer', () => {
    vi.useFakeTimers();
    const line = makeLine({ qty: 2 });
    const { rerender, container } = renderItem({ line });
    expect(container.querySelector('.pos-cart-line-wrap')!.className).not.toContain('--qty-flash');
    act(() => rerender(
      <div>
        {withFluent(
          <CartLineItem
            line={{ ...line, qty: 3 }}
            onRemove={vi.fn()}
            onDecreaseQty={vi.fn()}
            onIncreaseQty={vi.fn()}
          />,
          salesFtl,
        )}
      </div>,
    ));
    expect(container.querySelector('.pos-cart-line-wrap')!.className).toContain('--qty-flash');
    expect(triggerInteractionMock).toHaveBeenCalledWith('qty-change');
    act(() => vi.advanceTimersByTime(400));
    expect(container.querySelector('.pos-cart-line-wrap')!.className).not.toContain('--qty-flash');
  });
});

describe('CartLineItem — the note badge keyboard twin and the modal exits', () => {
  it('opens the editor from Enter and from Space, and from nothing else', () => {
    const noted = makeLine({ note: 'Extra spicy' } as Partial<CartLine>);
    renderItem({ line: noted });
    const badge = screen.getByTestId('cart-line-note');
    fireEvent.keyDown(badge, { key: 'a' });
    expect(screen.queryByTestId('cart-line-note-save-btn')).toBeNull();
    fireEvent.keyDown(badge, { key: 'Enter' });
    expect(screen.getByTestId('cart-line-note-save-btn')).toBeTruthy();
    fireEvent.click(screen.getByText('Cancel'));
    fireEvent.keyDown(screen.getByTestId('cart-line-note'), { key: ' ' });
    expect(screen.getByTestId('cart-line-note-save-btn')).toBeTruthy();
  });

  it('closes the editor through the modal own close control', async () => {
    const noted = makeLine({ note: 'Less salt' } as Partial<CartLine>);
    renderItem({ line: noted });
    fireEvent.click(screen.getByTestId('cart-line-note'));
    expect(screen.getByTestId('cart-line-note-save-btn')).toBeTruthy();
    // Modal's close button is the dialog's own control, not the footer Cancel.
    // Modal's header X (closeButtonPosition defaults to 'inside', no testid)
    // runs through requestClose, i.e. the exit animation before onClose fires.
    const closer = screen.getByRole('dialog').querySelector('.modal-close-btn') as HTMLElement;
    fireEvent.click(closer);
    await waitFor(() => expect(screen.queryByTestId('cart-line-note-save-btn')).toBeNull());
  });
});
