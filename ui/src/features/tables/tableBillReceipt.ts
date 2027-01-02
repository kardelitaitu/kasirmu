import type { HeldCartFull } from '@/api/sales';
import type { CartLine, Money } from '@/types/domain';
import { buildPreCheckoutBillReceipt } from '@/features/sales/payment/completedSale';
import { bareTableNumber } from '@/features/sales/utils/tableLabel';
import { readHeldCartPriceSettings } from './heldCartMergePricing';
import { cartLinesMinorUnits, heldCartCurrency, heldCartReceiptAmounts } from './tableReceiptAmounts';

export interface TableBillReceiptInput {
  tableName: string;
  full: HeldCartFull;
  cartLines: CartLine[];
  storeCurrency: string;
  storeTz: string | null | undefined;
  locale: string;
}

/** Builds the unpaid receipt payload for an open table bill. */
export function buildTableBillReceipt({
  tableName,
  full,
  cartLines,
  storeCurrency,
  storeTz,
  locale,
}: TableBillReceiptInput) {
  const currency = heldCartCurrency(full.currency, storeCurrency);
  const storedTotal: Money = { minor_units: full.total_minor, currency };
  const settings = readHeldCartPriceSettings(full.cart_data);
  const amounts = heldCartReceiptAmounts(cartLinesMinorUnits(cartLines), currency, settings, full.total_minor);
  const { lines: linesMoney, discountMinor, serviceChargeMinor, tipMinor, taxMinor, reconciles } = amounts;
  const billNumber = `CHECK-${bareTableNumber(tableName) || tableName}-${Date.now().toString().slice(-4)}`;
  return buildPreCheckoutBillReceipt({
    billNumber,
    cartLines,
    cartCurrency: currency,
    subtotal: reconciles ? linesMoney : storedTotal,
    total: storedTotal,
    ...(reconciles ? {
      discount: discountMinor > 0 ? { minor_units: discountMinor, currency } : null,
      serviceCharge: serviceChargeMinor > 0 ? { minor_units: serviceChargeMinor, currency } : null,
      tip: tipMinor > 0 ? { minor_units: tipMinor, currency } : null,
      taxAmount: taxMinor > 0 ? { minor_units: taxMinor, currency } : null,
    } : {}),
    tableNumber: tableName,
    customerName: full.customer_name ?? undefined,
    storeTz,
    locale,
  });
}