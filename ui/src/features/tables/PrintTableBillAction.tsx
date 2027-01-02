import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface PrintTableBillActionProps {
  printing: boolean;
  onPrint: () => void;
}

export function PrintTableBillAction({ printing, onPrint }: PrintTableBillActionProps) {
  return (
    <Button variant="ghost" size="sm" data-testid="tables-print-bill-btn" disabled={printing} state={printing ? 'processing' : 'ready'} onClick={onPrint}>
      <Localized id="tables-print-bill"><span>Print Bill</span></Localized>
    </Button>
  );
}
