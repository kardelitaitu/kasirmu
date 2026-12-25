import { useEffect, useRef, useState, useMemo, useCallback } from 'react';
import AdminLockedFeature from '@/components/AdminLockedFeature';
import { useAdminGate } from '@/contexts/SubscriptionContext';
import { requiredLocalized } from '@/components';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { Localized, useLocalization } from '@fluent/react';
import {
  ScatterChart,
  Scatter,
  XAxis,
  YAxis,
  Tooltip,
  ResponsiveContainer,
  ReferenceLine,
  ReferenceArea,
  CartesianGrid,
  Legend,
} from 'recharts';
import {
  getMenuEngineering,
  type MenuEngineeringRow,
  type MenuEngineeringResult,
  type MenuQuadrant,
} from '@/api/reports';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { isoDaysAgo, isoToday } from '@/features/analytics/analytics-data';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { Spinner } from '@/components/Spinner';
import { minorUnitExponent } from '@/types/domain';
import { l10nErrorMessage } from '@/utils/app-error';
import { buildCsv, downloadCsv } from './csv';
import {
  annotateRows,
  classifyQuadrant,
  groupMenuRows,
  type MenuPublishedMedians,
} from './menuEngineeringGroups';
import './MenuEngineeringScreen.css';

const QUADRANT_META: Record<
  MenuQuadrant,
  { label: string; color: string; bgColor: string; icon: string }
> = {
  Star: {
    label: 'Star',
    color: '#10b981',
    bgColor: 'rgba(16, 185, 129, 0.12)',
    icon: '★',
  },
  Plowhorse: {
    label: 'Plowhorse',
    color: '#f59e0b',
    bgColor: 'rgba(245, 158, 11, 0.12)',
    icon: '▲',
  },
  Puzzle: {
    label: 'Puzzle',
    color: '#3b82f6',
    bgColor: 'rgba(59, 130, 246, 0.12)',
    icon: '◆',
  },
  Dog: {
    label: 'Dog',
    color: '#ef4444',
    bgColor: 'rgba(239, 68, 68, 0.12)',
    icon: '▼',
  },
};

// classifyQuadrant / medianThreshold live in menuEngineeringGroups: the same
// arithmetic the reporting crate documents, applied once per currency (see that
// module for MENU-ENGINEERING-QUADRANTS-MIX-CURRENCIES-01).

function fmtCurrency(minor: number, currency: string): string {
  // Exponent-driven via the shared minorUnitExponent map (IDR/JPY = 0,
  // KWD = 3, USD/EUR = 2) — mirrors Currency::minor_unit_exponent.
  const exp = minorUnitExponent(currency);
  return new Intl.NumberFormat('en', {
    style: 'currency',
    currency,
    minimumFractionDigits: exp,
    maximumFractionDigits: exp,
  }).format(minor / 10 ** exp);
}

function fmtCompact(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return n.toLocaleString();
}

// today()/monthAgo() replaced by isoToday()/isoDaysAgo() from
// features/analytics/analytics-data (R36-06): the old pair anchored the default
// window to UTC, which is host-independent but blind to the store's zone.

/** Custom scatter dot shape — colored circle with outline. */
function ScatterDot(props: Record<string, unknown>) {
  const { cx, cy, fill } = props as { cx: number; cy: number; fill: string };
  if (cx == null || cy == null) return null;
  return (
    <circle
      cx={cx}
      cy={cy}
      r={6}
      fill={fill}
      stroke="rgba(255,255,255,0.8)"
      strokeWidth={1.5}
      className="menu-eng-scatter-dot"
    />
  );
}

/** Menu engineering report — scatter chart of menu items by popularity and profitability with quadrant classification (Star, Plowhorse, Puzzle, Dog). */
/** §B administrative gate — Reports lock while the subscription is not `active`. */
export default function MenuEngineeringScreen() {
  const { locked } = useAdminGate();
  if (locked) return <AdminLockedFeature />;
  return <MenuEngineeringScreenContent />;
}

