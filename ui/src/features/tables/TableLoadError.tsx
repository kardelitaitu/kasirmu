import { Localized } from '@fluent/react';
import { Button } from '@/components/Button';

interface TableLoadErrorProps {
  messageId: string;
  detail?: string;
  onRetry: () => void;
}

export function TableLoadError({ messageId, detail, onRetry }: TableLoadErrorProps) {
  return (
    <div className="tables-error" role="alert">
      <span className="tables-error-text">
        <Localized id={messageId}>
          {messageId === 'tables-load-error' ? 'Could not load the floor plan.' : 'Could not check which tables have an open tab.'}
        </Localized>
        {detail && <span className="tables-error-detail">{detail}</span>}
      </span>
      <Button variant="primary" size="sm" onClick={onRetry}>
        <Localized id="retry">Retry</Localized>
      </Button>
    </div>
  );
}
