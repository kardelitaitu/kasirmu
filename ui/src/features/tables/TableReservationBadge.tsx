interface TableReservationBadgeProps { guestName: string; time: string | undefined; testId: string; }

export function TableReservationBadge({ guestName, time, testId }: TableReservationBadgeProps) {
  return <span className="tables-table-reservation-tag" data-testid={testId}>📅 {guestName}{time ? ' · ' + time : ''}</span>;
}
