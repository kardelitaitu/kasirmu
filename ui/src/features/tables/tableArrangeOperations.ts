import type { Table } from '@/api/tables';
import { replaceTableInCollections } from './tableStateOperations';

export function buildArrangeGeometryUpdate(
  table: Table,
  geometry: Pick<Table, 'shape' | 'width' | 'height'>,
): Table {
  return { ...table, ...geometry };
}

export function buildArrangeCollectionsUpdate(
  tables: Table[],
  tablePool: Table[],
  updated: Table,
): { tables: Table[]; tablePool: Table[] } {
  return replaceTableInCollections(tables, tablePool, updated);
}
