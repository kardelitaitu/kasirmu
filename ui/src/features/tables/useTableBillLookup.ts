import { useCallback } from 'react';
import type { HeldCartRow } from '@/api/sales';
import { findTableBill, findTableReservation } from './tableBillLookup';
import type { ReservationDetails } from './tableReservationDetails';

export function useTableBillLookup(openBills: HeldCartRow[]) {
  const getTableBill = useCallback(
    (tableName: string): HeldCartRow | undefined => findTableBill(openBills, tableName),
    [openBills],
  );
  const getTableReservation = useCallback(
    (tableName: string): ReservationDetails | null => findTableReservation(openBills, tableName),
    [openBills],
  );
  return { getTableBill, getTableReservation };
}
