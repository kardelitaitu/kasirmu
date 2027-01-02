import { useCallback } from 'react';
import type { Table } from '@/api/tables';
import type { ReservationDetails } from './tableReservationDetails';
import { createReservationModalState, normalizeReservationModalState, type TableReservationModalState } from './tableModalState';

interface ReservationModalOptions {
  setReserveModal: (state: TableReservationModalState | null) => void;
}

export function useTableReservationModal({ setReserveModal }: ReservationModalOptions) {
  const openReservation = useCallback((table: Table) => {
    setReserveModal(createReservationModalState(table));
  }, [setReserveModal]);

  const updateReservation = useCallback((next: ReservationDetails & { table: Table }) => {
    setReserveModal(normalizeReservationModalState(next));
  }, [setReserveModal]);

  const closeReservation = useCallback(() => setReserveModal(null), [setReserveModal]);

  return { openReservation, updateReservation, closeReservation };
}
