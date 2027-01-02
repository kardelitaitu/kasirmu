import { Localized } from '@fluent/react';

export function TableStatusLegend({ statusLabel }: { statusLabel: (status: string) => string }) {
  return (
    <div className="tables-legend" aria-hidden="true" data-testid="tables-legend-bar">
      <div className="tables-legend-item"><span className="tables-legend-dot tables-legend-dot--available" /><span className="tables-legend-text">{statusLabel('available')}</span></div>
      <div className="tables-legend-item"><span className="tables-legend-dot tables-legend-dot--occupied" /><span className="tables-legend-text">{statusLabel('occupied')}</span></div>
      <div className="tables-legend-item"><span className="tables-legend-dot tables-legend-dot--has-bill" /><span className="tables-legend-text"><Localized id="tables-active-tab-short">Open Tab</Localized></span></div>
      <div className="tables-legend-item"><span className="tables-legend-dot tables-legend-dot--reserved" /><span className="tables-legend-text">{statusLabel('reserved')}</span></div>
      <div className="tables-legend-item"><span className="tables-legend-dot tables-legend-dot--cleaning" /><span className="tables-legend-text">{statusLabel('cleaning')}</span></div>
    </div>
  );
}
