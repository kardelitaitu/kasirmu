import type { Table } from '@/api/tables';

export interface TableModalState {
  id?: string;
  name: string;
  capacity: number;
  section: string;
  shape: string;
}

export interface TableReservationModalState {
  table: Table;
  guestName: string;
  phone: string;
  partySize: number;
  time: string;
  notes: string;
}

type ReservationModalStateInput = Pick<TableReservationModalState, 'table' | 'guestName'> & {
  phone?: string | undefined;
  partySize?: number | undefined;
  time?: string | undefined;
  notes?: string | undefined;
};

export function createReservationModalState(table: Table): TableReservationModalState {
  return {
    table,
    guestName: '',
    phone: '',
    partySize: table.capacity || 4,
    time: '',
    notes: '',
  };
}

export function normalizeReservationModalState(next: ReservationModalStateInput): TableReservationModalState {
  return {
    ...next,
    phone: next.phone ?? '',
    partySize: next.partySize ?? 1,
    time: next.time ?? '',
    notes: next.notes ?? '',
  };
}
