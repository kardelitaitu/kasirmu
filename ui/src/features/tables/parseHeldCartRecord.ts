/** Parse a held cart record, returning null for malformed or non-object JSON. */
export function parseHeldCartRecord(cartData: string): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(cartData);
    return value !== null && typeof value === 'object' && !Array.isArray(value)
      ? (value as Record<string, unknown>)
      : null;
  } catch {
    return null;
  }
}
