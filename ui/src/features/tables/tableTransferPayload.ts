import type { HoldCartArgs } from '@/api/sales';
import { deductionLocationField } from './tableReceiptAmounts';

interface TableTransferHoldInput {
  label: string;
  cartData: string;
  itemCount: number;
  totalMinor: number;
  currency: string;
  customerName: string;
  deductionLocationId: string | null | undefined;
}

/** Build the open-bill hold envelope used by move and merge transfers. */
export function buildTableTransferHoldArgs({ label, cartData, itemCount, totalMinor, currency, customerName, deductionLocationId }: TableTransferHoldInput): HoldCartArgs {
  return {
    label,
    cart_data: cartData,
    item_count: itemCount,
    total_minor: totalMinor,
    currency,
    bill_type: 'open_bill',
    customer_name: customerName,
    ...deductionLocationField(deductionLocationId),
  };
}
