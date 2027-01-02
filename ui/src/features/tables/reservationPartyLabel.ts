export function reservationPartyLabel(partySize: number | undefined): string {
  return partySize ? `(${partySize}p)` : '';
}
