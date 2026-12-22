/**
 * Dashboard-facing names for the per-currency money helpers.
 *
 * The implementations live in `@/utils/moneyByCurrency` because more than one
 * feature needs them (the reports dashboard and the sales daily-total widget);
 * this module keeps the dashboard's existing imports and vocabulary.
 */
export {
  groupRowsByCurrency,
  joinPerCurrency,
  sumRowsByCurrency,
  shareWithinCurrency,
  type CurrencySum,
} from '@/utils/moneyByCurrency';
