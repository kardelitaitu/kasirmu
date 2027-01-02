import type { Table } from '@/api/tables';

export function buildArrangeGeometryUpdate(
  table: Table,
  geometry: Pick<Table, 'shape' | 'width' | 'height'>,
): Table {
  return { ...table, ...geometry };
}
