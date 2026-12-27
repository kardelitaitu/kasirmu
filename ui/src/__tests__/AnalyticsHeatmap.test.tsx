import { describe, expect, it } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import analyticsFtl from '@/locales/analytics.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import { AnalyticsHeatmap } from '@/features/analytics/AnalyticsHeatmap';

//! Every heatmap case in the analytics suite renders a successful, populated
//! grid. The three terminal states — loading, failed read, empty range — and the
//! defensive weekday strip were never rendered, so the card's answers to "still
//! loading", "the read failed" and "no sales in this range" were unpinned. An
//! empty heatmap that draws a grid of zero cells reads as "you sold nothing every
//! day"; the empty state exists to say so once instead.

type HeatmapProps = React.ComponentProps<typeof AnalyticsHeatmap>;

function renderHeatmap(overrides: Partial<HeatmapProps> = {}) {
  const props = {
    granularity: 'daily' as const,
    range: { from: '2026-07-01', to: '2026-07-07' },
    cells: new Map(),
    peakKey: null,
    columns: [],
    multiYear: false,
    empty: false,
    status: 'success' as const,
    error: null,
    data: null,
    fmtIn: (minor: number, currency: string) => currency + ' ' + minor,
    ...overrides,
  };
  renderWithFluentSync(<AnalyticsHeatmap {...(props as HeatmapProps)} />, analyticsFtl, sharedFtl);
  return props;
}

describe('AnalyticsHeatmap — the states the grid does not draw', () => {
  it('draws a skeleton, not a zero grid, while the read is in flight', () => {
    renderHeatmap({ status: 'loading' });
    expect(document.querySelectorAll('.skeleton-heat-block')).toHaveLength(28);
    expect(document.querySelector('.analytics-heatmap')).toBeNull();
  });

  it('reports a failed read as an alert with the localized line', () => {
    renderHeatmap({ status: 'error', error: new Error('boom') });
    const alert = screen.getByRole('alert');
    expect(alert.textContent).toContain("Couldn't load this chart. Check your connection and refresh.");
  });

  it('says the range has no sales instead of drawing a flat grid', () => {
    renderHeatmap({ empty: true });
    expect(screen.getByRole('status').textContent).toBe('No sales recorded in this range.');
  });

  it('falls back to the weekday strip for a daily bucket', () => {
    // The yearly/monthly/weekly branches each own a grid shape; a daily bucket
    // has no calendar to lay out, so the card must still draw its seven weekday
    // cells rather than render nothing.
    renderHeatmap({ granularity: 'daily' });
    const grid = document.querySelector('.analytics-heatmap');
    expect(grid).not.toBeNull();
    expect(grid!.querySelectorAll('.analytics-heat-cell')).toHaveLength(7);
    expect(grid!.querySelectorAll('.analytics-heat-label')).toHaveLength(7);
  });
});
