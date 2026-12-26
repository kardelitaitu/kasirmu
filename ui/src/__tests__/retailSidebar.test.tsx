// ── RetailSidebar: the docked Store-POS sidebar ──────────────────────────
//
// The sidebar was reachable only through the full RetailPosScreen suite, which
// renders the screen and pokes the real trigger; nothing exercised the panel's
// own contracts. Those contracts are the ones a regression breaks silently:
//
//   - shiftLoading / hasActiveShift choose between three DIFFERENT row sets
//     (loading = no shift row at all, open = Close current shift, closed = Open
//     a new shift). Rendering a stale row here invites a double open/close.
//   - tables and KDS are feature/entitlement gated, so the row must be ABSENT,
//     not disabled.
//   - every action must close the panel, and Escape must close it and return
//     focus to the trigger (the roving keys depend on the panel being open).
//   - closing plays an exit animation: the panel stays mounted while
//     `.retail-sidebar--exiting` is set, or the close snaps.

import { describe, it, expect, vi, afterEach } from 'vitest';
import { useRef, useState } from 'react';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import kdsFtl from '@/locales/kds.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import {
  RetailSidebar,
  type RetailSidebarActions,
  type RetailSidebarProfile,
} from '@/features/retail/RetailSidebar';

// The real hook starts an updater probe on mount; the footer only needs the
// formatted strings, so the probe is stubbed rather than awaited.
vi.mock('@/hooks/useVersionStatus', () => ({
  useVersionStatus: () => ({ currentVersion: '0.0.43', buildId: 'abc1234', state: 'latest' }),
}));

const FTL = [salesFtl, productsFtl, kdsFtl, tablesFtl];

function actions(over: Partial<RetailSidebarActions> = {}): RetailSidebarActions {
  return {
    shiftLoading: false,
    hasActiveShift: true,
    onOpenShift: vi.fn(),
    onCloseShift: vi.fn(),
    onOpenHistory: vi.fn(),
    onOpenCustomers: vi.fn(),
    onOpenStock: vi.fn(),
    showTables: false,
    onOpenTables: vi.fn(),
    showKitchenDisplay: false,
    onOpenKitchenDisplay: vi.fn(),
    onOpenOptions: vi.fn(),
    onOpenShortcuts: vi.fn(),
    onRequestExit: vi.fn(),
    ...over,
  };
}

/**
 * Host with a real trigger button, so focus restoration can be observed.
 * `profile: null` is distinct from omitting the prop: the component's own
 * default is "no profile block", and passing undefined would silently select
 * the default-cashier fallback instead of testing the absent case.
 */
function Host({
  actions: a,
  profile = { displayName: 'Sari', roleName: 'cashier' },
}: {
  actions: RetailSidebarActions;
  profile?: RetailSidebarProfile | null;
}) {
  const [open, setOpen] = useState(true);
  const sidebarRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button ref={triggerRef} type="button" onClick={() => setOpen(true)}>
        trigger
      </button>
      <RetailSidebar
        open={open}
        onOpenChange={setOpen}
        sidebarRef={sidebarRef}
        triggerRef={triggerRef}
        actions={a}
        profile={profile ?? undefined}
      />
    </>
  );
}

const panel = () => screen.getByRole('region');

afterEach(() => {
  vi.useRealTimers();
});

describe('RetailSidebar identity and shift rows', () => {
  it('shows the cashier name, role and uppercase initial', () => {
    renderWithFluentSync(<Host actions={actions()} />, ...FTL);
    expect(panel().querySelector('.retail-sidebar-name')?.textContent).toBe('Sari');
    expect(panel().querySelector('.retail-sidebar-role')?.textContent).toBe('cashier');
    expect(panel().querySelector('.retail-sidebar-avatar')?.textContent).toBe('S');
    // Two dividers exist when a profile is shown: one under the identity block
    // and one between the shift row and the operations. Counting them by class
    // is the only unambiguous check -- both carry role="separator".
    expect(panel().querySelectorAll('.retail-sidebar-divider').length).toBe(2);
  });

  it('omits the header block entirely when no profile is known', () => {
    renderWithFluentSync(<Host actions={actions()} profile={null} />, ...FTL);
    expect(panel().querySelector('.retail-sidebar-name')).toBeNull();
    // Only the operations divider survives; the identity block and its divider are gone.
    expect(panel().querySelectorAll('.retail-sidebar-divider').length).toBe(1);
  });

  it('offers Close shift when a shift is active', async () => {
    const a = actions({ hasActiveShift: true });
    renderWithFluentSync(<Host actions={a} />, ...FTL);
    await userEvent.click(screen.getByTestId('retail-sidebar-close-shift'));
    expect(a.onCloseShift).toHaveBeenCalledTimes(1);
    expect(a.onOpenShift).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull());
  });

  it('offers Open shift when no shift is active', async () => {
    const a = actions({ hasActiveShift: false });
    renderWithFluentSync(<Host actions={a} />, ...FTL);
    await userEvent.click(screen.getByTestId('retail-sidebar-open-shift'));
    expect(a.onOpenShift).toHaveBeenCalledTimes(1);
    expect(a.onCloseShift).not.toHaveBeenCalled();
  });

  it('renders NO shift row while the shift lookup is in flight', () => {
    renderWithFluentSync(<Host actions={actions({ shiftLoading: true })} />, ...FTL);
    expect(screen.queryByTestId('retail-sidebar-open-shift')).toBeNull();
    expect(screen.queryByTestId('retail-sidebar-close-shift')).toBeNull();
    // The rest of the panel is still usable while the shift row is withheld.
    expect(screen.getByTestId('retail-sidebar-history')).toBeInTheDocument();
  });
});

