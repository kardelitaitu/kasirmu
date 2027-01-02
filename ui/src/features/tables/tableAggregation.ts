import type { Table } from '@/api/tables';
import { tableSectionName } from './tableSectionName';

export interface TableSectionCounts {
  total: number;
  occupied: number;
}

export interface TableAggregates {
  allTotal: number;
  allOccupied: number;
  sectionCounts: Map<string, TableSectionCounts>;
}

export function aggregateTables(tables: Table[]): TableAggregates {
  let allOccupied = 0;
  const sectionCounts = new Map<string, TableSectionCounts>();
  for (const table of tables) {
    const section = tableSectionName(table);
    const counts = sectionCounts.get(section) ?? { total: 0, occupied: 0 };
    counts.total += 1;
    if (table.status === 'occupied') {
      allOccupied += 1;
      counts.occupied += 1;
    }
    sectionCounts.set(section, counts);
  }
  return { allTotal: tables.length, allOccupied, sectionCounts };
}

export function tableSectionCounts(tables: Table[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const table of tables) {
    const section = tableSectionName(table);
    counts.set(section, (counts.get(section) ?? 0) + 1);
  }
  return counts;
}
