/**
 * The canvas widgets' money label, routed through the app-wide formatter.
 *
 * These widgets used to build their own `Intl.NumberFormat('en', …)`, which
 * renders IDR as "IDR 100,000" while every other screen (and the printed
 * receipt) renders "Rp 100.000" through `formatMoney`. The amount was correct;
 * the label was a third convention. `formatMoney` also honours the store's
 * receipt separators, so a widget KPI now agrees with the paper the same way
 * the rest of the app does.
 *
 * Kept as a named helper rather than inlined so the four widgets cannot drift
 * back to a local formatter one at a time.
 */
import { formatMoney, type Money } from '@/types/domain';

/** Format minor units in `currency` the way the rest of the app does. */
export function fmtWidgetMoney(minor: number, currency: string): string {
  return formatMoney({ minor_units: minor, currency } as Money);
}
