import { type ReactLocalization } from '@fluent/react';
import { formatMoney } from '@/types/domain';

interface TableBillBadgeProps {
  itemCount: number;
  totalMinor: number;
  currency: string;
  elapsedMinutes: number | null;
  slaWarn: boolean;
  slaCritical: boolean;
  l10n: ReactLocalization;
}

export function TableBillBadge({ itemCount, totalMinor, currency, elapsedMinutes, slaWarn, slaCritical, l10n }: TableBillBadgeProps) {
  return <span className="tables-table-bill-tag"><span className="tables-table-bill-items">{l10n.getString('retail-cart-items', { count: itemCount }, itemCount + ' items')}</span>{totalMinor > 0 && <span className="tables-table-bill-amount">{formatMoney({ minor_units: totalMinor, currency })}</span>}{elapsedMinutes !== null && <span className={'tables-table-timer' + (slaCritical ? ' tables-table-timer--critical' : slaWarn ? ' tables-table-timer--warn' : '')}>⏱️ {elapsedMinutes}m</span>}</span>;
}
