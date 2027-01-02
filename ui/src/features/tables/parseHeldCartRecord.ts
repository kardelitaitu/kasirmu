export interface HeldCartRecord extends Record<string, unknown> {
  lines?: unknown[];
  customerName?: string;
  tableNumber?: string;
  guestCount?: string;
  includedTaxMinor?: number;
}

/** Parse a held cart record, returning null for malformed or non-object JSON. */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function heldCartLines(record: HeldCartRecord): unknown[] {
  return Array.isArray(record['lines']) ? record['lines'] : [];
}

export interface SeatedCartRecord {
  lines: unknown[];
  customerName: string;
  tableNumber: string;
  orderType: 'dine_in';
  guestCount?: string;
  partySize?: number;
  notes?: string;
  phone?: string;
}

export interface ReservationSeatMetadata {
  guestCount?: string | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  partySize?: number | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  notes?: string | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  phone?: string | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function stringField(record: HeldCartRecord, key: string): string | undefined {
  return typeof record[key] === 'string' ? record[key] : undefined;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function guestCountField(record: HeldCartRecord, partySize: number | undefined): string | undefined {
  return stringField(record, 'guestCount') ?? (partySize ? String(partySize) : undefined);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function reservationSeatMetadata(record: HeldCartRecord): ReservationSeatMetadata {
  const partySize = typeof record['partySize'] === 'number' ? record['partySize'] : undefined;
  return {
    partySize,
    guestCount: guestCountField(record, partySize),
    notes: stringField(record, 'notes'),
    phone: stringField(record, 'phone'),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function walkInCartRecord(tableNumber: string, partySize: number): {
  lines: never[];
  customerName: string;
  tableNumber: string;
  partySize: number;
} {
  const customerName = `Walk-in [${partySize}p]`;
  return { lines: [], customerName, tableNumber, partySize };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function seatedCartRecord(
  lines: unknown[],
  customerName: string,
  tableNumber: string,
  metadata: {
    guestCount?: string | undefined;
    partySize?: number | undefined;
    notes?: string | undefined;
    phone?: string | undefined;
  },
): SeatedCartRecord {
  return {
    lines,
    customerName,
    tableNumber,
    orderType: 'dine_in',
    ...(metadata.guestCount ? { guestCount: metadata.guestCount } : {}),
    ...(metadata.partySize ? { partySize: metadata.partySize } : {}),
    ...(metadata.notes ? { notes: metadata.notes } : {}),
    ...(metadata.phone ? { phone: metadata.phone } : {}),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function combinedGuestCount(source?: string, destination?: string): string | undefined {
  const sourcePax = parseInt(source || '', 10);
  if (Number.isNaN(sourcePax) || sourcePax <= 0) return undefined;
  const destinationPax = parseInt(destination || '', 10);
  return String((Number.isNaN(destinationPax) || destinationPax <= 0 ? 0 : destinationPax) + sourcePax);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function parseHeldCartRecord(cartData: string): HeldCartRecord | null {
  try {
    const value: unknown = JSON.parse(cartData);
    return value !== null && typeof value === 'object' && !Array.isArray(value)
      ? (value as HeldCartRecord)
      : null;
  } catch {
    return null;
  }
}
