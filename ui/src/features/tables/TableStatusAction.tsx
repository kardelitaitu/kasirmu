import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface TableStatusActionProps {
  status: string;
  pending: boolean;
  onActivate: () => void;
}

export function TableStatusAction({ status, pending, onActivate }: TableStatusActionProps) {
  const id = status === 'occupied' ? 'tables-release' : status === 'available' ? 'tables-mark-reserved' : 'tables-mark-available';
  const label = status === 'occupied' ? 'Release' : status === 'available' ? 'Mark Reserved' : 'Mark Available';
  const variant = status === 'occupied' ? 'danger' : status === 'reserved' ? 'ghost' : 'primary';
  return (
    <Button variant={variant} size="sm" state={pending ? 'processing' : 'ready'} onClick={onActivate}>
      <Localized id={id}>{label}</Localized>
    </Button>
  );
}
