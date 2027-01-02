import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';
import { tableStatusActionModel } from './tableStatusActionModel';

interface TableStatusActionProps {
  status: string;
  pending: boolean;
  onActivate: () => void;
}

export function TableStatusAction({ status, pending, onActivate }: TableStatusActionProps) {
  const { id, label, variant } = tableStatusActionModel(status);
  return (
    <Button variant={variant} size="sm" state={pending ? 'processing' : 'ready'} onClick={onActivate}>
      <Localized id={id}>{label}</Localized>
    </Button>
  );
}
