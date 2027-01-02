import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface TabConflictWarningProps {
  terminalName: string;
  onTakeover: () => void;
}

export function TabConflictWarning({ terminalName, onTakeover }: TabConflictWarningProps) {
  return (
    <div className="tables-warning-banner" role="alert" data-testid="tables-tab-conflict-banner">
      <div className="tables-warning-title">
        <Localized id="tables-tab-conflict-warning" vars={{ terminal: terminalName }}>
          <span>{terminalName} is currently editing this tab</span>
        </Localized>
      </div>
      <div className="tables-warning-actions">
        <Button variant="primary" size="sm" data-testid="tables-tab-takeover-btn" onClick={onTakeover}>
          <Localized id="tables-tab-takeover"><span>Take Over Tab</span></Localized>
        </Button>
      </div>
    </div>
  );
}
