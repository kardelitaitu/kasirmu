import type { HeldCartRow } from '@/api/sales';

export interface ReservationCartInput {
  guestName: string;
  phone: string;
  partySize: number;
  time: string;
  notes: string;
  tableName: string;
}

export function reservationCartData(input: ReservationCartInput): {
  lines: never[];
  customerName: string;
  phone: string;
  partySize: number;
  reservationTime: string;
  notes: string;
  isReservation: true;
  tableNumber: string;
} {
  return {
    lines: [],
    customerName: input.guestName,
    phone: input.phone,
    partySize: input.partySize,
    reservationTime: input.time,
    notes: input.notes,
    isReservation: true,
    tableNumber: input.tableName,
  };
}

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

export function mergeReservationDetailsFromCartData(cartData: string, fallback: ReservationDetails | null): ReservationDetails {
  try {
    const parsed: unknown = JSON.parse(cartData);
    if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return fallback ?? { guestName: 'Guest' };
    const data = parsed as Record<string, unknown>;
    return {
      guestName: typeof data['customerName'] === 'string' && data['customerName'] ? data['customerName'] : fallback?.guestName ?? 'Guest',
      phone: typeof data['phone'] === 'string' && data['phone'] ? data['phone'] : fallback?.phone,
      partySize: typeof data['partySize'] === 'number' ? data['partySize'] : fallback?.partySize,
      time: typeof data['reservationTime'] === 'string' && data['reservationTime'] ? data['reservationTime'] : fallback?.time,
      notes: typeof data['notes'] === 'string' && data['notes'] ? data['notes'] : fallback?.notes,
    };
  } catch {
    return fallback ?? { guestName: 'Guest' };
  }
}
