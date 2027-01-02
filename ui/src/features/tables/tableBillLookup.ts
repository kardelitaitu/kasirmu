import type { HeldCartRow } from '@/api/sales';
import { matchesTableBill } from '@/features/sales/utils/tableLabel';

export function findTableBill(openBills: HeldCartRow[], tableName: string): HeldCartRow | undefined {
  return openBills.find((bill) => matchesTableBill(bill, tableName));
}
