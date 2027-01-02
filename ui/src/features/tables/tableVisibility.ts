import type { Table } from '@/api/tables';
import { tableSectionName } from './tableSectionName';

export function shouldShowEmptyTableState(loading: boolean, error: string | null, visibleCount: number): boolean {
  return !loading && !error && visibleCount === 0;
}

export function tablesForSection(tables: Table[], section: string | null): Table[] {
  if (section === null) return tables;
  return tables.filter((table) => tableSectionName(table) === section);
}
