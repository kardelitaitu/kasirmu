import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface TableScreenHeaderProps {
  onBack?: (() => void) | undefined;
  hideTitle?: boolean | undefined;
  showLegend: boolean;
  arrangeMode: boolean;
  backLabel: string;
  legendLabel: string;
  onToggleLegend: () => void;
  onToggleArrange: () => void;
  onAddTable: () => void;
}

export function TableScreenHeader({ onBack, hideTitle, showLegend, arrangeMode, backLabel, legendLabel, onToggleLegend, onToggleArrange, onAddTable }: TableScreenHeaderProps) {
  return (
    <div className="tables-header">
      <div className="tables-header-lead">
        {onBack && <button type="button" className="tables-back-btn" onClick={onBack} aria-label={backLabel} data-testid="tables-back-btn"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true"><line x1="19" y1="12" x2="5" y2="12" /><polyline points="12 19 5 12 12 5" /></svg></button>}
        {!hideTitle && <h1 className="tables-title"><Localized id="tables-title">Table Management</Localized></h1>}
      </div>
      <div className="tables-header-actions">
        <Button variant="ghost" size="sm" className={`tables-legend-toggle ${showLegend ? 'active' : ''}`} data-testid="tables-legend-toggle-btn" onClick={onToggleLegend}><span>{legendLabel}</span></Button>
        <Button variant={arrangeMode ? 'primary' : 'ghost'} size="sm" className={`tables-arrange-toggle ${arrangeMode ? 'active' : ''}`} data-testid="tables-arrange-mode-btn" onClick={onToggleArrange}><Localized id={arrangeMode ? 'tables-done-arranging' : 'tables-arrange-mode'}><span>{arrangeMode ? 'Done Arranging' : 'Arrange Tables'}</span></Localized></Button>
        <Button variant="primary" size="sm" data-testid="tables-add-table-btn" onClick={onAddTable}><Localized id="tables-add-table"><span>+ Add Table</span></Localized></Button>
      </div>
    </div>
  );
}
