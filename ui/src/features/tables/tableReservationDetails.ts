import type { HeldCartRow } from '@/api/sales';

export interface ReservationDetails {
  guestName: string;
  phone?: string | undefined;
  partySize?: number | undefined;
  time?: string | undefined;
  notes?: string | undefined;
}

export function getReservationDetails(bill: HeldCartRow | undefined): ReservationDetails | null {
  if (!bill || !(bill.label.includes('Res:') || bill.label.toLowerCase().includes('reservation'))) return null;
  const guest = bill.customer_name || bill.label.split('Res:')[1]?.trim() || 'Guest';
  const timeMatch = bill.label.match(/\((\d{1,2}:\d{2})\)/);
  const partyMatch = bill.label.match(/\[(\d+)p\]/);
  return { guestName: guest.split('(')[0]?.split('[')[0]?.trim() || guest, phone: undefined, partySize: partyMatch ? parseInt(partyMatch[1]!, 10) : undefined, time: timeMatch ? timeMatch[1] : undefined, notes: undefined };
}
