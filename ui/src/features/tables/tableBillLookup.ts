import type { HeldCartRow } from '@/api/sales';
import { bareTableNumber, heldCartLabel, matchesTableBill } from '@/features/sales/utils/tableLabel';
import { getReservationDetails, type ReservationDetails } from './tableReservationDetails';

export function findTableBill(openBills: HeldCartRow[], tableName: string): HeldCartRow | undefined {
  return openBills.find((bill) => matchesTableBill(bill, tableName));
}

export function findTableReservation(openBills: HeldCartRow[], tableName: string): ReservationDetails | null {
  return getReservationDetails(findTableBill(openBills, tableName));
}

export function tableBillLabel(tableName: string, customerName?: string): string {
  return heldCartLabel(tableName, customerName) ?? `Table ${tableName}`;
}

export function tableCustomerName(tableName: string, customerName?: string): string {
  return customerName || (tableName ? `Table ${bareTableNumber(tableName)}` : '');
}

export function appendJoinedTableTag(customerName: string, sourceTableName: string): string {
  const tag = `[+T${bareTableNumber(sourceTableName)}]`;
  return customerName.includes(tag) ? customerName : `${customerName} ${tag}`.trim();
}

export function mergedTableCustomerName(tableName: string, customerName: string | undefined, sourceTableName: string): string {
  return appendJoinedTableTag(tableCustomerName(tableName, customerName), sourceTableName);
}

export function reservationBillLabel(tableName: string, guestName: string, time: string, partySize: number): string {
  return `${tableName} · Res: ${guestName}${time ? ` (${time})` : ''}${partySize ? ` [${partySize}p]` : ''}`;
}
