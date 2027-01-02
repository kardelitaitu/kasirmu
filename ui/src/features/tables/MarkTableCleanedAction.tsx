import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface MarkTableCleanedActionProps {
  pending: boolean;
  onMarkCleaned: () => void;
}

export function MarkTableCleanedAction({ pending, onMarkCleaned }: MarkTableCleanedActionProps) {
  return (
    <Button
      variant="primary"
      size="sm"
      className="tables-mark-cleaned-btn"
      data-testid="tables-mark-cleaned-btn"
      state={pending ? 'processing' : 'ready'}
      onClick={onMarkCleaned}
    >
      <Localized id="tables-mark-cleaned-quick"><span>Mark Cleaned (Available)</span></Localized>
    </Button>
  );
}
