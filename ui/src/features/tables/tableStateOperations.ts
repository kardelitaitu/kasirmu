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

export function updateTablePosition(tables: Table[], tableId: string, posX: number, posY: number): Table[] {
  return tables.map((table) => (table.id === tableId ? { ...table, pos_x: posX, pos_y: posY } : table));
}

export function updateTableDimensions(tables: Table[], tableId: string, width: number, height: number): Table[] {
  return tables.map((table) => (table.id === tableId ? { ...table, width, height } : table));
}
