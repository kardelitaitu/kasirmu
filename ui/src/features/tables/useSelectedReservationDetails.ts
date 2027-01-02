import { useEffect, useState } from 'react';
import { getHeldCartScoped, type HeldCartRow } from '@/api/sales';
import type { Table } from '@/api/tables';
import { mergeReservationDetailsFromCartData, type ReservationDetails } from './tableReservationDetails';

export function useSelectedReservationDetails(
  selected: Table | null,
  sessionToken: string,
  getTableBill: (tableName: string) => HeldCartRow | undefined,
  getTableReservation: (tableName: string) => ReservationDetails | null,
) {
  const [selectedReservation, setSelectedReservation] = useState<ReservationDetails | null>(null);

  useEffect(() => {
    if (!selected || selected.status !== 'reserved' || !sessionToken) {
      setSelectedReservation(null);
      return;
    }
    const bill = getTableBill(selected.name);
    if (!bill) {
      setSelectedReservation(null);
      return;
    }
    const initial = getTableReservation(selected.name);
    setSelectedReservation(initial);
    let cancelled = false;
    const resPromise = getHeldCartScoped(sessionToken, bill.id);
    if (resPromise && typeof resPromise.then === 'function') {
      resPromise
        .then((full) => {
          if (cancelled || !full?.cart_data) return;
          setSelectedReservation(mergeReservationDetailsFromCartData(full.cart_data, initial));
        })
        .catch(() => {
          // Keep the reservation details parsed from the bill label.
        });
    }
    return () => {
      cancelled = true;
    };
  }, [selected, sessionToken, getTableBill, getTableReservation]);

  return selectedReservation;
}
