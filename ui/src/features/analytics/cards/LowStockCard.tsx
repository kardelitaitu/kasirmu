//! Low-stock alert list. Extracted verbatim from
//! `AnalyticsCardContent.tsx` (agents-2 Phase 2.2). Prop exception: takes
//! only `{ q, title, expanded }` — no compare — because the alert list is
//! a live snapshot; a period baseline would diff it against itself.

import { useLocalization } from '@fluent/react';
import { type AnalyticsQuery, type LowStockAlert } from '../analytics-data';
import { exportLowStockCsv } from '../utils/analyticsCardCsv';
import { CRITICAL_STOCK_LEVEL } from './shared/constants';
import { CardEmpty, CardError, CardLoading } from './shared/CardStates';
import { ExportCsvButton } from './shared/ExportCsvButton';
import { Kpi } from './shared/Kpi';
import { Visual } from './shared/Visual';
import { useCardData } from './shared/useCardData';
import { useMoney } from './shared/useMoney';

export function LowStockCard({ q, title, expanded }: { q: AnalyticsQuery; title: string; expanded?: boolean | undefined }) {
  const { l10n } = useLocalization();
  // `fmtIn` — each alert carries its product's own currency, so a restock
  // figure must be priced in that code; the workspace `fmt` summed minor units
  // across denominations and then labelled the total with one of them.
  const { fmt, fmtIn } = useMoney();
  // Low-stock alerts are a live inventory snapshot with no time-bounded
  // history, so a period-over-period baseline would diff the snapshot
  // against itself (a spurious 0.0% chip). Load through the plain
  // single-window hook and never render a compare delta.
  const { data: alerts, error } = useCardData<LowStockAlert[]>('low-stock', q);
  if (error) return <CardError error={error} />;
  if (!alerts) return <CardLoading />;
  if (alerts.length === 0) return <CardEmpty message={l10n.getString('analytics-empty-low-stock')} />;
  // A partial payload (an alert without a threshold or currency) must not
  // blank the card, so unreadable figures count as zero and an absent code
  // falls back to the workspace currency rather than throwing out of Intl.
  const reorderOf = (a: LowStockAlert) => {
    const threshold = Number.isFinite(a.threshold) ? a.threshold : 0;
    const stock = Number.isFinite(a.current_qty) ? a.current_qty : 0;
    return Math.max(0, threshold - stock);
  };
  const rows = alerts.map((a) => ({
    name: a.name,
    stock: a.current_qty,
    reorder: reorderOf(a),
  }));
  // One restock figure per currency, joined for display. Summing the products'
  // minor units across codes produced a number that exists in no denomination
  // (and a USD store read its restock cost in rupiah).
  const restockByCurrency = (() => {
    const byCurrency = new Map<string, number>();
    for (const a of alerts) {
      const cost = Number.isFinite(a.cost_minor) ? a.cost_minor : 0;
      const code = a.currency ?? '';
      byCurrency.set(code, (byCurrency.get(code) ?? 0) + reorderOf(a) * cost);
    }
    return Array.from(byCurrency.entries())
      .sort(([left], [right]) => left.localeCompare(right))
      .map(([code, minor]) => (code ? fmtIn(minor, code) : fmt(minor)));
  })();
  const criticalCount = rows.filter((r) => r.stock <= CRITICAL_STOCK_LEVEL).length;
  // Collapsed cards cap the alert list; expanding reveals every alert.
  const shown = expanded ? rows : rows.slice(0, 5);
  return (
    <Visual>
      <div className="analytics-kpi-tiles">
        <Kpi value={restockByCurrency.join(' · ')} label={l10n.getString('analytics-card-low-stock-restock')} tone="bad" />
        <Kpi value={String(rows.length)} label={l10n.getString('analytics-card-low-stock-items')} />
        <Kpi value={String(criticalCount)} label={l10n.getString('analytics-card-low-stock-critical')} tone="bad" />
      </div>
      <div className="analytics-kpi-actions analytics-card-insight">
        <ExportCsvButton ariaLabel={l10n.getString('analytics-export-low-stock-aria')} onClick={() => exportLowStockCsv(alerts, q.from, q.to, fmtIn, (id) => l10n.getString(id))} />
      </div>
      <ul className="analytics-alert-list" aria-label={title}>
        {shown.map((r, i) => {
          const critical = r.stock <= CRITICAL_STOCK_LEVEL;
          return (
            <li key={`${r.name}-${i}`} className="analytics-alert-row">
              <span className={`analytics-alert-dot${critical ? ' analytics-alert-dot--critical' : ' analytics-alert-dot--warn'}`} />
              <span className="analytics-alert-name">{r.name}</span>
              <span className="analytics-alert-count">{r.stock} {l10n.getString('analytics-card-low-stock-left')}</span>
              <span className="analytics-alert-reorder">{l10n.getString('analytics-card-low-stock-order', { n: r.reorder })}</span>
            </li>
          );
        })}
      </ul>
    </Visual>
  );
}
