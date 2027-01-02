import type { Table } from '@/api/tables';

export function tablesForSection(tables: Table[], section: string | null): Table[] {
  if (section === null) return tables;
  return tables.filter((table) => (table.section || 'Main') === section);
}
