import type { HoldCartArgs } from '@/api/sales';
import { walkInCartRecord } from './parseHeldCartRecord';
import { tableBillLabel } from './tableBillLookup';

export interface OpenBillHoldInput {
  label: string;
  cartData: string;
  currency: string;
  customerName: string;
  deductionLocationId?: string | null;
  itemCount?: number;
  totalMinor?: number;
}

export function walkInTableBillHoldArgs(tableName: string, partySize: number, currency: string): HoldCartArgs {
  const payload = walkInCartRecord(tableName, partySize);
  return buildOpenBillHoldArgs({
    label: tableBillLabel(tableName, payload.customerName),
    cartData: JSON.stringify(payload),
    currency,
    customerName: payload.customerName,
  });
}

export function buildOpenBillHoldArgs(input: OpenBillHoldInput): HoldCartArgs {
  return {
    label: input.label,
    cart_data: input.cartData,
    item_count: input.itemCount ?? 0,
    total_minor: input.totalMinor ?? 0,
    currency: input.currency,
    bill_type: 'open_bill',
    customer_name: input.customerName,
    ...(input.deductionLocationId ? { deduction_location_id: input.deductionLocationId } : {}),
  };
}
