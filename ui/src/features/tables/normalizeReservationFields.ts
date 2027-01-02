export interface NormalizedReservationFields {
  guestName: string;
  phone: string;
  partySize: number;
  time: string;
  notes: string;
}

export function normalizeReservationFields(
  input: { guestName: string; phone: string; partySize: number; time: string; notes: string },
  defaultPartySize: number,
): NormalizedReservationFields {
  return {
    guestName: input.guestName.trim(),
    phone: input.phone.trim(),
    partySize: input.partySize || defaultPartySize,
    time: input.time.trim(),
    notes: input.notes.trim(),
  };
}
