import { Localized, type ReactLocalization } from '@fluent/react';
import { Button } from '@/components/Button';
import type { Table } from '@/api/tables';

interface TableArrangeInspectorProps {
  table: Table;
  l10n: ReactLocalization;
  onShapeChange: (shape: 'circle' | 'square' | 'rectangle' | 'booth') => void;
  onSizeAdjust: (deltaW: number, deltaH: number) => void;
}

export function TableArrangeInspector({ table, l10n, onShapeChange, onSizeAdjust }: TableArrangeInspectorProps) {
  return <div className="tables-arrange-inspector" data-testid="tables-arrange-inspector">
    <div className="tables-arrange-inspector-lead"><span className="tables-arrange-inspector-title"><Localized id="tables-arrange-selected" vars={{ table: table.name }}><span>Editing: Table {table.name}</span></Localized></span></div>
    <div className="tables-arrange-inspector-group"><span className="tables-arrange-inspector-label"><Localized id="tables-arrange-shape"><span>Shape:</span></Localized></span>{(['circle', 'square', 'rectangle', 'booth'] as const).map((shape) => <Button key={shape} variant="ghost" size="sm" className={'tables-arrange-shape-btn ' + (table.shape === shape ? 'active' : '')} data-testid={'tables-arrange-shape-' + shape} onClick={() => onShapeChange(shape)}>{shape === 'circle' ? '⚪' : shape === 'square' ? '⬛' : shape === 'rectangle' ? '▬' : '🛋️'} <Localized id={'tables-shape-' + shape}><span>{shape}</span></Localized></Button>)}</div>
    <div className="tables-arrange-inspector-group"><span className="tables-arrange-inspector-label"><Localized id="tables-arrange-size"><span>Size:</span></Localized></span><Button variant="ghost" size="sm" className="tables-arrange-step-btn" data-testid="tables-arrange-width-dec" onClick={() => onSizeAdjust(-2, 0)} title={l10n.getString('tables-arrange-decrease-width')}><Localized id="tables-arrange-width-short"><span>W -</span></Localized></Button><span className="tables-arrange-dim">{table.width}%</span><Button variant="ghost" size="sm" className="tables-arrange-step-btn" data-testid="tables-arrange-width-inc" onClick={() => onSizeAdjust(2, 0)} title={l10n.getString('tables-arrange-increase-width')}><Localized id="tables-arrange-width-short"><span>W +</span></Localized></Button><Button variant="ghost" size="sm" className="tables-arrange-step-btn" data-testid="tables-arrange-height-dec" onClick={() => onSizeAdjust(0, -2)} title={l10n.getString('tables-arrange-decrease-height')}><Localized id="tables-arrange-height-short"><span>H -</span></Localized></Button><span className="tables-arrange-dim">{table.height}%</span><Button variant="ghost" size="sm" className="tables-arrange-step-btn" data-testid="tables-arrange-height-inc" onClick={() => onSizeAdjust(0, 2)} title={l10n.getString('tables-arrange-increase-height')}><Localized id="tables-arrange-height-short"><span>H +</span></Localized></Button></div>
  </div>;
}
