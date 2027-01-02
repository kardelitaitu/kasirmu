import { Localized } from '@fluent/react';

interface TableJoinedBadgeProps { joinedTable: string; testId: string; }

export function TableJoinedBadge({ joinedTable, testId }: TableJoinedBadgeProps) {
  return <span className="tables-table-joined-tag" data-testid={testId}><Localized id="tables-table-joined-badge" vars={{ joined: joinedTable }}><span>🔗 +T{joinedTable}</span></Localized></span>;
}
