import { hasVisibleTableCapacity } from "./tableCapacity";

interface TableCapacityBadgeProps { capacity: number; }

export function TableCapacityBadge({ capacity }: TableCapacityBadgeProps) {
  if (!hasVisibleTableCapacity(capacity)) return null;
  return <span className="tables-table-capacity" aria-hidden="true">{capacity}p</span>;
}
