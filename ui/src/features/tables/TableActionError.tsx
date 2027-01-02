import { Localized } from '@fluent/react';

interface TableActionErrorProps {
  message: string;
}

export function TableActionError({ message }: TableActionErrorProps) {
  return (
    <p className="tables-action-error" role="alert">
      <Localized id="tables-action-error">Could not update this table.</Localized>
      <span className="tables-action-error-detail">{message}</span>
    </p>
  );
}
