import type { Table } from '@/api/tables';

export function activeTables(tablePool: Table[], tables: Table[]): Table[] {
  return tablePool.length > 0 ? tablePool : tables;
}
