import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface CloseTableDetailActionProps {
  onClose: () => void;
}

export function CloseTableDetailAction({ onClose }: CloseTableDetailActionProps) {
  return (
    <Button variant="ghost" size="sm" className="tables-close-btn" onClick={onClose}>
      <Localized id="close">Close</Localized>
    </Button>
  );
}
