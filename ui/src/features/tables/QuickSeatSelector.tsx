import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface QuickSeatSelectorProps {
  pending: boolean;
  onSeat: (size: number) => void;
}

export function QuickSeatSelector({ pending, onSeat }: QuickSeatSelectorProps) {
  return (
    <div className="tables-quick-seat-row" data-testid="tables-quick-seat-row">
      <span className="tables-quick-seat-label">
        <Localized id="tables-quick-seat-walkin"><span>Quick Seat:</span></Localized>
      </span>
      <div className="tables-quick-seat-chips">
        {[1, 2, 3, 4, 5, 6].map((size) => (
          <Button
            key={size}
            variant="ghost"
            size="sm"
            className="tables-quick-seat-chip"
            data-testid={`tables-quick-seat-${size}`}
            state={pending ? 'processing' : 'ready'}
            onClick={() => onSeat(size)}
          >
            {size}p
          </Button>
        ))}
      </div>
    </div>
  );
}
