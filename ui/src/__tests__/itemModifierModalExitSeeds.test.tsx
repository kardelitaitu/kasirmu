// ── ItemModifierModal: seeded selections, the exit fade and the batched cap ──
//
// The sibling suite drives one click at a time through userEvent, so three
// regions had never run: the initialSelections seeding (both the state
// initializer and the reset-on-open effect), the entire exit-fade lifecycle
// (the reopen cancel, the re-entry guard and the unmount timer) and the
// multi-select cap when two options are added before React re-renders and
// disables the third button.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import type { Mock } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import type { ReactElement } from 'react';
import ItemModifierModal from '@/features/sales/components/ItemModifierModal';
import type {
  ItemModifierModalProps,
  ModifierGroup,
  ModifierSelection,
} from '@/features/sales/components/ItemModifierModal';

const FTL = `
modifier-no-options = No customisation options available
modifier-dialog-aria = Customise { $productName }
modifier-free = Free
modifier-base-price = Base price
modifier-addons = Add-ons
modifier-total = Total
cancel = Cancel
close = Close
modifier-add-to-cart = Add to Order
modifier-group-impossible = { $group } needs { $min } choices but only { $available } are available.
`;

function renderModal(ui: ReactElement) {
  const bundle = new FluentBundle('en-US', { useIsolating: false });
  bundle.addResource(new FluentResource(FTL));
  const l10n = new ReactLocalization([bundle]);
  return render(<LocalizationProvider l10n={l10n}>{ui}</LocalizationProvider>);
}

const sides: ModifierGroup = {
  id: 'grp-sides',
  name: 'Add Sides',
  minSelections: 0,
  maxSelections: 2,
  sortOrder: 2,
  modifiers: [
    { id: 'fries', name: 'French Fries', priceMinor: 5000, sortOrder: 1, isDefault: false },
    { id: 'salad', name: 'Side Salad', priceMinor: 3000, sortOrder: 2, isDefault: false },
    { id: 'onion', name: 'Onion Rings', priceMinor: 7000, sortOrder: 3, isDefault: false },
  ],
};

const doneness: ModifierGroup = {
  id: 'grp-doneness',
  name: 'Doneness',
  minSelections: 1,
  maxSelections: 1,
  sortOrder: 1,
  modifiers: [
    { id: 'rare', name: 'Rare', priceMinor: 0, sortOrder: 1, isDefault: false },
    { id: 'medium', name: 'Medium', priceMinor: 0, sortOrder: 2, isDefault: true },
  ],
};

function selection(groupId: string, modifierId: string, priceMinor = 0): ModifierSelection {
  return { groupId, groupName: groupId, modifierId, modifierName: modifierId, priceMinor };
}

function confirmButton(): HTMLElement {
  return screen.getByRole('button', { name: 'Add to Order' });
}

function baseProps(over: Partial<ItemModifierModalProps> = {}): ItemModifierModalProps {
  return {
    open: true,
    productName: 'Grilled Ribeye',
    basePriceMinor: 150000,
    currency: 'IDR',
    groups: [doneness, sides],
    onConfirm: vi.fn(),
    onClose: vi.fn(),
    ...over,
  };
}

let onConfirm: Mock<(selections: ModifierSelection[], totalPriceMinor: number) => void>;
let onClose: Mock<() => void>;

