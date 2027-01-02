import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface DeleteTableConfirmationProps {
  tableName: string;
  pending: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function DeleteTableConfirmation({ tableName, pending, onConfirm, onCancel }: DeleteTableConfirmationProps) {
  return (
    <div className="tables-warning-banner">
      <div className="tables-warning-title">
        <Localized id="tables-delete-confirm" vars={{ name: tableName }}>
          <span>Are you sure you want to delete table {tableName}?</span>
        </Localized>
      </div>
      <div className="tables-warning-actions">
        <Button variant="danger" size="sm" state={pending ? 'processing' : 'ready'} onClick={onConfirm}>
          <Localized id="delete"><span>Delete</span></Localized>
        </Button>
        <Button variant="ghost" size="sm" onClick={onCancel}>
          <Localized id="cancel"><span>Cancel</span></Localized>
        </Button>
      </div>
    </div>
  );
}
