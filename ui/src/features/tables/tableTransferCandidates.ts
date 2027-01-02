import type { Table } from '@/api/tables';

export function availableMoveDestinations(tables: Table[], sourceId: string): Table[] {
  return tables.filter((table) => table.id !== sourceId && table.status === 'available');
}

export function mergeDestinations(
  tables: Table[],
  sourceId: string,
  hasBill: (tableName: string) => boolean,
): Table[] {
  return tables.filter((table) => table.id !== sourceId && hasBill(table.name));
}