beforeEach(() => {
  onConfirm = vi.fn();
  onClose = vi.fn();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('ItemModifierModal - seeded selections', () => {
  it('opens with the caller-seeded choices instead of the group defaults', () => {
    renderModal(
      <ItemModifierModal
        {...baseProps({
          initialSelections: [selection('grp-doneness', 'rare'), selection('grp-sides', 'fries', 5000)],
          onConfirm,
          onClose,
        })}
      />,
    );

    // Rare wins over the Medium default: an edited cart line reopens on what the
    // cashier actually chose, not on the menu's defaults.
    expect(screen.getByTestId('modifier-rare')).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByTestId('modifier-medium')).toHaveAttribute('aria-checked', 'false');
    expect(screen.getByTestId('modifier-fries')).toHaveAttribute('aria-checked', 'true');

    fireEvent.click(confirmButton());
    expect(onConfirm).toHaveBeenCalledTimes(1);
    const [selections, total] = onConfirm.mock.calls[0]!;
    expect(selections.map((s) => s.modifierId).sort()).toEqual(['fries', 'rare']);
    expect(total).toBe(155000);
  });

  it('collects several seeds that name the same group', () => {
    renderModal(
      <ItemModifierModal
        {...baseProps({
          // Two seeds inside one group is the arm where the accumulator has to
          // reuse the set it already created for that group id.
          initialSelections: [
            selection('grp-doneness', 'medium'),
            selection('grp-sides', 'fries', 5000),
            selection('grp-sides', 'salad', 3000),
          ],
          onConfirm,
          onClose,
        })}
      />,
    );

    expect(screen.getByTestId('modifier-fries')).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByTestId('modifier-salad')).toHaveAttribute('aria-checked', 'true');
    expect(screen.queryByTestId('modifier-onion')).toHaveAttribute('aria-checked', 'false');

    fireEvent.click(confirmButton());
    expect(onConfirm.mock.calls[0]![1]).toBe(158000);
  });

  it('re-seeds when the caller swaps the seeds while the modal stays open', () => {
    const props = baseProps({ initialSelections: [selection('grp-sides', 'fries', 5000)], onConfirm, onClose });
    const { rerender } = renderModal(<ItemModifierModal {...props} />);
    expect(screen.getByTestId('modifier-fries')).toHaveAttribute('aria-checked', 'true');

    act(() => {
      rerender(
        <LocalizationProvider l10n={new ReactLocalization([(() => {
          const b = new FluentBundle('en-US', { useIsolating: false });
          b.addResource(new FluentResource(FTL));
          return b;
        })()])}>
          <ItemModifierModal {...props} initialSelections={[selection('grp-sides', 'onion', 7000)]} />
        </LocalizationProvider>,
      );
    });

    // The reset effect replaces the working set wholesale, so the old seed is gone
    // rather than merged -- a merge would silently accumulate across cart edits.
    expect(screen.getByTestId('modifier-onion')).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByTestId('modifier-fries')).toHaveAttribute('aria-checked', 'false');
  });
});