function MenuEngineeringScreenContent() {
  const { l10n } = useLocalization();
  // C22: no workspace-default currency is read here any more. Every amount on
  // this screen comes from a row that carries its own code, so pulling a
  // default would only reintroduce the mislabelling this fix removes.
  // R36-07: read the token through the useWorkspace() hook rather than the
// raw context object. The global test harness mocks the hook, not the
// context, so the direct form silently yielded an empty token and skipped
// every token-gated effect. AppProviders wraps the routed tree in the
// provider, so the hook's throw-outside-provider path is unreachable here.
const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  // REP-03/R36-06: anchor the default window to the PRIMARY STORE's calendar
  // day; FALLBACK_STORE_TZ (UTC) until the profile loads or if the fetch fails.
  // The read itself is shared: this file used to keep its own copy of the
  // fetch, and seven call sites had one each.
  const storeTz = useStoreTimezone();
  const rangeTouched = useRef(false);
  const [startDate, setStartDate] = useState(isoDaysAgo(30));
  const [endDate, setEndDate] = useState(isoToday());
  useEffect(() => {
    if (!storeTz || rangeTouched.current) return;
    setStartDate(isoDaysAgo(30, storeTz));
    setEndDate(isoToday(storeTz));
  }, [storeTz]);
  const [result, setResult] = useState<MenuEngineeringResult | null>(null);
  const [hoveredRow, setHoveredRow] = useState<string | null>(null);

  // A GENERATION GUARD, like SalesReportScreen's. The date re-seed effect above flips the
  // window from local `isoDaysAgo(30)` to `isoDaysAgo(30, storeTz)` as soon as the store
  // timezone resolves, so on mount TWO fetches are in flight with DIFFERENT windows — and
  // without a guard the LAST one to resolve wins, which may be the stale local-time one.
  // The table would then show a window the date picker does not name.
  const fetchSeqRef = useRef(0);

  const fetchData = useCallback(() => {
    const seq = ++fetchSeqRef.current;
    setLoading(true);
    setError(null);

    getMenuEngineering(startDate, endDate, sessionToken)
      .then((res) => {
        if (seq !== fetchSeqRef.current) return;
        setResult(res);
      })
      .catch((e) => {
        if (seq !== fetchSeqRef.current) return;
        // Was `e.message ?? String(e)`: raw backend text rendered verbatim. See
        // app-error.ts -- a screen must never render err.message directly.
        setError(l10nErrorMessage(e, l10n, 'menu-engineering-error-load'));
      })
      .finally(() => {
        if (seq === fetchSeqRef.current) setLoading(false);
      });
  }, [startDate, endDate, sessionToken, l10n]);

  useEffect(() => {
    fetchData();
  }, [fetchData]);

  // The report's published medians are ONE number each, so they only mean anything
  // inside a single currency; annotateRows keeps them for a one-currency report and
  // computes per-currency thresholds the moment a second code appears.
  const published = useMemo<MenuPublishedMedians | undefined>(
    () => (result ? { medianVolume: result.median_volume, medianMargin: result.median_margin } : undefined),
    [result],
  );

  // Annotate rows with quadrant classification and metadata.
  const rowsWithMeta = useMemo(() => {
    if (!result) return [];
    return annotateRows(result.rows, published).map((row) => ({
      ...row,
      quadrantMeta: QUADRANT_META[row.quadrant],
    }));
  }, [result, published]);

  // One scatter per currency: a minor-unit margin axis is only meaningful inside a
  // single code (a USD row's 500 beside a rupiah row's 5,000,000 flattens one of
  // them onto the axis), and each group carries its OWN median reference lines.
  const scatterGroups = useMemo(() => {
    const groups = groupMenuRows(result?.rows ?? [], published);
    return groups.map((group) => {
      const buckets: Record<MenuQuadrant, MenuEngineeringRow[]> = {
        Star: [],
        Plowhorse: [],
        Puzzle: [],
        Dog: [],
      };
      for (const row of group.rows) {
        const q = classifyQuadrant(
          row.total_volume,
          row.total_margin_minor,
          group.medianVolume,
          group.medianMargin,
        );
        buckets[q].push(row);
      }
      const maxVolume =
        Math.max(...group.rows.map((r) => r.total_volume), group.medianVolume) * 1.15;
      const maxMargin =
        Math.max(...group.rows.map((r) => r.total_margin_minor), group.medianMargin) * 1.15;
      return { ...group, scatterData: buckets, maxVolume, maxMargin };
    });
  }, [result, published]);

  // Count of each quadrant.
  const quadrantCounts = useMemo(() => {
    const counts: Record<string, number> = {
      Star: 0,
      Plowhorse: 0,
      Puzzle: 0,
      Dog: 0,
    };
    for (const q of rowsWithMeta.map((r) => r.quadrant)) {
      counts[q] = (counts[q] ?? 0) + 1;
    }
    return counts;
  }, [rowsWithMeta]);

  // ── Custom tooltip for the scatter chart ──
  const renderScatterTooltip = useCallback(
    ({
      active,
      payload,
    }: {
      active?: boolean;
      payload?: ReadonlyArray<{ payload?: MenuEngineeringRow }>;
    }) => {
      if (!active || !payload || payload.length === 0) return null;
      const entry = payload[0];
      if (!entry?.payload) return null;
      const row = entry.payload;

      return (
        <div className="menu-eng-tooltip">
          <strong className="menu-eng-tooltip-name">{row.name}</strong>
          <div className="menu-eng-tooltip-grid">
            <span>{requiredLocalized(l10n, 'menu-eng-tooltip-volume')}:</span>
            <span>{row.total_volume}</span>
            {/* C22: the row's OWN currency. Using the workspace default here
                printed USD amounts as Rp, which is a misstatement rather than
                a rounding artefact. */}
            <span>{requiredLocalized(l10n, 'menu-eng-tooltip-revenue')}:</span>
            <span>{fmtCurrency(row.total_revenue_minor, row.currency)}</span>
            <span>{requiredLocalized(l10n, 'menu-eng-tooltip-margin')}:</span>
            <span>{fmtCurrency(row.total_margin_minor, row.currency)}</span>
            <span>{requiredLocalized(l10n, 'menu-eng-tooltip-price')}:</span>
            <span>{fmtCurrency(row.unit_price_minor, row.currency)}</span>
            <span>{requiredLocalized(l10n, 'menu-eng-tooltip-cost')}:</span>
            <span>{fmtCurrency(row.unit_cost_minor, row.currency)}</span>
            <span>{requiredLocalized(l10n, 'menu-eng-tooltip-food-cost')}:</span>
            <span>{row.unit_price_minor > 0 ? `${((row.unit_cost_minor / row.unit_price_minor) * 100).toFixed(1)}%` : '—'}</span>
          </div>
        </div>
      );
    },
    [l10n],
  );

  // ── CSV Export ──────────────────────────────────────────────────────
  const exportCsv = () => {
    if (!result) return;
    // C22: 'Currency' is a column, and each amount is formatted with the
    // row's own code, so a mixed-currency export cannot be read as one total.
    // 'Quadrant' follows the same rule: each row is classified inside its own
    // currency group (menuEngineeringGroups), so the column agrees with the badge
    // the table prints rather than with the report's single mixed-currency median.
    const headers = [
      'Name', 'SKU', 'Currency', 'Qty', 'Revenue', 'Margin', 'Margin/Unit',
      'Food Cost %', 'Unit Price', 'Unit Cost', 'Quadrant', 'Recommendation',
    ];
    const rows = rowsWithMeta.map((r) => [
      r.name,
      r.sku,
      r.currency,
      String(r.total_volume),
      fmtCurrency(r.total_revenue_minor, r.currency),
      fmtCurrency(r.total_margin_minor, r.currency),
      fmtCurrency(r.margin_per_unit, r.currency),
      r.unit_price_minor > 0 ? `${((r.unit_cost_minor / r.unit_price_minor) * 100).toFixed(1)}%` : '—',
      fmtCurrency(r.unit_price_minor, r.currency),
      fmtCurrency(r.unit_cost_minor, r.currency),
      r.quadrant,
      recommendation(r.quadrant),
    ]);
    const csv = buildCsv(headers, rows);
    downloadCsv(csv, `menu-engineering-${startDate}-${endDate}.csv`);
  };

  function recKey(q: MenuQuadrant): string {
    switch (q) {
      case 'Star': return 'menu-eng-rec-star';
      case 'Plowhorse': return 'menu-eng-rec-plowhorse';
      case 'Puzzle': return 'menu-eng-rec-puzzle';
      case 'Dog': return 'menu-eng-rec-dog';
    }
  }

  function recommendation(q: MenuQuadrant): string {
    return l10n.getString(recKey(q)) || QUADRANT_META[q].label;
  }

  if (loading) {
    return (
      <div className="menu-eng" role="region" aria-label={requiredLocalized(l10n, 'menu-eng-region-aria')}>
        <Spinner aria-label={requiredLocalized(l10n, 'menu-eng-loading-aria')} />
      </div>
    );
  }

  // C22: rows are grouped per (product, currency), so money must be summed
  // PER CURRENCY. A single reduce over all rows adds USD cents to IDR rupiah,
  // and the result is not an amount in either -- which is what this card used
  // to print. The map keeps one bucket per code and renders one KPI per
  // bucket, so a single-currency store sees exactly what it saw before.
  const totalsByCurrency = (() => {
    const buckets = new Map<string, { revenue: number; margin: number }>();
    for (const r of result?.rows ?? []) {
      const b = buckets.get(r.currency) ?? { revenue: 0, margin: 0 };
      b.revenue += r.total_revenue_minor;
      b.margin += r.total_margin_minor;
      buckets.set(r.currency, b);
    }
    // Stable order so the cards do not reshuffle between renders.
    return [...buckets.entries()].sort(([a], [b]) => a.localeCompare(b));
  })();
  const totalProducts = result?.rows.length ?? 0;

  return (
    <div className="menu-eng" role="region" aria-label={requiredLocalized(l10n, 'menu-eng-region-aria')}>
      {/* ── Header ────────────────────────────────────── */}
      <div className="menu-eng-header">
        <Localized id="menu-eng-title">
          <h1 className="menu-eng-title">Menu Engineering</h1>
        </Localized>

        <div className="menu-eng-controls">
          <label htmlFor="me-start-date" className="menu-eng-label">
            <Localized id="sales-report-start-date">Start</Localized>
          </label>
          <input
            id="me-start-date"
            type="date"
            value={startDate}
            onChange={(e) => { rangeTouched.current = true; setStartDate(e.target.value); }}
            className="menu-eng-input"
            aria-label={requiredLocalized(l10n, 'menu-eng-start-date-aria')}
          />

          <label htmlFor="me-end-date" className="menu-eng-label">
            <Localized id="sales-report-end-date">End</Localized>
          </label>
          <input
            id="me-end-date"
            type="date"
            value={endDate}
            onChange={(e) => { rangeTouched.current = true; setEndDate(e.target.value); }}
            className="menu-eng-input"
            aria-label={requiredLocalized(l10n, 'menu-eng-end-date-aria')}
          />

          <Button
            variant="secondary"
            onClick={exportCsv}
            disabled={!result || rowsWithMeta.length === 0}
            aria-label={requiredLocalized(l10n, 'menu-eng-export-csv-aria')}
          >
            <Localized id="inv-report-export-csv">Export CSV</Localized>
          </Button>
        </div>
      </div>

      {error && (
        <p className="menu-eng-error">
          <Localized id="error-occurred">
            <span>An error occurred</span>
          </Localized>
          : {error}
        </p>
      )}

      {/* ── Summary KPI cards ─────────────────────────── */}
      <div className="menu-eng-kpis">
        <Card shadow="sm" className="menu-eng-kpi">
          <span className="menu-eng-kpi-label">
            <Localized id="menu-eng-products">Products</Localized>
          </span>
          <span className="menu-eng-kpi-value">{totalProducts}</span>
        </Card>
        {totalsByCurrency.map(([code, t]) => (
          <Card key={code} shadow="sm" className="menu-eng-kpi">
            <span className="menu-eng-kpi-label">
              <Localized id="menu-eng-total-revenue">Total Revenue</Localized>
              {totalsByCurrency.length > 1 ? ` ${code}` : null}
            </span>
            <span className="menu-eng-kpi-value">{fmtCurrency(t.revenue, code)}</span>
          </Card>
        ))}
        {totalsByCurrency.map(([code, t]) => (
          <Card key={`margin-${code}`} shadow="sm" className="menu-eng-kpi">
            <span className="menu-eng-kpi-label">
              <Localized id="menu-eng-total-margin">Total Margin</Localized>
              {totalsByCurrency.length > 1 ? ` ${code}` : null}
            </span>
            <span className="menu-eng-kpi-value">{fmtCurrency(t.margin, code)}</span>
          </Card>
        ))}
        {totalsByCurrency.map(([code, t]) => (
          <Card key={`rate-${code}`} shadow="sm" className="menu-eng-kpi">
            <span className="menu-eng-kpi-label">
              <Localized id="menu-eng-margin-rate">Margin Rate</Localized>
              {totalsByCurrency.length > 1 ? ` ${code}` : null}
            </span>
            <span className="menu-eng-kpi-value">
              {t.revenue > 0
                ? `${((t.margin / t.revenue) * 100).toFixed(1)}%`
                : '—'}
            </span>
          </Card>
        ))}
      </div>

      {/* ── Quadrant Summary Cards ──────────────────── */}
      <div className="menu-eng-quadrant-cards">
        {(['Star', 'Plowhorse', 'Puzzle', 'Dog'] as MenuQuadrant[]).map((q) => {
          const meta = QUADRANT_META[q];
          const count = quadrantCounts[q] ?? 0;
          return (
            <div
              key={q}
              className="menu-eng-quadrant-card"
              style={{
                borderLeftColor: meta.color,
                background: meta.bgColor,
              }}
            >
              <span className="menu-eng-quadrant-icon" style={{ color: meta.color }}>
                {meta.icon}
              </span>
              <div className="menu-eng-quadrant-info">
                <span className="menu-eng-quadrant-label">
                  <Localized id={`menu-eng-${q.toLowerCase()}`}>{meta.label}</Localized>
                </span>
                <span className="menu-eng-quadrant-count">{count}</span>
              </div>
              <span className="menu-eng-quadrant-recs">{recommendation(q)}</span>
            </div>
          );
        })}
      </div>

      {/* ── Scatter Plot ──────────────────────────────── */}
      <Card shadow="sm" className="menu-eng-chart-card">
        <Localized id="menu-eng-scatter-title">
          <h2 className="menu-eng-section-title">Volume vs. Margin Matrix</h2>
        </Localized>
        {scatterGroups.map((group) => (
          <div
            key={group.code}
            className="menu-eng-scatter-group"
            data-testid={'menu-eng-chart-' + group.code}
          >
            {scatterGroups.length > 1 && (
              <span className="menu-eng-scatter-currency">{group.code}</span>
            )}
            <ResponsiveContainer width="100%" height={400}>
              <ScatterChart
                margin={{ top: 20, right: 20, bottom: 20, left: 60 }}
              >
                <CartesianGrid strokeDasharray="3 3" opacity={0.3} />

                {/* Quadrant background areas, bounded by THIS currency's medians. */}
                <ReferenceArea
                  x1={group.medianVolume}
                  x2={group.maxVolume}
                  y1={group.medianMargin}
                  y2={group.maxMargin}
                  fill={QUADRANT_META.Star.color}
                  fillOpacity={0.04}
                />
                <ReferenceArea
                  x1={0}
                  x2={group.medianVolume}
                  y1={group.medianMargin}
                  y2={group.maxMargin}
                  fill={QUADRANT_META.Puzzle.color}
                  fillOpacity={0.04}
                />
                <ReferenceArea
                  x1={group.medianVolume}
                  x2={group.maxVolume}
                  y1={0}
                  y2={group.medianMargin}
                  fill={QUADRANT_META.Plowhorse.color}
                  fillOpacity={0.04}
                />
                <ReferenceArea
                  x1={0}
                  x2={group.medianVolume}
                  y1={0}
                  y2={group.medianMargin}
                  fill={QUADRANT_META.Dog.color}
                  fillOpacity={0.04}
                />

                {/* Median reference lines for this currency. */}
                <ReferenceLine
                  x={group.medianVolume}
                  stroke="#94a3b8"
                  strokeDasharray="6 3"
                  strokeWidth={1.5}
                  label={
                    <Localized id="menu-eng-median-volume">
                      <text fill="#94a3b8" fontSize={11}>
                        Median Volume
                      </text>
                    </Localized>
                  }
                />
                <ReferenceLine
                  y={group.medianMargin}
                  stroke="#94a3b8"
                  strokeDasharray="6 3"
                  strokeWidth={1.5}
                  label={
                    <Localized id="menu-eng-median-margin">
                      <text fill="#94a3b8" fontSize={11}>
                        Median Margin
                      </text>
                    </Localized>
                  }
                />

                <XAxis
                  dataKey="total_volume"
                  type="number"
                  tick={{ fontSize: 11 }}
                  label={{
                    value: requiredLocalized(l10n, 'menu-eng-axis-volume'),
                    position: 'bottom',
                    offset: -5,
                    style: { fontSize: 12, fill: '#64748b' },
                  }}
                />
                <YAxis
                  type="number"
                  tick={{ fontSize: 11 }}
                  // Minor units of THIS group's currency; the group label above
                  // says which one, so the axis can stay compact.
                  tickFormatter={(v: number) => fmtCompact(v)}
                  label={{
                    value: requiredLocalized(l10n, 'menu-eng-axis-margin'),
                    angle: -90,
                    position: 'insideLeft',
                    offset: -45,
                    style: { fontSize: 12, fill: '#64748b' },
                  }}
                />
                <Tooltip content={renderScatterTooltip} cursor={{ strokeDasharray: '3 3' }} />
                <Legend
                  formatter={(value: string) => (
                    <span style={{ color: QUADRANT_META[value as MenuQuadrant]?.color }}>
                      {value}
                    </span>
                  )}
                />

                {(Object.keys(group.scatterData) as MenuQuadrant[]).map((q) => {
                  const data =
                    group.scatterData[q]?.map((row) => ({
                      ...row,
                      x: row.total_volume,
                      y: row.total_margin_minor,
                    })) ?? [];
                  if (data.length === 0) return null;

                  return (
                    <Scatter
                      key={q}
                      name={q}
                      data={data}
                      fill={QUADRANT_META[q].color}
                      shape={<ScatterDot />}
                    />
                  );
                })}
              </ScatterChart>
            </ResponsiveContainer>
          </div>
        ))}

        <div className="menu-eng-chart-legend">
          <span style={{ color: QUADRANT_META.Star.color }}>
            {requiredLocalized(l10n, 'menu-eng-legend-star')}
          </span>
          <span style={{ color: QUADRANT_META.Plowhorse.color }}>
            {requiredLocalized(l10n, 'menu-eng-legend-plowhorse')}
          </span>
          <span style={{ color: QUADRANT_META.Puzzle.color }}>
            {requiredLocalized(l10n, 'menu-eng-legend-puzzle')}
          </span>
          <span style={{ color: QUADRANT_META.Dog.color }}>
            {requiredLocalized(l10n, 'menu-eng-legend-dog')}
          </span>
        </div>
      </Card>

      {/* ── Data table ────────────────────────────────── */}
      <Card shadow="sm" className="menu-eng-chart-card">
        <Localized id="menu-eng-table-title">
          <h2 className="menu-eng-section-title">Product Breakdown</h2>
        </Localized>

        {rowsWithMeta.length === 0 ? (
          <p className="menu-eng-no-data">
            <Localized id="no-results">
              <span>No results</span>
            </Localized>
          </p>
        ) : (
          <div className="menu-eng-table" role="table" aria-label={requiredLocalized(l10n, 'menu-eng-table-aria')}>
            <div className="menu-eng-table-header" role="row">
              <span role="columnheader">#</span>
              <span role="columnheader">
                <Localized id="top-products-name">Name</Localized>
              </span>
              <span role="columnheader">
                <Localized id="menu-eng-sku-header">SKU</Localized>
              </span>
              <span role="columnheader">
                <Localized id="top-products-quantity">Qty</Localized>
              </span>
              <span role="columnheader">
                <Localized id="top-products-revenue">Revenue</Localized>
              </span>
              <span role="columnheader">
                <Localized id="menu-eng-margin-header">Margin</Localized>
              </span>
              <span role="columnheader">
                <Localized id="menu-eng-margin-unit-header">Margin/Unit</Localized>
              </span>
              <span role="columnheader">
                <Localized id="menu-eng-food-cost-header">Food Cost %</Localized>
              </span>
              <span role="columnheader">
                <Localized id="menu-eng-quadrant">Quadrant</Localized>
              </span>
              <span role="columnheader">
                <Localized id="menu-eng-recommendation">Recommendation</Localized>
              </span>
            </div>

            {rowsWithMeta.map((row, i) => (
              <div
                key={row.product_id}
                className={`menu-eng-table-row ${hoveredRow === row.product_id ? 'is-hovered' : ''}`}
                role="row"
                onMouseEnter={() => setHoveredRow(row.product_id)}
                onMouseLeave={() => setHoveredRow(null)}
                tabIndex={0}
                aria-label={`${row.name}: ${l10n.getString(`menu-eng-${row.quadrant.toLowerCase()}`)}`}
              >
                <span role="cell">{i + 1}</span>
                <span role="cell" className="menu-eng-table-name">
                  {row.name}
                </span>
                <span role="cell" className="menu-eng-table-sku">
                  {row.sku}
                </span>
                <span role="cell">{row.total_volume}</span>
                <span role="cell" className="menu-eng-table-mono">
                  {fmtCurrency(row.total_revenue_minor, row.currency)}
                </span>
                <span role="cell" className="menu-eng-table-mono">
                  {fmtCurrency(row.total_margin_minor, row.currency)}
                </span>
                <span role="cell" className="menu-eng-table-mono">
                  {fmtCurrency(row.margin_per_unit, row.currency)}
                </span>
                <span role="cell" className="menu-eng-table-mono">
                  {row.unit_price_minor > 0
                    ? `${((row.unit_cost_minor / row.unit_price_minor) * 100).toFixed(1)}%`
                    : '—'}
                </span>
                <span role="cell">
                  <span
                    className="menu-eng-badge"
                    style={{
                      background: row.quadrantMeta.bgColor,
                      color: row.quadrantMeta.color,
                      border: `1px solid ${row.quadrantMeta.color}`,
                    }}
                  >
                    {row.quadrantMeta.icon} {l10n.getString(`menu-eng-${row.quadrant.toLowerCase()}`)}
                  </span>
                </span>
                <span role="cell" className="menu-eng-table-recs">
                  {recommendation(row.quadrant)}
                </span>
              </div>
            ))}
          </div>
        )}
      </Card>
    </div>
  );
}
