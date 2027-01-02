import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface TableTransferActionsProps {
  onMove: () => void;
  onMerge: () => void;
}

export function TableTransferActions({ onMove, onMerge }: TableTransferActionsProps) {
  return (
    <>
      <Button variant="ghost" size="sm" data-testid="tables-move-table-btn" onClick={onMove}>
        <Localized id="tables-move-table"><span>Move Table</span></Localized>
      </Button>
      <Button variant="ghost" size="sm" data-testid="tables-merge-table-btn" onClick={onMerge}>
        <Localized id="tables-merge-table"><span>Merge Table</span></Localized>
      </Button>
    </>
  );
}
