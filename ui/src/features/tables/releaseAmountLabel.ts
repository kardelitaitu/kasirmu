import { formatMoney, type Money } from '@/types/domain';

export function releaseAmountLabel(total: Money): string {
  return formatMoney(total);
}
