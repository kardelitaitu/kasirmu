import type { Table } from '@/api/tables';

export function tablesWithSection(tables: Table[], section: string): Table[] {
  return tables.map((table) => ({ ...table, section }));
}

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

export function appendTableToCollections(
  tables: Table[],
  tablePool: Table[],
  created: Table,
): { tables: Table[]; tablePool: Table[] } {
  return {
    tables: appendTable(tables, created),
    tablePool: appendTable(tablePool, created),
  };
}

export function replaceTableInCollections(
  tables: Table[],
  tablePool: Table[],
  updated: Table,
): { tables: Table[]; tablePool: Table[] } {
  return {
    tables: replaceTableById(tables, updated),
    tablePool: replaceTableById(tablePool, updated),
  };
}

export function removeTableFromCollections(
  tables: Table[],
  tablePool: Table[],
  tableId: string,
): { tables: Table[]; tablePool: Table[] } {
  return {
    tables: removeTableById(tables, tableId),
    tablePool: removeTableById(tablePool, tableId),
  };
}

export function restoreTablePositionIfUnchanged(
  item: Table,
  current: Table,
  origin: { pos_x: number; pos_y: number },
): Table {
  return item.id === current.id &&
      item.pos_x === current.pos_x &&
      item.pos_y === current.pos_y &&
      item.shape === current.shape &&
      item.width === current.width &&
      item.height === current.height
    ? { ...item, pos_x: origin.pos_x, pos_y: origin.pos_y }
    : item;
}

export function restoreTableDimensionsIfUnchanged(
  item: Table,
  current: Table,
  origin: { width: number; height: number },
): Table {
  return item.id === current.id &&
      item.pos_x === current.pos_x &&
      item.pos_y === current.pos_y &&
      item.shape === current.shape &&
      item.width === current.width &&
      item.height === current.height
    ? { ...item, width: origin.width, height: origin.height }
    : item;
}

export function restoreTableGeometryInCollections(
  tables: Table[],
  tablePool: Table[],
  before: Table,
  optimistic: Table,
): { tables: Table[]; tablePool: Table[] } {
  const restore = (item: Table): Table => restoreTableGeometryIfUnchanged(item, before, optimistic);
  return { tables: tables.map(restore), tablePool: tablePool.map(restore) };
}

export function restoreTableGeometryIfUnchanged(item: Table, before: Table, optimistic: Table): Table {
  return item.id === optimistic.id &&
      item.shape === optimistic.shape &&
      item.width === optimistic.width &&
      item.height === optimistic.height
    ? { ...item, shape: before.shape, width: before.width, height: before.height }
    : item;
}
