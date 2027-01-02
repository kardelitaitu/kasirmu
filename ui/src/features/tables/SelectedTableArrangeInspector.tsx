import type { ReactLocalization } from '@fluent/react';
import type { Table } from '@/api/tables';
import { TableArrangeInspector } from './TableArrangeInspector';

interface SelectedTableArrangeInspectorProps {
  enabled: boolean;
  selectedTableId: string | null;
  tables: Table[];
  l10n: ReactLocalization;
  onShapeChange: (shape: 'circle' | 'square' | 'rectangle' | 'booth') => void;
  onSizeAdjust: (deltaWidth: number, deltaHeight: number) => void;
}

export function SelectedTableArrangeInspector({ enabled, selectedTableId, tables, l10n, onShapeChange, onSizeAdjust }: SelectedTableArrangeInspectorProps) {
  if (!enabled || selectedTableId === null) return null;
  const table = tables.find((candidate) => candidate.id === selectedTableId);
  if (!table) return null;
  return <TableArrangeInspector table={table} l10n={l10n} onShapeChange={onShapeChange} onSizeAdjust={onSizeAdjust} />;
}
