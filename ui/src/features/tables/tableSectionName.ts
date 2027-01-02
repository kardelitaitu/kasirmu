import type { Table } from '@/api/tables';

export function tableSectionName(table: Pick<Table, 'section'>): string {
  return table.section || 'Main';
}