describe('RetailSidebar entitlement-gated rows', () => {
  it('hides Tables and Kitchen Display when both are unreachable', () => {
    renderWithFluentSync(<Host actions={actions()} />, ...FTL);
    // Absent, not disabled: a disabled row would still advertise the feature.
    expect(screen.queryByTestId('retail-sidebar-tables')).toBeNull();
    expect(screen.queryByTestId('retail-sidebar-kds')).toBeNull();
  });

  it('renders the Tables row when the feature is on', () => {
    renderWithFluentSync(<Host actions={actions({ showTables: true })} />, ...FTL);
    expect(screen.getByTestId('retail-sidebar-tables')).toBeInTheDocument();
    expect(screen.queryByTestId('retail-sidebar-kds')).toBeNull();
  });

  it('renders the Kitchen Display row when the entitlement is present', () => {
    renderWithFluentSync(<Host actions={actions({ showKitchenDisplay: true })} />, ...FTL);
    expect(screen.getByTestId('retail-sidebar-kds')).toBeInTheDocument();
    expect(screen.queryByTestId('retail-sidebar-tables')).toBeNull();
  });
});

describe('RetailSidebar actions close the panel', () => {
  const ROWS = [
    ['retail-sidebar-history', 'onOpenHistory'],
    ['retail-sidebar-customers', 'onOpenCustomers'],
    ['retail-sidebar-stock', 'onOpenStock'],
    ['retail-sidebar-options', 'onOpenOptions'],
    ['retail-sidebar-shortcuts', 'onOpenShortcuts'],
    ['retail-sidebar-exit', 'onRequestExit'],
  ] as const;

  it.each(ROWS)('%s calls its handler once and closes', async (testId, handler) => {
    const a = actions();
    renderWithFluentSync(<Host actions={a} />, ...FTL);
    await userEvent.click(screen.getByTestId(testId));
    expect(a[handler]).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull());
  });

  it('closes on Escape and hands focus back to the trigger', async () => {
    renderWithFluentSync(<Host actions={actions()} />, ...FTL);
    const trigger = screen.getByRole('button', { name: 'trigger' });
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull());
    expect(trigger).toHaveFocus();
  });

  it('closes on a click outside but not on a click inside', async () => {
    renderWithFluentSync(<Host actions={actions()} />, ...FTL);
    await userEvent.click(panel());
    expect(screen.getByRole('region')).toBeInTheDocument();
    await userEvent.click(document.body);
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull());
  });

  it('keeps the panel mounted while the exit animation runs', async () => {
    renderWithFluentSync(<Host actions={actions()} />, ...FTL);
    await userEvent.keyboard('{Escape}');
    // Still mounted, and marked exiting, so the slide-out can play.
    expect(panel().className).toContain('retail-sidebar--exiting');
    await waitFor(() => expect(screen.queryByRole('region')).toBeNull(), { timeout: 2000 });
  });
});

describe('RetailSidebar roving keyboard navigation', () => {
  it('moves with ArrowDown/ArrowUp and jumps with Home/End, wrapping at both ends', async () => {
    const a = actions({ showTables: true });
    renderWithFluentSync(<Host actions={a} />, ...FTL);
    const rows = within(panel()).getAllByRole('button');
    rows[0]!.focus();
    expect(rows[0]).toHaveFocus();

    await userEvent.keyboard('{ArrowDown}');
    expect(rows[1]).toHaveFocus();

    await userEvent.keyboard('{End}');
    expect(rows[rows.length - 1]).toHaveFocus();

    // ArrowDown from the last row wraps to the first.
    await userEvent.keyboard('{ArrowDown}');
    expect(rows[0]).toHaveFocus();

    await userEvent.keyboard('{ArrowUp}');
    expect(rows[rows.length - 1]).toHaveFocus();

    await userEvent.keyboard('{Home}');
    expect(rows[0]).toHaveFocus();
  });
});

describe('RetailSidebar footer', () => {
  it('renders the build identity and the copyright line', () => {
    renderWithFluentSync(<Host actions={actions()} />, ...FTL);
    const version = panel().querySelector('.retail-sidebar-version')?.textContent ?? '';
    expect(version).not.toBe('');
    expect(panel().querySelector('.retail-sidebar-copyright')?.textContent).toMatch(/kasir\.mu/);
  });
});
