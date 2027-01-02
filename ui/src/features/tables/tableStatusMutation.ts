import type { Table } from '@/api/tables';

export function canDeleteTable(hasActiveBill: boolean, status: string): boolean {
  return !hasActiveBill && status !== 'occupied';
}

export async function occupyTableWithFallback(
  sessionToken: string,
  tableId: string,
  updateStatus: (token: string, id: string, status: 'occupied' | 'available') => Promise<Table>,
): Promise<Table> {
  try {
    return await updateStatus(sessionToken, tableId, 'occupied');
  } catch {
    return updateStatus(sessionToken, tableId, 'available');
  }
}

export type TableStatusMutation =
  | { kind: 'status'; status: 'reserved' | 'available' }
  | { kind: 'release' };

export function tableStatusMutation(status: string): TableStatusMutation {
  if (status === 'available') return { kind: 'status', status: 'reserved' };
  if (status === 'occupied') return { kind: 'release' };
  return { kind: 'status', status: 'available' };
}
