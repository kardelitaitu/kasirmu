import { type ReactLocalization } from "@fluent/react";
import type { ReservationDetails } from "./tableReservationDetails";
import { reservationPartyLabel } from "./reservationPartyLabel";

interface ReservationDetailsCardProps {
  reservation: ReservationDetails;
  l10n: ReactLocalization;
}

export function ReservationDetailsCard({
  reservation,
  l10n,
}: ReservationDetailsCardProps) {
  return (
    <div
      className="tables-reservation-card"
      data-testid="tables-reservation-card"
    >
      <div className="tables-reservation-header">
        <span className="tables-reservation-icon" aria-hidden="true">
          📅
        </span>
        <div>
          <h3 className="tables-reservation-guest">{reservation.guestName}</h3>
          {reservation.time && (
            <span className="tables-reservation-time">
              {reservation.time}{" "}
              {reservationPartyLabel(reservation.partySize)}
            </span>
          )}
        </div>
      </div>
      {reservation.phone && (
        <div className="tables-reservation-row">
          <span className="tables-reservation-label">
            {l10n.getString("tables-reserve-phone-label")}:
          </span>
          <span>{reservation.phone}</span>
        </div>
      )}
      {reservation.notes && (
        <div className="tables-reservation-row">
          <span className="tables-reservation-label">
            {l10n.getString("tables-reserve-notes-label")}:
          </span>
          <span>{reservation.notes}</span>
        </div>
      )}
    </div>
  );
}
