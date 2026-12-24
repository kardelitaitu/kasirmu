/**
 * The unit price a receipt line must PRINT.
 *
 * RECEIPT-PRINTS-CATALOG-PRICE-01: a cashier's price override lives in the line's
 * total; `sale_lines.unit_price` keeps the catalogue value (the same split that
 * `PROMO-BXGY-PRICES-AT-CATALOG-01` fixed server-side). The printed receipt used
 * `unit_price`, so an overridden line read "1 x 1.000" beside a total of 100 —
 * a receipt that contradicts itself.
 *
 * Returns `unit_price` when the line has no override (total == unit x qty), so
 * ordinary lines are untouched.
 */
export interface ReceiptPriceLine {
  qty: number;
  unit_price_minor: number;
  total_minor: number;
}

export function receiptUnitPriceMinor(line: ReceiptPriceLine): number {
  if (line.qty > 0 && line.total_minor !== line.unit_price_minor * line.qty) {
    return Math.round(line.total_minor / line.qty);
  }
  return line.unit_price_minor;
}
