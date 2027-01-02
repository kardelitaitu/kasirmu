import type { Table } from '@/api/tables';

export function findTableById(tables: Table[], id: string): Table | undefined {
  return tables.find((table) => table.id === id);
}
