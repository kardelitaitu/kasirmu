//! Coverage for the three small analytics chrome components that the
//! screen suites never reach: SessionRecoveryBanner had NO suite at all
//! (AnalyticsScreen.test.tsx:2554 records that its state "belongs to
//! SessionRecoveryBanner's own suite"), and CommandPalette's per-row
//! mouse handlers plus CacheMetricsPanel's empty-table row are arms the
//! screen-level cases skip.
//!
//! AnalyticsCardFrame's `if (items.length === 0) return;` guard stays
//! uncovered on purpose: two menu items (expand, collapse) are never
//! disabled, so the querySelectorAll in that handler can never come back
//! empty. That is dead defensive code, not a missing test.

import { describe, expect, it, vi } from 'vitest';
import React from 'react';
import { fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluent, renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import { SessionRecoveryBanner } from '@/features/analytics/components/SessionRecoveryBanner';
import { CommandPalette } from '@/features/analytics/components/CommandPalette';
import { CacheMetricsPanel } from '@/features/analytics/components/CacheMetricsPanel';
import { analyticsDataCache } from '@/features/analytics/analytics-cache';

const FTL = [analyticsFtl, sharedFtl] as const;

describe('SessionRecoveryBanner', () => {
  it('renders both lines of the session-expired notice and fires the sign-in action', async () => {
    const onSignInAgain = vi.fn();
    renderWithFluentSync(<SessionRecoveryBanner onSignInAgain={onSignInAgain} />, ...FTL);

    const banner = screen.getByTestId('analytics-session-banner');
    expect(banner).toHaveAttribute('role', 'alert');
    expect(banner).toHaveTextContent(/Session expired/);
    expect(banner).toHaveTextContent(/Sign in again/);

    await userEvent.click(
      screen.getByRole('button', { name: /sign in again/i }),
    );
    expect(onSignInAgain).toHaveBeenCalledTimes(1);
  });
});

describe('CommandPalette row hands', () => {
  const items = [
    { kind: 'product', value: 'p1', label: 'Indomie Goreng', hint: 'Enter' },
    { kind: 'product', value: 'p2', label: 'Teh Botol', hint: '' },
  ];

  const mount = async () => {
    const onIndexChange = vi.fn();
    const onRunItem = vi.fn();
    await renderWithFluent(
      <CommandPalette
        open
        query=""
        activeIndex={-1}
        filteredItems={items}
        inputRef={{ current: null }}
        onQueryChange={vi.fn()}
        onIndexChange={onIndexChange}
        onClose={vi.fn()}
        onRunItem={onRunItem}
      />,
      ...FTL,
    );
    return { onIndexChange, onRunItem };
  };

  it('reports the hovered row index and runs the clicked item', async () => {
    const { onIndexChange, onRunItem } = await mount();
    const rows = document.querySelectorAll<HTMLButtonElement>('.analytics-palette-item');
    expect(rows).toHaveLength(2);

    fireEvent.mouseEnter(rows[0]!);
    expect(onIndexChange).toHaveBeenCalledWith(0);
    fireEvent.mouseEnter(rows[1]!);
    expect(onIndexChange).toHaveBeenLastCalledWith(1);

    await userEvent.click(rows[1]!);
    expect(onRunItem).toHaveBeenCalledWith(items[1]);
    expect(onRunItem).toHaveBeenCalledTimes(1);
  });

  it('closes from the backdrop but not from a click inside the panel', async () => {
    const onClose = vi.fn();
    await renderWithFluent(
      <CommandPalette
        open
        query=""
        activeIndex={0}
        filteredItems={items}
        inputRef={{ current: null }}
        onQueryChange={vi.fn()}
        onIndexChange={vi.fn()}
        onClose={onClose}
        onRunItem={vi.fn()}
      />,
      ...FTL,
    );
    await userEvent.click(screen.getByRole('dialog'));
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.click(document.querySelector('.analytics-palette-backdrop')!);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe('CacheMetricsPanel empty table', () => {
  it('shows the no-queries row and an unmeasured rate when nothing was cached', () => {
    vi.spyOn(analyticsDataCache, 'metrics').mockReturnValue({
      perKey: new Map(),
      totals: {
        hits: 0,
        misses: 0,
        expiries: 0,
        sets: 0,
        evictions: 0,
        reads: 0,
        hitRate: null,
      },
    });

    const chipRef = React.createRef<HTMLButtonElement>();
    const popoverRef = React.createRef<HTMLDivElement>();
    renderWithFluentSync(
      <CacheMetricsPanel
        open
        onToggle={vi.fn()}
        onClear={vi.fn()}
        chipRef={chipRef}
        popoverRef={popoverRef}
      />,
      ...FTL,
    );

    expect(document.querySelector('.analytics-cache-empty')).toHaveTextContent(
      /No queries yet/,
    );
    expect(document.querySelector('.analytics-cache-chip-rate')).toHaveTextContent('–');
    expect(document.querySelectorAll('.analytics-cache-table tbody tr')).toHaveLength(1);
    vi.restoreAllMocks();
  });
});
