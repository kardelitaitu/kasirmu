export interface HeldCartRecord extends Record<string, unknown> {
  lines?: unknown[];
  customerName?: string;
  tableNumber?: string;
  guestCount?: string;
  includedTaxMinor?: number;
}

/** Parse a held cart record, returning null for malformed or non-object JSON. */
export function heldCartLines(record: HeldCartRecord): unknown[] {
  return Array.isArray(record['lines']) ? record['lines'] : [];
}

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
