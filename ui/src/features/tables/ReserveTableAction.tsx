import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface ReserveTableActionProps {
  onOpen: () => void;
}

export function ReserveTableAction({ onOpen }: ReserveTableActionProps) {
  return (
    <Button variant="ghost" size="sm" data-testid="tables-open-reserve-btn" onClick={onOpen}>
      <Localized id="tables-reserve-table"><span>Reserve Table</span></Localized>
    </Button>
  );
}
