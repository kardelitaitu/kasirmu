import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface TableEditDeleteActionsProps {
  canDelete: boolean;
  onEdit: () => void;
  onDelete: () => void;
}

export function TableEditDeleteActions({ canDelete, onEdit, onDelete }: TableEditDeleteActionsProps) {
  return (
    <>
      <Button variant="ghost" size="sm" data-testid="tables-edit-table-btn" onClick={onEdit}>
        <Localized id="tables-edit-table"><span>Edit Table</span></Localized>
      </Button>
      <Button variant="ghost" size="sm" data-testid="tables-delete-table-btn" disabled={!canDelete} onClick={onDelete}>
        <Localized id="tables-delete-table"><span>Delete Table</span></Localized>
      </Button>
    </>
  );
}
