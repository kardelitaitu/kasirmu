import type { HeldCartRow } from '@/api/sales';

export function getJoinedTableLabel(bill: HeldCartRow | undefined): string | null {
  if (!bill) return null;
  const source = (bill.customer_name || '') + ' ' + (bill.label || '');
  const match = source.match(/\[\+T([^\]]+)\]/);
  return match ? match[1] ?? null : null;
}
