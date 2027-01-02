import type { Table } from '@/api/tables';

export function appendTable(tables: Table[], created: Table): Table[] {
  return [...tables, created];
}

export function replaceTableById(tables: Table[], updated: Table): Table[] {
  return tables.map((table) => (table.id === updated.id ? updated : table));
}

export function removeTableById(tables: Table[], tableId: string): Table[] {
  return tables.filter((table) => table.id !== tableId);
}
