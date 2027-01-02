import { useCallback } from 'react';
import type { ReactLocalization } from '@fluent/react';
import type { ToastContextValue } from '@/components/Toast';
import type { Table } from '@/api/tables';
import type { HeldCartRow } from '@/api/sales';
import { useTabLeases } from '@/features/sales/hooks/useTabLeases';

export interface UseTableConflictOptions {
  table: Table | null;
  getTableBill: (tableName: string) => HeldCartRow | undefined;
  l10n: ReactLocalization;
  addToast: ToastContextValue['addToast'];
}

/** Resolves the selected table's lease conflict and takeover action. */
export function useTableConflict({ table, getTableBill, l10n, addToast }: UseTableConflictOptions) {
  const { getConflict, forceTakeover } = useTabLeases();
  const activeBill = table ? getTableBill(table.name) : undefined;
  const conflict = activeBill ? getConflict(activeBill.id) : null;
  const takeOver = useCallback(async () => {
    if (!activeBill || !table) return;
    await forceTakeover(activeBill.id, table.name);
    addToast({ message: l10n.getString('tables-toast-takeover-success', { terminal: conflict?.terminalName ?? '' }), type: 'success' });
  }, [activeBill, table, forceTakeover, addToast, l10n, conflict]);
  return { conflict, takeOver };
}