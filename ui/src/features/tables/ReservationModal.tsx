import { Localized, type ReactLocalization } from "@fluent/react";
import { requiredLocalized } from "@/components";
import { Button } from "@/components/Button";
import type { ReservationDetails } from "./tableReservationDetails";
import type { Table } from "@/api/tables";
import { parseReservationPartySize } from "./parseReservationPartySize";
interface ReservationModalProps {
  reservation: ReservationDetails & { table: Table };
  reserving: boolean;
  l10n: ReactLocalization;
  onChange: (next: ReservationDetails & { table: Table }) => void;
  onSubmit: (event: React.FormEvent) => void;
  onClose: () => void;
}
export function ReservationModal({
  reservation,
  reserving,
  l10n,
  onChange,
  onSubmit,
  onClose,
}: ReservationModalProps) {
  return (
    <div
      className="tables-modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="tables-reserve-modal-title"
    >
      <div className="tables-modal-dialog">
        <div className="tables-modal-header">
          <h2 id="tables-reserve-modal-title">
            <Localized
              id="tables-reserve-table-title"
              vars={{ table: reservation.table.name }}
            >
              <span>Reserve Table {reservation.table.name}</span>
            </Localized>
          </h2>
          <button
            type="button"
            className="tables-modal-close-btn"
            onClick={onClose}
            aria-label={requiredLocalized(l10n, "close")}
          >
            ✕
          </button>
        </div>
        <form onSubmit={onSubmit} className="tables-modal-form">
          <div className="tables-modal-field">
            <label htmlFor="reserve-modal-name">
              {l10n.getString("tables-reserve-name-label")}
              <input
                id="reserve-modal-name"
                type="text"
                required
                value={reservation.guestName}
                onChange={(e) =>
                  onChange({ ...reservation, guestName: e.target.value })
                }
                placeholder={l10n.getString("tables-reserve-name-placeholder")}
              />
            </label>
          </div>
          <div className="tables-modal-row">
            <div className="tables-modal-field" style={{ flex: 1 }}>
              <label htmlFor="reserve-modal-phone">
                {l10n.getString("tables-reserve-phone-label")}
                <input
                  id="reserve-modal-phone"
                  type="text"
                  value={reservation.phone}
                  onChange={(e) =>
                    onChange({ ...reservation, phone: e.target.value })
                  }
                  placeholder={l10n.getString(
                    "tables-reserve-phone-placeholder",
                  )}
                />
              </label>
            </div>
            <div className="tables-modal-field" style={{ flex: 1 }}>
              <label htmlFor="reserve-modal-party">
                {l10n.getString("tables-capacity-input-label")}
                <input
                  id="reserve-modal-party"
                  type="number"
                  min="1"
                  max="50"
                  value={reservation.partySize}
                  onChange={(e) =>
                    onChange({
                      ...reservation,
                      partySize: parseReservationPartySize(e.target.value),
                    })
                  }
                />
              </label>
            </div>
          </div>
          <div className="tables-modal-row">
            <div className="tables-modal-field" style={{ flex: 1 }}>
              <label htmlFor="reserve-modal-time">
                {l10n.getString("tables-reserve-time-label")}
                <input
                  id="reserve-modal-time"
                  type="text"
                  value={reservation.time}
                  onChange={(e) =>
                    onChange({ ...reservation, time: e.target.value })
                  }
                  placeholder={l10n.getString(
                    "tables-reserve-time-placeholder",
                  )}
                />
              </label>
            </div>
          </div>
          <div className="tables-modal-field">
            <label htmlFor="reserve-modal-notes">
              {l10n.getString("tables-reserve-notes-label")}
              <input
                id="reserve-modal-notes"
                type="text"
                value={reservation.notes}
                onChange={(e) =>
                  onChange({ ...reservation, notes: e.target.value })
                }
                placeholder={l10n.getString("tables-reserve-notes-placeholder")}
              />
            </label>
          </div>
          <div className="tables-modal-footer">
            <Button
              variant="primary"
              type="submit"
              state={reserving ? "processing" : "ready"}
              disabled={!reservation.guestName.trim() || reserving}
              data-testid="tables-reserve-confirm-btn"
            >
              <Localized id="tables-reserve-confirm">
                <span>Confirm Reservation</span>
              </Localized>
            </Button>
            <Button variant="ghost" type="button" onClick={onClose}>
              <Localized id="cancel">
                <span>Cancel</span>
              </Localized>
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}
