import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface AssignTableToOrderActionProps {
  hasActiveBill: boolean;
  onSelect: () => void;
}

export function AssignTableToOrderAction({ hasActiveBill, onSelect }: AssignTableToOrderActionProps) {
  return (
    <Button variant="primary" size="sm" className="tables-primary-action-btn" data-testid="tables-assign-to-order-btn" onClick={onSelect}>
      <Localized id={hasActiveBill ? 'tables-resume-tab' : 'tables-assign-to-order'}>
        <span>{hasActiveBill ? 'Resume Tab / Order' : 'Select for Order'}</span>
      </Localized>
    </Button>
  );
}
