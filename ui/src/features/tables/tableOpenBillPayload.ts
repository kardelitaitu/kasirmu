import type { HoldCartArgs } from '@/api/sales';

export interface OpenBillHoldInput {
  label: string;
  cartData: string;
  currency: string;
  customerName: string;
  deductionLocationId?: string | null;
  itemCount?: number;
  totalMinor?: number;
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
