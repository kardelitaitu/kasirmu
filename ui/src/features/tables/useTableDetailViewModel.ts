import { useMemo } from 'react';
import type { HeldCartRow } from '@/api/sales';
import type { Table } from '@/api/tables';
import type { ReservationDetails } from './tableReservationDetails';

interface TableDetailViewModelOptions {
  selected: Table | null;
  selectedReservation: ReservationDetails | null;
  getTableBill: (tableName: string) => HeldCartRow | undefined;
  getTableReservation: (tableName: string) => ReservationDetails | null;
}

export function useTableDetailViewModel({ selected, selectedReservation, getTableBill, getTableReservation }: TableDetailViewModelOptions) {
  return useMemo(() => {
    if (!selected) return null;
    const activeBill = getTableBill(selected.name);
    const reservation = selected.status === 'reserved'
      ? (selectedReservation ?? getTableReservation(selected.name))
      : null;
    return { activeBill, reservation };
  }, [selected, selectedReservation, getTableBill, getTableReservation]);
}