describe('ItemModifierModal - the exit fade', () => {
  it('keeps the surface mounted through the fade and then drops it', () => {
    vi.useFakeTimers();
    const props = baseProps({ onConfirm, onClose });
    const { rerender } = renderModal(<ItemModifierModal {...props} />);

    fireEvent.click(screen.getByRole('button', { name: 'Close' }));

    // onClose is synchronous by contract; the surface is the fade's own business.
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(document.querySelector('.modifier-overlay--exiting')).not.toBeNull();

    // The parent honours onClose immediately and flips open to false. The render
    // gate has to hold the surface anyway, or the fade never plays.
    const bundle = new FluentBundle('en-US', { useIsolating: false });
    bundle.addResource(new FluentResource(FTL));
    const l10n = new ReactLocalization([bundle]);
    act(() => {
      rerender(
        <LocalizationProvider l10n={l10n}>
          <ItemModifierModal {...props} open={false} />
        </LocalizationProvider>,
      );
    });
    expect(document.querySelector('.modifier-modal')).not.toBeNull();
    expect(document.querySelector('.modifier-overlay--exiting')).not.toBeNull();

    act(() => {
      vi.advanceTimersByTime(300);
    });

    expect(document.querySelector('.modifier-modal')).toBeNull();
    expect(document.querySelector('.modifier-overlay')).toBeNull();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('refuses a second close while the fade is running', () => {
    vi.useFakeTimers();
    renderModal(<ItemModifierModal {...baseProps({ onConfirm, onClose })} />);

    const close = screen.getByRole('button', { name: 'Close' });
    fireEvent.click(close);
    fireEvent.click(close);
    fireEvent.click(document.querySelector('.modifier-overlay')!);

    // The overlay is still mounted and still listening; without the exiting guard
    // every one of those clicks would call the parent's onClose again.
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('cancels a pending fade when the caller reopens the modal', () => {
    vi.useFakeTimers();
    const props = baseProps({ onConfirm, onClose });
    const { rerender } = renderModal(<ItemModifierModal {...props} />);

    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(document.querySelector('.modifier-overlay--exiting')).not.toBeNull();

    const bundle = new FluentBundle('en-US', { useIsolating: false });
    bundle.addResource(new FluentResource(FTL));
    const l10n = new ReactLocalization([bundle]);
    act(() => {
      rerender(
        <LocalizationProvider l10n={l10n}>
          <ItemModifierModal {...props} open={false} />
        </LocalizationProvider>,
      );
    });
    act(() => {
      rerender(
        <LocalizationProvider l10n={l10n}>
          <ItemModifierModal {...props} open />
        </LocalizationProvider>,
      );
    });

    // Reopened inside the 300ms window: the fade is cancelled, the surface is live
    // again, and the pending timer cannot later hide a modal the user is using.
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(document.querySelector('.modifier-overlay--exiting')).toBeNull();
    act(() => {
      vi.advanceTimersByTime(400);
    });
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });
});

describe('ItemModifierModal - the cap under batching', () => {
  it('stops at maxSelections when three options are clicked before a re-render', () => {
    renderModal(<ItemModifierModal {...baseProps({ onConfirm, onClose })} />);

    // Between clicks React has not re-rendered, so the third button is still
    // enabled in the DOM: the guard inside the state updater is what holds the
    // line, not the disabled attribute.
    act(() => {
      fireEvent.click(screen.getByTestId('modifier-fries'));
      fireEvent.click(screen.getByTestId('modifier-salad'));
      fireEvent.click(screen.getByTestId('modifier-onion'));
    });

    expect(screen.getByTestId('modifier-fries')).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByTestId('modifier-salad')).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByTestId('modifier-onion')).toHaveAttribute('aria-checked', 'false');

    fireEvent.click(confirmButton());
    // 5000 + 3000, with the refused 7000 option left out of the total.
    expect(onConfirm.mock.calls[0]![1]).toBe(158000);
  });

  it('swaps the choice in a single-select group rather than stacking it', () => {
    renderModal(<ItemModifierModal {...baseProps({ onConfirm, onClose })} />);

    act(() => {
      fireEvent.click(screen.getByTestId('modifier-rare'));
      fireEvent.click(screen.getByTestId('modifier-medium'));
    });

    expect(screen.getByTestId('modifier-rare')).toHaveAttribute('aria-checked', 'false');
    expect(screen.getByTestId('modifier-medium')).toHaveAttribute('aria-checked', 'true');
  });
});
describe('ItemModifierModal - Escape and the radio re-click', () => {
  it('closes through the focus trap on Escape', () => {
    renderModal(<ItemModifierModal {...baseProps({ onConfirm, onClose })} />);

    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });

    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector('.modifier-overlay--exiting')).not.toBeNull();
  });

  it('ignores Escape once the fade has started', () => {
    vi.useFakeTimers();
    renderModal(<ItemModifierModal {...baseProps({ onConfirm, onClose })} />);

    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });

    // The trap is suspended on exiting, so the key cannot reach requestClose a
    // second time and the parent is told exactly once.
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('does not let a required radio be deselected by re-clicking it', () => {
    renderModal(<ItemModifierModal {...baseProps({ onConfirm, onClose })} />);

    // Medium is the default seed for a min=1/max=1 group; the standard radio
    // contract says a second press keeps it rather than leaving the group empty.
    expect(screen.getByTestId('modifier-medium')).toHaveAttribute('aria-checked', 'true');
    act(() => {
      fireEvent.click(screen.getByTestId('modifier-medium'));
    });
    expect(screen.getByTestId('modifier-medium')).toHaveAttribute('aria-checked', 'true');

    fireEvent.click(confirmButton());
    expect(onConfirm).toHaveBeenCalledTimes(1);
    const ids = onConfirm.mock.calls[0]![0].map((s) => s.modifierId);
    expect(ids).toEqual(['medium']);
  });
});
describe('ItemModifierModal - a group with no seed yet', () => {
  it('starts a fresh set for a group the seeds never mentioned', () => {
    renderModal(
      <ItemModifierModal
        {...baseProps({
          initialSelections: [selection('grp-doneness', 'rare')],
          onConfirm,
          onClose,
        })}
      />,
    );

    // A caller that seeds only some groups leaves the rest absent from the map;
    // the first click in such a group has to create its set rather than throw.
    expect(screen.getByTestId('modifier-fries')).toHaveAttribute('aria-checked', 'false');
    act(() => {
      fireEvent.click(screen.getByTestId('modifier-fries'));
    });
    expect(screen.getByTestId('modifier-fries')).toHaveAttribute('aria-checked', 'true');

    fireEvent.click(confirmButton());
    expect(onConfirm.mock.calls[0]![1]).toBe(155000);
  });
});