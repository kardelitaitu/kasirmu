import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface SeatReservedGuestsActionProps {
  pending: boolean;
  onSeat: () => void;
}

export function SeatReservedGuestsAction({ pending, onSeat }: SeatReservedGuestsActionProps) {
  return (
    <Button
      variant="primary"
      size="sm"
      className="tables-primary-action-btn"
      data-testid="tables-seat-guests-btn"
      state={pending ? 'processing' : 'ready'}
      onClick={onSeat}
    >
      <Localized id="tables-seat-guests"><span>Seat Guests</span></Localized>
    </Button>
  );
}
