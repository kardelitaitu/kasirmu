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
