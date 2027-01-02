export function parseReservationPartySize(value: string): number {
  return Math.max(1, parseInt(value, 10) || 1);
}
