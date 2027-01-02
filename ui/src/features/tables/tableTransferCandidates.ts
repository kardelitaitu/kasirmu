import type { Table } from '@/api/tables';

export function availableTableCandidates(tables: Table[], sourceId: string): Table[] {
  return tables.filter((table) => table.id !== sourceId && table.status === 'available');
}

export function mergeTableCandidates(tables: Table[], sourceId: string, hasBill: (name: string) => boolean): Table[] {
  return tables.filter((table) => table.id !== sourceId && hasBill(table.name));
}

export const availableMoveDestinations = availableTableCandidates;
export const mergeDestinations = mergeTableCandidates;
