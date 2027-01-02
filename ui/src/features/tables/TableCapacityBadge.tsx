interface TableCapacityBadgeProps { capacity: number; }

export function TableCapacityBadge({ capacity }: TableCapacityBadgeProps) {
  if (capacity <= 0) return null;
  return <span className="tables-table-capacity" aria-hidden="true">{capacity}p</span>;
}
