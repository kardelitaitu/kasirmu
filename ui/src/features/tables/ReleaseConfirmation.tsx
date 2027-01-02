import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';
import type { Money } from '@/types/domain';
import { releaseAmountLabel } from './releaseAmountLabel';

interface ReleaseConfirmationProps {
  total: Money;
  pending: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ReleaseConfirmation({ total, pending, onConfirm, onCancel }: ReleaseConfirmationProps) {
  const amount = releaseAmountLabel(total);
  return (
    <div className="tables-warning-banner">
      <div className="tables-warning-title">
        <Localized id="tables-release-confirm-title" vars={{ amount }}>
          <span>Table has an active tab ({amount})</span>
        </Localized>
      </div>
      <div className="tables-warning-desc">
        <Localized id="tables-release-confirm-desc">
          <span>Releasing will mark the table as available without closing or settling this unpaid bill. Are you sure?</span>
        </Localized>
      </div>
      <div className="tables-warning-actions">
        <Button variant="danger" size="sm" state={pending ? 'processing' : 'ready'} onClick={onConfirm}>
          <Localized id="tables-confirm-release"><span>Confirm Release</span></Localized>
        </Button>
        <Button variant="ghost" size="sm" onClick={onCancel}>
          <Localized id="cancel"><span>Cancel</span></Localized>
        </Button>
      </div>
    </div>
  );
}
