import { useState, useMemo, useCallback, useEffect, useRef, useContext } from 'react';
import { useToast } from '@/components/Toast';
import { LocaleContext } from '@/i18n/locale-context';
import { useSubscription } from '@/contexts/SubscriptionContext';
import { useWorkspaceScope } from '@/contexts/WorkspaceContext';
import { requiredLocalized } from '@/components';
import { Localized, useLocalization, type ReactLocalization } from '@fluent/react';
import { Skeleton } from '@/components/Skeleton';
import { startSaleScoped, addLineScoped, completeSaleScoped, printSalesReceipt, getSaleScoped, issueTaxInvoiceScoped, setCartDiscountScoped, holdCartScoped, finalizeSale, voidPendingSale, previewPromotedTotalFromLinesScoped, type SetCartDiscountScopedArgs, type CompleteSaleScopedArgs, type PaymentSplitArg, type SerialNumberArg, type PartialStockResult, type PreviewPromotedTotalResult } from '@/api/sales';
import { openCashDrawerScoped } from '@/api/hardware';
import { assignTableOrderScoped, listTablesScoped, createTableScoped } from '@/api/tables';
import { createKdsOrderFromSaleScoped, printKdsChitScoped, publishCourseFiredScoped } from '@/api/kds';
import type { KdsOrder } from '@/api/kds';
import { Button } from '@/components/Button';
import { formatMoney, minorUnitExponent, parseMoneyInput, type CartLine, type Money } from '@/types/domain';
import { useFeatures, FEATURES } from '@/hooks/useFeatures';
// W5-a: only the reciprocal helper is still read here (tenderSnapshot); the
// currency/rate loaders and the fixed-point converter moved to useMultiCurrency.
import { reciprocalMillionths } from '@/api/currency';
import { listCustomersScoped, type CustomerDto } from '@/api/customers';
import { getCreditSettingsScoped, type CreditSettingsDto } from '@/api/settings';
import { getLoyaltyAccount, redeemLoyaltyPoints, getPointsValue, type LoyaltyAccountWithDetails } from '@/api/loyalty';
import QrisQrDisplay from '@/components/QrisQrDisplay';
import { coreRailWithheld, railOffered, railParam, staticQrisPayload, useLocalPaymentRails, visibleMethods, resolveTenderDisplayName } from './useLocalPaymentRails';
import { useActiveMarketProfile } from '@/hooks/useActiveMarketProfile';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { useSwipe } from '@/hooks/useSwipe';
import { useKeyboardAvoidance } from '@/hooks/useKeyboardAvoidance';
import { animDuration } from '@/utils/animation';
import StockShortfallDialog, { type StockShortfallDialogProps } from '@/features/sales/StockShortfallDialog';
import ReceiptPreview from '@/features/sales/ReceiptPreview';
import type { PrintSalesReceiptArgs } from '@/api/sales';
import { pointsTenderBlock } from './payment/pointsTenderPolicy';
import { useAutoQr } from './payment/useAutoQr';
import { useGatewayQr } from './payment/useGatewayQr';
import { useEdcTenderPhase } from './payment/useEdcTenderPhase';
import { useMultiCurrency } from './payment/useMultiCurrency';
import { receiptUnitPriceMinor } from './receiptLinePrice';
import { useTenderMath } from './payment/useTenderMath';
import { useSplitTenderState } from './payment/useSplitTenderState';
import { bareTableNumber, heldCartLabel } from './utils/tableLabel';
import QrisTenderPanel from './payment/QrisTenderPanel';
import CashTenderPanel from './payment/CashTenderPanel';
import { outstandingAfterSale } from './payment/outstanding';
import CardTenderPanel from './payment/CardTenderPanel';
import SplitTenderRows from './payment/SplitTenderRows';
import LoyaltyTenderPanel from './payment/LoyaltyTenderPanel';
import PayLaterTenderPanel from './payment/PayLaterTenderPanel';
import GiftCardPayment from '@/features/gift-cards/GiftCardPayment';
import PaymentModalCustomerBadge from './components/PaymentModalCustomerBadge';
import { distributeEvenly } from './payment/splitDistribution';
import { buildCompletedSaleReceipt, paperDateLine } from './payment/completedSale';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import type { PaymentModalProps } from './payment/types';
import { classifyRetry, plainErrorMessage, rejectionText } from '@/utils/app-error';
import { getCustomerReceivablesSummaryScoped, createReceivableScoped, type CustomerReceivablesSummary } from '@/api/receivables';
import './PaymentModal.css';

import type { GatewayStatus, PaymentMethod } from '@/api/types/payment';
export type { PaymentMethod };

/**
 * The Fluent message that carries each tender's visible name. TOTAL over
 * `PaymentMethod` on purpose: this lookup was a nested ternary in the method
 * strip whose ELSE-BRANCH was `payment-method-credit`, so a 5th `TENDER_RAILS`
 * row (say `ewallet`) compiled clean, left every `input[name=payment-method]`
 * value assertion green, and put a tab LABELED Credit in front of the cashier
 * that tendered an e-wallet (Correctness review of 994c0e364, then
 * PaymentModal.tsx:2200 -- the one place the derivation was not self-checking).
 * A Record keyed by the union cannot stay silent about a new member: widen the
 * union, or widen `TenderMethod`/`TENDER_RAILS` under it, and `tsc` fails at
 * THIS declaration instead of at the register.
 *
 * Every entry names the key that renders TODAY -- none is new, none renamed.
 * `other` and `open_bill` are mapped because they are `PaymentMethod`s too, not
 * because they are strip tabs: `other` shows its name through the
 * `payment-other-placeholder` attributes and `open_bill` is fixed markup after
 * the strip. Do not fold either into `visibleMethods()`, and do not add a
 * member to the union without adding its id here.
 */
const PAYMENT_METHOD_MESSAGE_IDS: Record<PaymentMethod, string> = {
  cash: 'payment-method-cash',
  card: 'payment-method-card',
  card_debit: 'payment-method-card-debit',
  card_credit: 'payment-method-card-credit',
  qris_manual: 'payment-method-qris-manual',
  qris: 'payment-method-qris',
  bank_transfer: 'payment-method-bank-transfer',
  ewallet: 'payment-method-ewallet',
  open_bill: 'payment-open-bill',
  credit: 'payment-method-credit',
  pay_later: 'payment-method-pay-later',
  gift_card: 'payment-method-gift-card',
  other: 'payment-other-placeholder',
};

// PaymentModalProps moved to ./payment/types (slice S1 of the contract-first
// extraction campaign: one shared module for the frozen top-level contract plus the
// narrowed sub-component types the later slices add). Re-exported here so a future
// `import type { PaymentModalProps } from '.../PaymentModal'` still resolves.
export type { PaymentModalProps };

/** Payment processing modal — method selection (cash, card, QRIS, open bill, credit), split tender, customer/loyalty, multi-currency, and change calculation. */

type AddToast = ReturnType<typeof useToast>['addToast'];
type L10nRef = { current: ReactLocalization };
type SaleResult = Awaited<ReturnType<typeof completeSaleScoped>>;
type CompletedSale = Awaited<ReturnType<typeof getSaleScoped>>;
type PaymentRails = ReturnType<typeof useLocalPaymentRails>['rails'];
type MarketProfile = ReturnType<typeof useActiveMarketProfile>['profile'];
type SplitRows = ReturnType<typeof useSplitTenderState>['splits'];
type TenderSnapshot = {
  tipMinor: number;
  serviceChargeMinor: number;
  baseCurrency?: string;
  baseTotalMinor?: number;
  tenderRateMillionths?: number;
};
interface SerialNumberArgsForParams {
  serialNumbers: Record<string, string> | undefined;
  lineItems: CartLine[];
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function serialNumberArgsFor({ serialNumbers, lineItems }: SerialNumberArgsForParams): SerialNumberArg[] | undefined {
  if (!serialNumbers) return undefined;
  return Object.entries(serialNumbers)
    .filter(([_, s]) => s.trim().length > 0)
    .map(([lineId, serial]) => {
      const line = lineItems.find((l) => String(l.id) === lineId);
      return { sku: String(line?.sku ?? lineId), serial };
    });
}
interface CreatePaymentCartParams {
  sessionToken: string | undefined;
  cartCurrency: string;
  discountPercent: number;
  discountLabel: string | undefined;
  lineItemsInCartCurrency: CartLine[];
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function createPaymentCart({
  sessionToken,
  cartCurrency,
  discountPercent,
  discountLabel,
  lineItemsInCartCurrency,
}: CreatePaymentCartParams): Promise<string> {
  const { cartId } = await startSaleScoped(sessionToken!, { currency: cartCurrency });

  if (discountPercent > 0) {
    const scopedArgs: SetCartDiscountScopedArgs = { cartId, percent: discountPercent };
    if (discountLabel) scopedArgs.label = discountLabel;
    await setCartDiscountScoped(sessionToken!, scopedArgs);
  }

  for (const line of lineItemsInCartCurrency) {
    const lineArgs = {
      cartId,
      sku: line.sku,
      qty: line.qty,
      unitPriceMinor: line.unit_price.minor_units,
      // FRONTEND-03: carry the line's own currency across IPC so the
      // backend can reject a mismatch instead of silently re-stamping
      // it to the cart currency.
      unitPriceCurrency: line.unit_price.currency,
      // Restaurant coursing: carry the assignment so `sale_lines.course`
      // reaches the KDS fan-out. Normalized backend-side.
      ...(line.courseId ? { course: line.courseId } : {}),
      ...((line.modifiers && line.modifiers.length > 0) || (line.note && line.note.trim())
        ? {
            modifiersJson: JSON.stringify([
              ...(line.modifiers ?? []).map((m) => ({
                name: m.groupName,
                choice: m.modifierName,
                price_minor: m.priceMinor,
              })),
              ...(line.note && line.note.trim()
                ? [{ name: 'Note', choice: line.note.trim(), price_minor: 0 }]
                : []),
            ]),
          }
        : {}),
      ...(line.note ? { note: line.note } : {}),
    };
    await addLineScoped(sessionToken!, lineArgs);
  }
  return cartId;
}

interface ClaimTableAndRunKdsParams {
  sessionToken: string | undefined;
  tableNumber: string | undefined;
  orderType: 'dine_in' | 'takeaway' | 'delivery';
  saleId: string;
  addToast: AddToast;
  l10nRef: L10nRef;
  loadKdsOrders: (
    saleId: string,
    opts: { sessionToken: string | null | undefined; onError: (e: unknown) => void },
  ) => Promise<KdsOrder[]>;
  printKitchenChits: (orders: Array<{ id: string }>) => Promise<void>;
  publishFiredCourses: (
    saleId: string,
    orders: { display_number: number | null }[],
  ) => Promise<void>;
  onKdsFailure: () => void;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function claimTableAndRunKds({
  sessionToken,
  tableNumber,
  orderType,
  saleId,
  addToast,
  l10nRef,
  loadKdsOrders,
  printKitchenChits,
  publishFiredCourses,
  onKdsFailure,
}: ClaimTableAndRunKdsParams): Promise<void> {
  try {
    // ⚠️ DINE-IN ONLY. The cart panel renders the Table number field for the
    // restaurant POS on EVERY order type (the `showTableNumberSetting || activeWorkspace ===
  // 'restaurant-pos'` gate on CartPanel's context row — table capture
    // "does not depend on a setting"), so ringing up a TAKEAWAY with a number
    // left in that field used to claim a real table for the sale: measured live
    // as `assign_table_order_scoped { tableId: 'table-01', … }`, after which
    // PosScreen's release path frees that table on completion. A takeaway has no
    // table, so claiming one corrupts the floor plan. Pinned by
    // PaymentModalSaleFlow's takeaway/delivery case. (The QRIS/terminal path
    // below carries the same guard.)
    if (sessionToken && tableNumber && orderType === 'dine_in') {
      try {
        const tbls = await listTablesScoped(sessionToken);
        const bareInput = bareTableNumber(tableNumber);
        let match = tbls.find(
          (t) =>
            t.id === tableNumber ||
            t.name === tableNumber ||
            (bareTableNumber(t.name) === bareInput && bareInput !== ''),
        );
        if (!match && bareInput !== '') {
          try {
            match = await createTableScoped(sessionToken, {
              id: '',
              name: `Table ${bareInput}`,
              capacity: 4,
              pos_x: 10,
              pos_y: 10,
              shape: 'square',
              width: 12,
              height: 12,
              status: 'available',
              active_sale_id: null,
              section: 'Main Area',
              active: true,
              sort_order: tbls.length + 1,
              created_at: '',
              updated_at: '',
            });
          } catch (createErr) {
            console.warn('Auto-create table failed', createErr);
            // Rethrow into the outer catch: a failed auto-create leaves `match`
            // null, the assignment never runs, and without this the floor plan
            // stays AVAILABLE with no toast at all (Staff hold tables:assign but
            // not tables:create, so create_table_scoped rejects with PermissionDenied).
            throw createErr;
          }
        }
        if (match) {
          await assignTableOrderScoped(sessionToken, match.id, saleId);
        }
      } catch (tableErr) {
        // Non-fatal, but NOT silent. The sale is already complete, so this must not
        // throw — but the table was never claimed, and nothing re-reads it: the floor
        // plan keeps showing the table AVAILABLE while a party is sitting at it, so
        // the next waiter can seat someone there. Only the cashier can fix that.
        // Measured: with the console.warn only, a rejected assign_table_order_scoped
        // left the operator with an empty toast area. Same rule the sibling chit
        // catches follow (round 36).
        console.warn('assignTableOrderScoped failed', tableErr);
        addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-table-assign-failed'), type: 'warning' });
      }
    }
    // A .catch, NOT an awaited bare call. This sits inside the table-claim `try`
    // above, and a rejected create_kds_order_from_sale_scoped is handled by THAT
    // catch, which only reports the table assignment. Measured in
    // PaymentModalSaleFlow: 'orders is not iterable' surfaced as
    // 'createKdsOrderFromSale failed' with NO order in hand, so the kitchen was
    // never told and the toast named the wrong subsystem. Null-ish is treated as
    // 'no orders' — the chit loop and publishFiredCourses both iterate.
    const orders = await loadKdsOrders(saleId, {
      sessionToken,
      onError: (kdsErr) => {
        console.error('createKdsOrderFromSale failed', kdsErr);
        addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-kds-failed'), type: 'warning' });
      },
    });
    // F20: the Auto-Print KOT switch. Until this round
    // `restaurant.auto_print_kitchen` was written by the settings screen and read
    // by nothing, and `printKdsChitScoped` had no caller anywhere under ui/src —
    // so the switch promised a behaviour the app never performed. The ORDER is
    // created regardless (the Kitchen Display and the course publish need it);
    // only the paper is optional.
    //
    // Non-blocking per order: a printer that is offline must not suppress the
    // remaining tickets, nor let the caller's catch below skip
    // `publishFiredCourses` for a purely cosmetic failure.
    await printKitchenChits(orders);
    await publishFiredCourses(saleId, orders);
  } catch (kdsErr) {
    // KDS may not be configured — but a swallowed failure here meant a
    // paid sale silently produced NO kitchen ticket (retried zoned
    // checkouts hit the UNIQUE guard). The cashier must know to call
    // the kitchen; the sale itself is already committed.
    console.error('createKdsOrderFromSale failed', kdsErr);
    onKdsFailure();
  }
}

interface ToastStockWarningsParams {
  saleResult: SaleResult;
  addToast: AddToast;
  l10nRef: L10nRef;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function toastStockWarnings({ saleResult, addToast, l10nRef }: ToastStockWarningsParams): void {
  // ── Stock warning toasts (informational only, sale already complete) ──
  if (saleResult.stockWarnings && saleResult.stockWarnings.length > 0) {
    for (const w of saleResult.stockWarnings) {
      addToast({
        message: requiredLocalized(l10nRef.current, 'payment-toast-stock-warning', {
          product: w.productName,
          requested: w.requestedQty,
          available: w.qtyAvailable,
        }),
        type: 'warning',
      });
    }
  }
}

interface RedeemLoyaltyIfNeededParams {
  loyaltyAccount: LoyaltyAccountWithDetails | null;
  redeemPoints: boolean;
  loyaltyDiscount: bigint;
  selectedCustomer: CustomerDto | null;
  sessionToken: string | undefined;
  saleId: string;
  onRedeemFailure: () => void;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function redeemLoyaltyIfNeeded({
  loyaltyAccount,
  redeemPoints,
  loyaltyDiscount,
  selectedCustomer,
  sessionToken,
  saleId,
  onRedeemFailure,
}: RedeemLoyaltyIfNeededParams): Promise<void> {
  if (loyaltyAccount && redeemPoints && loyaltyDiscount > 0n) {
    try {
      if (selectedCustomer?.id) {
        if (sessionToken) {
          await redeemLoyaltyPoints(
            sessionToken,
            selectedCustomer.id,
            Number(loyaltyDiscount),
            saleId,
          );
        }
      }
    } catch (redeemErr) {
      // Non-blocking for the SALE — the payment already succeeded and rolling it back
      // is worse — but it must not be silent. See the direct-checkout path's copy of
      // this block below for the stakes: the customer's total was reduced by
      // `loyaltyDiscount`, so a failed redemption gives away that discount while
      // the points stay in the account, a money leak the cashier has to settle by
      // hand. Identical code, identical consequence — same fix.
      console.error('redeemLoyaltyPoints failed', redeemErr);
      onRedeemFailure();
    }
  }
}

interface FinalizeCompletedSaleParams {
  sessionToken: string | undefined;
  saleId: string;
  voidOnFinalizeFailure: boolean;
  addToast: AddToast;
  l10nRef: L10nRef;
  onFinalizeFailure: () => void;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function finalizeCompletedSale({
  sessionToken,
  saleId,
  voidOnFinalizeFailure,
  addToast,
  l10nRef,
  onFinalizeFailure,
}: FinalizeCompletedSaleParams): Promise<void> {
  // ADR-20: Finalize the pending sale after QR confirmation
  if (sessionToken) {
    try {
      await finalizeSale(sessionToken, saleId);
    } catch (finalizeErr) {
      // The backend cause arrives in English and cannot be localized here, so it
      // is LOGGED rather than shown: the cashier needs the instruction, and the
      // diagnostic belongs in the console where support can read it.
      console.error('finalizeSale failed', saleId, finalizeErr);
      onFinalizeFailure();
      if (voidOnFinalizeFailure) {
        try {
          await voidPendingSale(sessionToken, saleId);
        } catch (voidErr) {
          console.error('voidPendingSale failed', saleId, voidErr);
          addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-void-failed'), type: 'error' });
        }
      }
      throw finalizeErr;
    }
  }
}

// Parse PartialStockResult from Tauri error messages
// skipcq: JS-0067 -- ES module scope, not the global scope
function tryParsePartialStockResult(msg: string): PartialStockResult | null {
  try {
    // Tauri wraps AppError with prefix; try to find JSON in the message
    const jsonStart = msg.indexOf('{');
    if (jsonStart < 0) return null;
    const jsonStr = msg.substring(jsonStart);
    const parsed = JSON.parse(jsonStr);
    if (parsed && parsed.requiresResolution && Array.isArray(parsed.shortfalls)) {
      return parsed as PartialStockResult;
    }
    return null;
  } catch {
    return null;
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function isChargeRateMissing(
  cartCurrency: string,
  totalCurrency: string,
  effectiveRateInfo: ReturnType<typeof useMultiCurrency>['effectiveRateInfo'],
): boolean {
  return cartCurrency !== totalCurrency && !effectiveRateInfo;
}
interface MethodAfterRailChangeParams {
  cashOffered: boolean;
  cardOffered: boolean;
  creditOffered: boolean;
  qrisOffered: boolean;
  method: PaymentMethod;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function methodAfterRailChange({
  cashOffered,
  cardOffered,
  creditOffered,
  qrisOffered,
  method,
}: MethodAfterRailChangeParams): PaymentMethod | null {
  if (!cashOffered && !cardOffered) {
    // Both are gone. Fall back to whichever wired rail is still on, and cash
    // is universal only in the no-row sense — with BOTH rows explicitly
    // disabled there is no universal default left to assume.
    const fallback: PaymentMethod = creditOffered
      ? 'credit'
      : qrisOffered
        ? 'qris'
        : 'open_bill';
    return method === 'cash' || method === 'card' ? fallback : null;
  }
  if (!cashOffered && method === 'cash') return cardOffered ? 'card' : 'qris';
  if (!cardOffered && method === 'card') return cashOffered ? 'cash' : 'qris';
  return null;
}
interface CanCompletePaymentParams {
  rateUnknown: boolean;
  chargeRateMissing: boolean;
  pointsBlock: boolean;
  splitMode: boolean;
  splitComplete: boolean;
  hasUnnumberedGiftCardSplit: boolean;
  method: PaymentMethod;
  otherLabel: string;
  customerName: string;
  orderType: 'dine_in' | 'takeaway' | 'delivery';
  tableNumber: string | undefined;
  creditOffered: boolean;
  creditSettings: CreditSettingsDto | null;
  totalMinorUnits: number;
  isRestaurantPos: boolean;
  payLaterOffered: boolean;
  hasSelectedCustomer: boolean;
  sufficient: boolean;
  cashOffered: boolean;
  qrReference: string;
  cardOffered: boolean;
  edcTerminalFailed: boolean;
  giftCardApplied: { cardNumber: string; amountMinor: number } | null;
  effectiveTotalInCartCurrency: number;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function payLaterCanComplete(args: CanCompletePaymentParams): boolean {
  if (args.isRestaurantPos || !args.payLaterOffered) return false;
  if (!args.hasSelectedCustomer) return false;
  return true;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function creditCanComplete(args: CanCompletePaymentParams): boolean {
  if (!args.customerName.trim().length) return false;
  if (!args.creditOffered) return false;
  if (args.creditSettings?.enabled === false) return false;
  if (args.creditSettings && args.creditSettings.maxLimitMinor > 0 && args.totalMinorUnits > args.creditSettings.maxLimitMinor) {
    return false;
  }
  return true;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function cardCanComplete(args: CanCompletePaymentParams): boolean {
  // A failed card-terminal attempt blocks Complete UNTIL the cashier retries or
  // leaves the method. Without this, Complete stayed armed after the terminal
  // declined and settled the sale as CARD with no money taken — measured live:
  // "Card payment failed" toast, method still card, Complete still enabled, and
  // a receipt recording CARD Rp 45.000.
  //
  // Deliberately NOT "method === 'card' is never completable": card is also a
  // manual tender for a payment taken on another machine, and that path is
  // intended (see the "keeps manual card" test). The gate keys on the EVIDENCE
  // of a failure, so a cashier recording an off-POS card payment still can.
  // F23 (closed 2026-10-14): the card TAB is now rail-gated on the core
  // `card` rail, so a switched-off rail cannot be tendered here either. This keeps
  // the typed comparison effective for both state flags.
  if (!args.cardOffered) return false;
  if (args.edcTerminalFailed) return false;
  return true;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function openBillCanComplete(args: CanCompletePaymentParams): boolean {
  // ⚠️ The table arm is DINE-IN ONLY. It was unconditional, so on a takeaway a
  // stray table number alone armed Complete — and since 795fc18d4 the payload
  // no longer carries that table (correctly), leaving a tab with NO name and
  // NO table: `heldCartLabel` falls back to "Open Bill #<timestamp>" and the
  // cashier cannot tell whose bill it is. That fix made the record honest and
  // this path anonymous, so the gate has to require something the tab can
  // actually be identified by. A customer name still works on any order type.
  if (args.customerName.trim().length > 0) return true;
  return args.orderType === 'dine_in' && args.tableNumber != null && args.tableNumber.trim().length > 0;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function giftCardCanComplete(args: CanCompletePaymentParams): boolean {
  return (
    args.giftCardApplied !== null &&
    args.giftCardApplied.amountMinor >= Number(args.effectiveTotalInCartCurrency)
  );
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function tenderCanComplete(args: CanCompletePaymentParams): boolean {
  // F23 (closed 2026-10-14): a switch-off core rail cannot be tendered even
  // if a stale selection survives — the guard is the backstop behind the filter
  // and the reset effect, and it is what makes the withholding actual.
  if (args.method === 'cash') return args.sufficient && args.cashOffered;
  if (args.method === 'qris') return args.qrReference.length > 0;
  if (args.method === 'card') return cardCanComplete(args);
  if (args.method === 'gift_card') return giftCardCanComplete(args);
  return true;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function canCompletePayment(args: CanCompletePaymentParams): boolean {
  const { method } = args;
  // CUR-02: settling in a charge currency records `tender_rate_millionths`
  // against the sale. With the rate read failed we do not know that number,
  // and the backend does not refuse the write (both `complete_sale*` paths in
  // crates/kasirmu-bridge/src/pos/checkout.rs assign the three CUR-02 fields straight
  // from the args, `sale.base_currency` / `base_total_minor` / `tender_rate_millionths`).
  // So the sale would be recorded with no rate at all while the total silently carried
  // the charge currency’s label. Refuse here instead: the operator retries or picks
  // the store’s own currency.
  if (args.rateUnknown) return false;
  // MONEY-25: no rate at all is the same refusal as a failed read — the numbers
  // below are the base integers wearing the charge currency's label.
  if (args.chargeRateMissing) return false;
  // LOYALTY-TENDER-NOT-IN-SALE-01: see the pointsBlock memo in the component -
  // the payload this settle would send cannot be recorded, so Complete stays off.
  if (args.pointsBlock) return false;
  if (args.splitMode) {
    // ADR-82: a gift-card tender with no card number names nothing the
    // settlement can debit, and the backend refuses it (sales_checkout.rs
    // requires the card in `gateway_reference`). Refuse at the gate so the
    // cashier is never sent into a completion that can only fail.
    if (args.hasUnnumberedGiftCardSplit) return false;
    return args.splitComplete;
  }
  if (method === 'other' && !args.otherLabel.trim()) return false;
  if (method === 'open_bill') return openBillCanComplete(args);
  if (method === 'credit') return creditCanComplete(args);
  if (method === 'pay_later') return payLaterCanComplete(args);
  return tenderCanComplete(args);
}
interface BuildOpenBillCartDataParams {
  lineItems: CartLine[];
  discountPercent: number;
  discountLabel: string | undefined;
  tipPercent: number;
  serviceChargeEnabled: boolean;
  serviceChargePercent: number;
  cartTaxMinor: number;
  trimmedTable: string;
  trimmedName: string;
  orderType: 'dine_in' | 'takeaway' | 'delivery';
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function buildOpenBillCartData({
  lineItems,
  discountPercent,
  discountLabel,
  tipPercent,
  serviceChargeEnabled,
  serviceChargePercent,
  cartTaxMinor,
  trimmedTable,
  trimmedName,
  orderType,
}: BuildOpenBillCartDataParams): string {
  return JSON.stringify({
    lines: lineItems.map((l) => ({
      sku: l.sku,
      name: l.name,
      qty: l.qty,
      unit_price: l.unit_price,
      // Restaurant coursing: an open bill resumes through the same
      // checkout push, so the assignment must survive the hold.
      ...(l.courseId ? { courseId: l.courseId } : {}),
      ...(l.coursingStatus ? { coursingStatus: l.coursingStatus } : {}),
      ...(l.modifiers && l.modifiers.length > 0 ? { modifiers: l.modifiers } : {}),
      ...(l.note ? { note: l.note } : {}),
      ...(typeof l.dispatchedQty === 'number' ? { dispatchedQty: l.dispatchedQty } : {}),
    })),
    discountPercent,
    discountLabel,
    // THE CHARGES THE TAB WAS TOTALLED WITH. `total_minor` below includes the
    // tip and service charge (it is built from `total`), but the record a tab
    // resumes from is `cart_data`'s PERCENTS: usePosHeldCarts.ts:441-443, :462-464 only
    // re-arms `tipPercent`/`serviceChargeEnabled`/`serviceChargePercent`, and
    // recomputes the amounts from them. Writing the amounts here would have
    // looked right and replayed nothing. Same three keys, same conditional
    // shape, as PosScreen's own hold payload (PosScreen.tsx:1531-1536).
    ...(tipPercent > 0 ? { tipPercent } : {}),
    serviceChargeEnabled,
    ...(serviceChargePercent > 0 ? { serviceChargePercent } : {}),
    // The exclusive tax already inside `total.minor_units` below. It is stamped
    // because the resume path can only rebuild tax from the LINES, and the store's
    // rate is not in cart_data — without this the floor-plan bill either omits the
    // tax row or invents one from a difference it cannot attribute.
    ...(cartTaxMinor > 0 ? { includedTaxMinor: cartTaxMinor } : {}),
    ...(trimmedTable ? { tableNumber: trimmedTable } : {}),
    ...(trimmedName ? { customerName: trimmedName } : {}),
    orderType,
  });
}

interface CompleteOpenBillParams extends Omit<BuildOpenBillCartDataParams, 'trimmedTable' | 'trimmedName'> {
  customerName: string;
  tableNumber: string | undefined;
  total: Money;
  sessionToken: string | undefined;
  deductionLocationId: string | null | undefined;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function completeOpenBill(args: CompleteOpenBillParams): Promise<void> {
  const { customerName, orderType, tableNumber, lineItems, total, sessionToken, deductionLocationId } = args;
  const trimmedName = customerName.trim();
  // ⚠️ DINE-IN ONLY, the same guard the table CLAIM (206462b4d) and RELEASE
  // (035d1d01b) had to gain. The cart panel renders the Table field for the
  // restaurant POS on every order type (the same context-row gate as above), so a stray
  // number there reached this path and was written into the saved cart_data
  // AND the tab's label. Measured: a takeaway tab persisted
  // `{"discountPercent":0,"tableNumber":"T99","orderType":"takeaway"}` — a
  // record that contradicts itself, and the label outlives the screen.
  // An open bill is a table's running tab; a takeaway has no table.
  const trimmedTable = orderType === 'dine_in' ? (tableNumber ?? '').trim() : '';
  const cartData = buildOpenBillCartData({ ...args, trimmedTable, trimmedName });
  // `heldCartLabel`, not a hand-built ternary: the stored table names already
  // read "Table 12" (see utils/tableLabel.ts), so interpolating the raw value
  // persisted the tab as "Table Table 12" — and unlike the badge this string is
  // SAVED, so the doubling outlived the screen.
  const label =
    heldCartLabel(trimmedTable, trimmedName) ?? `Open Bill #${Date.now()}`;

  await holdCartScoped(sessionToken!, {
    label,
    cart_data: cartData,
    item_count: lineItems.length,
    total_minor: total.minor_units,
    currency: total.currency,
    bill_type: 'open_bill',
    // Same doubling as the label above, in the customer field: the stored name
    // already reads "Table 12", so this wrote "Table Table 12" into the bill's
    // customer_name.
    customer_name: trimmedName || (trimmedTable ? `Table ${bareTableNumber(trimmedTable)}` : ''),
    ...(deductionLocationId ? { deduction_location_id: deductionLocationId } : {}),
  });
}

interface KickCashDrawerIfNeededParams {
  method: PaymentMethod;
  splitMode: boolean;
  splits: SplitRows;
  sessionToken: string | undefined;
  paymentRails: PaymentRails;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function kickCashDrawerIfNeeded({
  method,
  splitMode,
  splits,
  sessionToken,
  paymentRails,
}: KickCashDrawerIfNeededParams): Promise<void> {
  // Auto-kick cash drawer on cash tenders (ADR #7 scoped)
  //
  // F18: the operator's "Automatic Cash Drawer" switch
  // (`RestaurantPaymentsScreen.tsx:690-699`) persists `autoKick` on the cash rail's
  // parameters, and this site ignored it — so switching the toggle OFF still popped
  // the drawer on every cash tender. The default is TRUE, which is what every store
  // that predates the toggle already gets; a false default would silently disable
  // the kick everywhere.
  const hasCashTender = method === 'cash' || (splitMode && splits.some((s) => s.method === 'cash'));
  const autoKickDrawer = railParam(paymentRails, 'cash', 'autoKick', true);
  if (sessionToken && hasCashTender && autoKickDrawer) {
    try {
      await openCashDrawerScoped(sessionToken);
    } catch (drawerErr) {
      // Cash drawer kick failure is non-blocking (printer offline / no drawer attached)
      console.warn('Cash drawer auto-kick failed', drawerErr);
    }
  }
}

interface CreateReceivableIfPayLaterParams {
  sessionToken: string | undefined;
  method: PaymentMethod;
  selectedCustomer: CustomerDto | null;
  saleId: string;
  total: Money;
  completedSale: CompletedSale;
  addToast: AddToast;
  l10nRef: L10nRef;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function createReceivableIfPayLater({
  sessionToken,
  method,
  selectedCustomer,
  saleId,
  total,
  completedSale,
  addToast,
  l10nRef,
}: CreateReceivableIfPayLaterParams): Promise<void> {
    if (sessionToken && method === 'pay_later' && selectedCustomer) {
      try {
        await createReceivableScoped(sessionToken, {
          customerId: selectedCustomer.id,
          saleId: saleId,
          amount: total,
          source: 'pos',
          reference: completedSale?.displayCode ?? `SALE-${saleId}`,
        });
      } catch (receivableErr) {
        console.error('createReceivableScoped failed', saleId, receivableErr);
        addToast({
          message: requiredLocalized(l10nRef.current, 'payment-toast-receivable-failed'),
          type: 'warning',
        });
      }
    }
}

interface RecordDirectReceiptParams {
  sessionToken: string | undefined;
  saleResult: SaleResult;
  method: PaymentMethod;
  selectedCustomer: CustomerDto | null;
  total: Money;
  lineItemsInCartCurrency: CartLine[];
  cartCurrency: string;
  cartTaxExclusive: boolean;
  effectiveTotalInCartCurrency: number;
  storeTz: string | null;
  numLocale: string;
  paymentSplits: PaymentSplitArg[] | undefined;
  methodLabel: string;
  change: Money | null;
  tableNumber: string | undefined;
  activeMarketProfile: MarketProfile;
  customerName: string;
  customerReceivablesSummary: CustomerReceivablesSummary | null;
  setCompletedSaleId: React.Dispatch<React.SetStateAction<string | null>>;
  setReceiptArgs: React.Dispatch<React.SetStateAction<PrintSalesReceiptArgs | null>>;
  addToast: AddToast;
  l10n: ReactLocalization;
  l10nRef: L10nRef;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function recordDirectReceipt({
  sessionToken,
  saleResult,
  method,
  selectedCustomer,
  total,
  lineItemsInCartCurrency,
  cartCurrency,
  cartTaxExclusive,
  effectiveTotalInCartCurrency,
  storeTz,
  numLocale,
  paymentSplits,
  methodLabel,
  change,
  tableNumber,
  activeMarketProfile,
  customerName,
  customerReceivablesSummary,
  setCompletedSaleId,
  setReceiptArgs,
  addToast,
  l10n,
  l10nRef,
}: RecordDirectReceiptParams): Promise<void> {
  try {
    // ADR #7: read the sale back from the same store completeSaleScoped just wrote it to.
    // The value feeds the receipt preview, so an ambient read here showed a customer a
    // total fetched from a different store than the one they had just paid into.
    const completedSale = sessionToken
      ? await getSaleScoped(sessionToken, saleResult.saleId)
      : await Promise.reject(new Error('sales read unavailable: no session token'));

    setCompletedSaleId(saleResult.saleId);

      await createReceivableIfPayLater({
        sessionToken,
        method,
        selectedCustomer,
        saleId: saleResult.saleId,
        total,
        completedSale,
        addToast,
        l10nRef,
      });
    const receiptData = buildCompletedSaleReceipt({
      saleId: saleResult.saleId,
      saleTotal: saleResult.total,
      completedSale,
      cartLines: lineItemsInCartCurrency,
      cartCurrency,
      taxExclusive: cartTaxExclusive,
      fallbackTotalMinor: effectiveTotalInCartCurrency,
      storeTz,
      locale: numLocale,
      // Differs from the gateway site on purpose: split mode prints one row
      // per tender; a lone cash tender prints its real change.
      //
      // `change: null` in the split arm is CORRECT and not an omission: a
      // split cannot produce change at all. `splitComplete` requires the rows
      // to sum to the payable EXACTLY (useTenderMath.ts:184,
      // `splitTotals.remaining !== 0n`), so no single row can exceed it and
      // there is never a surplus to hand back. Change is only reachable on the
      // lone-cash path below, where the tender may exceed the total.
      //
      // This comment used to read "a single cash tender prints with its real
      // change", which described behaviour the split arm cannot have — a
      // cash row inside a split exists, but it is always exact, so a reader
      // who trusted the old wording would go looking for a missing
      // change computation that was never supposed to be here.
      payments: paymentSplits
        ? paymentSplits.map((ps) => ({
            method: ps.method,
            amount: { minorUnits: ps.amountMinor, currency: cartCurrency },
            change: null,
          }))
        : [
            {
              method: methodLabel,
              amount: { minorUnits: effectiveTotalInCartCurrency, currency: cartCurrency },
              change: change
                ? { minorUnits: change.minor_units, currency: change.currency }
                : null,
            },
          ],
      tableNumber,
      marketProfile: activeMarketProfile,
      customerName: selectedCustomer?.name ?? (method === 'credit' && customerName.trim() ? customerName.trim() : undefined),
      customerPhone: selectedCustomer?.phone ?? undefined,
      // MONEY-26: the receipt prints ONE Money, so the figure has to be a sum
      // the app can justify (payment/outstanding.ts). The old expression added
      // the debt to `total.minor_units` — the BASE currency — while stamping the
      // sum with `cartCurrency`, and `?? 0` turned a missing summary into a
      // balance equal to this sale alone, understating the customer's debt.
      outstandingBalance:
        method === 'pay_later' && selectedCustomer
          ? (outstandingAfterSale(customerReceivablesSummary, total) ?? undefined)
          : undefined,
    });
    // Store receipt data for preview (user chooses to print or skip)
    setReceiptArgs(receiptData);
  } catch (receiptErr) {
    // Receipt/KDS may not be configured — non-blocking, so the sale must stand.
    //
    // But it must not be SILENT. This catch is why the defect fixed in
    // payment/completedSale.ts stayed hidden: the read-back came back short at
    // exactly one optional field, the builder threw on it, and this block ate the
    // error — so the modal fell to its no-receipt done branch and a cashier saw
    // "Sale Complete" with nothing to print and no signal that anything was wrong.
    // Measured on the tablet 2026-10-09: sale 01-01-261009-01-000007 committed
    // with no receipt preview and nothing in the console.
    //
    // The sale is already committed, so this cannot be fatal. It is logged and
    // surfaced as a warning instead, because "no receipt" is a real operator
    // problem (the customer is standing there) and never just noise.
    console.error('Receipt build/read-back failed; no receipt preview', receiptErr);
    addToast({
      message: requiredLocalized(l10n, 'payment-toast-receipt-unavailable'),
      type: 'warning',
    });
  }
}

interface HandleCompleteErrorParams {
  setShortfallResult: React.Dispatch<React.SetStateAction<PartialStockResult | null>>;
  classifyError: (err: unknown) => { message: string; retryable: boolean };
  setPaymentError: React.Dispatch<
    React.SetStateAction<{ message: string; retryable: boolean } | null>
  >;
  addToast: AddToast;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function handleCompleteError(err: unknown, {
  setShortfallResult,
  classifyError,
  setPaymentError,
  addToast,
}: HandleCompleteErrorParams): void {
  // Try to detect PartialStockResult from the backend error.
  //
  // `rejectionText`, NOT the shape this used to have: an instanceof check that
  // fell back to `String(err)` with a `.message` read. The backend sends AppError
  // as a plain tagged object (apps/mobile-tauri/src/error.rs:19-21), for which
  // instanceof is false and `String()` yields "[object Object]" — no "{" for the
  // parser below to find, so the shortfall dialog never opened on a device while
  // the unit test (which rejects with a real Error) stayed green. Measured on the
  // Redmi tablet.
  //
  // The old spelling is DESCRIBED, never quoted: errorPolicyCompliance.test.ts
  // matches raw-message reads line-by-line without stripping comments, so
  // quoting the expression here would itself be reported as a leak site. That
  // happened twice while writing this note.
  const errMsg = rejectionText(err);
  const parsed = tryParsePartialStockResult(errMsg);
  if (parsed) {
    setShortfallResult(parsed);
    return; // Don't show generic error — let the ShortfallDialog handle it
  }
  const classified = classifyError(err);
  setPaymentError(classified);
  if (!classified.retryable) {
    addToast({ message: classified.message, type: 'error' });
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function usePaymentModalChrome(sessionToken: string | undefined) {
  const { l10n } = useLocalization();
  const l10nRef = useRef(l10n);
  l10nRef.current = l10n;
  // PAPER-DATE-NOT-STORE-DAY-01: the receipt's date line is the STORE's trading day in
  // the operator locale, so both are threaded into buildCompletedSaleReceipt below.
  const storeTz = useStoreTimezone(sessionToken);
  const numLocale = Array.from((l10n.bundles ?? []) as Iterable<{ locales?: string[] }>)[0]?.locales?.[0] ?? 'en-US';
  const locale = useContext(LocaleContext)?.locale ?? 'en';
  const { addToast } = useToast();
  return { l10n, l10nRef, storeTz, numLocale, locale, addToast };
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function usePaymentCustomerSelection(
  selectedCustomerProp: CustomerDto | null | undefined,
  onCustomerChange: ((customer: CustomerDto | null) => void) | undefined,
) {
  const [selectedCustomer, setSelectedCustomer] = useState<CustomerDto | null>(selectedCustomerProp ?? null);
  const notifyCustomerChange = useCallback(
    (c: CustomerDto | null) => {
      setSelectedCustomer(c);
      onCustomerChange?.(c);
    },
    [onCustomerChange],
  );
  // The reset effect in the component must run ONLY when the modal opens (or the
  // charge currency changes) — NOT on every parent re-render. Consumers pass
  // onCustomerChange as an inline arrow, so notifyCustomerChange's identity
  // changes with every parent render; depending on it directly would re-run
  // the effect and wipe user input (e.g. the tendered amount) mid-payment.
  // Route through a ref so the effect body always calls the latest callback
  // while the effect itself stays stable (same pattern as l10nRef).
  const notifyCustomerChangeRef = useRef(notifyCustomerChange);
  notifyCustomerChangeRef.current = notifyCustomerChange;
  return { selectedCustomer, notifyCustomerChange, notifyCustomerChangeRef };
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function usePaymentAttemptId() {
// One id per checkout *attempt*, so the backend can make completion
// idempotent: a replay returns the receipt that already exists instead of
// ringing up a second sale.
//
// The lifetime is the attempt, not the mount. The sales host keeps this
// component mounted and merely toggles `open` (`{total && <PaymentModal
// open={showPayment} …/>}`), and the early `return null` on !open below is
// a render short-circuit — not an unmount — so refs survive Cancel →
// re-open. A mount-scoped id would therefore leak into the NEXT customer's
// checkout, and the backend would replay the previous basket's receipt for
// a different basket. The open-reset effect below re-mints on every open;
// within one attempt every submission still carries the same value: the
// first tap, the shortfall-resolution retry (the dialog renders inside
// this tree), and any re-tap after a lost response.
//
// Lazy init, not `useRef(crypto.randomUUID())`: the eager form evaluates on
// every render and discards the result, which reads as a bug waiting to be
// "fixed" by moving it into state — and re-minting per render would silently
// defeat the whole mechanism.
const attemptIdRef = useRef<string | null>(null);
if (attemptIdRef.current === null) {
  attemptIdRef.current = crypto.randomUUID();
}
  return attemptIdRef;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function usePaymentFeatureGates() {
  const { isEnabled } = useFeatures();
  const multiCurrency = isEnabled(FEATURES.MULTI_CURRENCY);
  // This modal is shared by both POS terminals, but an open bill is a Restaurant
  // POS concept: `list_open_bills_scoped` — its only reader — is reachable from
  // the restaurant terminal alone, and `hold_cart_scoped` now refuses
  // `bill_type: 'open_bill'` from any other workspace. Offering the tender to a
  // store-pos cashier would therefore produce a call the backend rejects, so the
  // method is gated here too rather than left to fail at checkout.
  //
  // Read through `useWorkspaceScope` (nullable, not `useWorkspace`) so a modal
  // rendered outside a provider hides the method instead of throwing — the same
  // fail-closed direction the backend takes.
  const workspaceScope = useWorkspaceScope();
  const isRestaurantPos = workspaceScope?.typeKey === 'restaurant-pos';
  // One read of the entitlement, shared by the FETCH and the render: an
  // unlicensed tenant must not spend a getLoyaltyAccount round-trip on a panel it
  // can never show. A named boolean rather than the call inline in the effect, so
  // the dep array holds a value (isEnabled's identity is not something an effect
  // should depend on).
  const loyaltyLicensed = isEnabled(FEATURES.LOYALTY_PROGRAM);
  const giftCardsLicensed = isEnabled(FEATURES.GIFT_CARDS);
  return { multiCurrency, isRestaurantPos, loyaltyLicensed, giftCardsLicensed };
}
interface UsePaymentDismissalParams {
  done: boolean;
  receiptArgs: PrintSalesReceiptArgs | null;
  changeDue: Money | null;
  animateLeave: (done: () => void) => void;
  onCompleteRef: { current: () => void };
  leaving: boolean;
  handleLeaveEnd: () => void;
  ms300: number;
  panelRef: React.RefObject<HTMLDivElement | null>;
  open: boolean;
  processing: boolean;
  showCustomerSearch: boolean;
  showQr: boolean;
  onClose: () => void;
  customerSearchPanelRef: React.RefObject<HTMLDivElement | null>;
  setShowCustomerSearch: React.Dispatch<React.SetStateAction<boolean>>;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function usePaymentDismissal({
  done,
  receiptArgs,
  changeDue,
  animateLeave,
  onCompleteRef,
  leaving,
  handleLeaveEnd,
  ms300,
  panelRef,
  open,
  processing,
  showCustomerSearch,
  showQr,
  onClose,
  customerSearchPanelRef,
  setShowCustomerSearch,
}: UsePaymentDismissalParams) {
useEffect(() => {
  if (!done || receiptArgs) return;
  const timer = setTimeout(() => {
    animateLeave(onCompleteRef.current);
  }, changeDue ? 3000 : 1500);
  return () => clearTimeout(timer);
}, [done, changeDue, animateLeave, receiptArgs, onCompleteRef]); // onComplete via ref — stable deps

// Auto-dismiss after leave animation completes
useEffect(() => {
  if (!leaving) return;
  const timer = setTimeout(handleLeaveEnd, ms300);
  return () => clearTimeout(timer);
}, [leaving, handleLeaveEnd, ms300]);

// ── Focus trap (Escape + Tab cycling) ─────────────────────
useFocusTrap(panelRef, open && !leaving && !processing && !done, () => {
  if (!showCustomerSearch && !showQr) animateLeave(onClose);
});

/**
 * Backdrop click closes the modal — the repo-wide overlay idiom
 * (Modal.tsx:84, SettingsPopup.tsx:101, and a dozen feature sheets).
 *
 * Guarded exactly like Escape above, because a backdrop click is the same
 * intent expressed with a pointer:
 *   - `processing`/`done`: a charge in flight must not be abandoned by a
 *     stray tap, and a completed sale is already past the point of closing;
 *   - `showQr`/`showCustomerSearch`: those are NESTED dialogs. Closing the
 *     payment modal underneath one would tear down the surface the operator is
 *     looking at, so the inner dialog owns the click until it is dismissed.
 */
const handleBackdropClick = useCallback(
  (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget) return;
    if (processing || done) return;
    if (showCustomerSearch || showQr) return;
    animateLeave(onClose);
  },
  [processing, done, showCustomerSearch, showQr, animateLeave, onClose],
);

// ── Focus trap for nested customer search modal ────────────
useFocusTrap(customerSearchPanelRef, showCustomerSearch, () => setShowCustomerSearch(false));
  return { handleBackdropClick };
}

type ShortfallCompleteResult = Parameters<StockShortfallDialogProps['onComplete']>[0];

interface BuildShortfallReceiptParams {
  result: ShortfallCompleteResult;
  completedSale: CompletedSale;
  effectiveTotalInCartCurrency: number;
  cartCurrency: string;
  storeTz: string | null;
  numLocale: string;
  paymentSplitsFromState: () => PaymentSplitArg[] | undefined;
  methodLabel: string;
  tableNumber: string | undefined;
  activeMarketProfile: MarketProfile;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function shortfallReceiptItems(completedSale: CompletedSale) {
  return (completedSale?.lines ?? []).map((line) => ({
  name: line.sku,
  quantity: line.qty,
  // RECEIPT-PRINTS-CATALOG-PRICE-01: print the price the customer
  // actually paid. An overridden line keeps its catalogue unit price
  // while its total carries the override, so the receipt printed
  // "1 x 1.000" beside a 100 total.
  unitPrice: {
    minorUnits: receiptUnitPriceMinor({
      qty: line.qty,
      unit_price_minor: line.unit_price.minor_units,
      total_minor: line.line_total.minor_units,
    }),
    currency: line.unit_price.currency,
  },
  totalPrice: { minorUnits: line.line_total.minor_units, currency: line.unit_price.currency },
  ...(line.tax_amount
    ? { taxAmount: { minorUnits: line.tax_amount.minor_units, currency: line.tax_amount.currency } }
    : {}),
  }));
}

interface ShortfallReceiptPaymentsParams {
  paymentSplitsFromState: () => PaymentSplitArg[] | undefined;
  cartCurrency: string;
  methodLabel: string;
  shortfallTotalMinor: number;
  shortfallCurrency: string;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
function shortfallReceiptPayments({
  paymentSplitsFromState,
  cartCurrency,
  methodLabel,
  shortfallTotalMinor,
  shortfallCurrency,
}: ShortfallReceiptPaymentsParams) {
  return paymentSplitsFromState()
      ? paymentSplitsFromState()!.map((ps) => ({
          method: ps.method,
          amount: { minorUnits: ps.amountMinor, currency: cartCurrency },
          change: null,
        }))
      : [
          {
            method: methodLabel,
            amount: { minorUnits: shortfallTotalMinor, currency: shortfallCurrency },
            change: null,
          },
      ];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function buildShortfallReceipt({
  result,
  completedSale,
  effectiveTotalInCartCurrency,
  cartCurrency,
  storeTz,
  numLocale,
  paymentSplitsFromState,
  methodLabel,
  tableNumber,
  activeMarketProfile,
}: BuildShortfallReceiptParams): PrintSalesReceiptArgs {
  const shortfallTotalMinor = result.total?.minor_units ?? completedSale?.total.minor_units ?? effectiveTotalInCartCurrency;
  const shortfallCurrency = result.total?.currency ?? completedSale?.total.currency ?? cartCurrency;
  return {
    // SHORTFALL-RECEIPT-DATE-DEVICE-ZONE-01: this path builds its own
    // PrintSalesReceiptArgs instead of calling the builders in
    // payment/completedSale.ts, so it also missed their store-calendar
    // date (rounds 95/96/97). A hardcoded en-US date on the DEVICE zone
    // put a statutory invoice on the wrong day for any store whose
    // midnight is not the machine's — storeTz null means UTC, never the
    // device (the same rule the three builders follow).
    date: paperDateLine(Date.now(), storeTz, numLocale),
    // Phase 4: print the frozen hierarchy code from the just-fetched
    // sale detail (SaleDetail.displayCode), not a synthetic
    // `SALE-<uuid>`. Legacy sales keep the fallback below.
    receiptNumber: completedSale?.displayCode ?? `SALE-${result.saleId}`,
    items: shortfallReceiptItems(completedSale),
    subtotal: completedSale
      ? { minorUnits: completedSale.subtotal.minor_units, currency: cartCurrency }
      : { minorUnits: shortfallTotalMinor, currency: shortfallCurrency },
    ...(completedSale && completedSale.taxTotal && completedSale.taxTotal.minor_units > 0
      ? { tax: { minorUnits: completedSale.taxTotal.minor_units, currency: cartCurrency } }
      : {}),
    total: { minorUnits: shortfallTotalMinor, currency: shortfallCurrency },
    payments: shortfallReceiptPayments({
      paymentSplitsFromState,
      cartCurrency,
      methodLabel,
      shortfallTotalMinor,
      shortfallCurrency,
    }),
    ...(tableNumber ? { tableNumber } : {}),
    ...(activeMarketProfile ? {
      taxIdLabel: activeMarketProfile.country_code === 'ID' ? 'NPWP' : activeMarketProfile.country_code === 'SG' ? 'GST Reg No' : 'Tax ID',
      taxRegime: activeMarketProfile.tax_regime !== 'NONE' ? activeMarketProfile.tax_regime : null,
    } : {}),
  };
}

interface HandleShortfallCompleteParams extends Omit<BuildShortfallReceiptParams, 'result' | 'completedSale'> {
  setShortfallResult: React.Dispatch<React.SetStateAction<PartialStockResult | null>>;
  setDone: React.Dispatch<React.SetStateAction<boolean>>;
  sessionToken: string | undefined;
  setCompletedSaleId: React.Dispatch<React.SetStateAction<string | null>>;
  setReceiptArgs: React.Dispatch<React.SetStateAction<PrintSalesReceiptArgs | null>>;
}
// skipcq: JS-0067 -- ES module scope, not the global scope
async function handleShortfallComplete(
  result: ShortfallCompleteResult,
  args: HandleShortfallCompleteParams,
): Promise<void> {
  const { setShortfallResult, setDone, sessionToken, setCompletedSaleId, setReceiptArgs } = args;
  setShortfallResult(null);
  if (!result?.saleId) {
    // No committed sale to describe — fall back to the old
    // bare completion (also keeps partially-mocked flows safe).
    setDone(true);
    return;
  }
  // Shortfall receipt parity: the retry committed a REAL sale,
  // so show the same print preview the normal path does. Items
  // come from the COMMITTED sale lines — resolutions may have
  // reduced quantities or substituted SKUs, the local cart no
  // longer describes what sold.
  try {
    // ADR #7, and the third site of this exact defect: the two receipt reads in
    // the component were converted by searching for the literal
    // `getSale(saleResult.saleId)`, which missed this one because the shortfall
    // dialog's callback names its parameter `result`. The unscoped get_sale door
    // is registered by neither shell (deleted 92240ba7e), so a session-free read
    // threw, the catch below swallowed it as "non-blocking", and the customer who
    // had just paid saw no receipt preview at all. No token still rejects the
    // same way.
    const completedSale = sessionToken
      ? await getSaleScoped(sessionToken, result.saleId)
      : await Promise.reject(new Error('sales read unavailable: no session token'));
    setCompletedSaleId(result.saleId);
    setReceiptArgs(buildShortfallReceipt({ ...args, result, completedSale }));
  } catch {
    // Receipt preview is non-blocking — mirrors the normal path.
  }
  setDone(true);
}
interface PaymentOverlayProps {
  leaving: boolean;
  handleBackdropClick: (e: React.MouseEvent<HTMLDivElement>) => void;
  paymentSwipe: ReturnType<typeof useSwipe>;
  children: React.ReactNode;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentOverlay({
  leaving,
  handleBackdropClick,
  paymentSwipe,
  children,
}: PaymentOverlayProps) {
  return (
    <>
      {/* The BACKDROP, not the dialog. role="presentation" because this element
          is a click target and nothing more: ARIA forbids a click handler on a
          non-interactive role, and naming it "dialog" made the backdrop the
          dialog while the modal panel inside was an unlabelled child. The role
          and the label now sit on .payment-modal below, which is the element
          the operator actually reads — the structure FastPINOverlay.tsx:524-539
          already uses for the same reason. */}
      <div
        className={`payment-overlay ${leaving ? 'payment-overlay--exit' : 'payment-overlay--enter'}`}
        role="presentation"
        onClick={handleBackdropClick}
        {...paymentSwipe}
      >
        {children}
      </div>
    </>
  );
}

interface PaymentQrAndEdcOverlaysProps {
  effectiveTotalMoney: Money;
  qrReference: string;
  showQr: boolean;
  setShowQr: React.Dispatch<React.SetStateAction<boolean>>;
  handleQrConfirmed: ReturnType<typeof useGatewayQr>['handleQrConfirmed'];
  manualQrString: string | null;
  autoQr: ReturnType<typeof useAutoQr>['autoQr'];
  handleAutoCancel: ReturnType<typeof useAutoQr>['handleAutoCancel'];
  handleAutoConfirmed: ReturnType<typeof useAutoQr>['handleAutoConfirmed'];
  handleAutoPoll: ReturnType<typeof useAutoQr>['handleAutoPoll'];
  handleAutoReissue: ReturnType<typeof useAutoQr>['handleAutoReissue'];
  edc: ReturnType<typeof useEdcTenderPhase>['edc'];
  handleTerminalDismiss: ReturnType<typeof useEdcTenderPhase>['handleTerminalDismiss'];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentQrAndEdcOverlays({
  effectiveTotalMoney,
  qrReference,
  showQr,
  setShowQr,
  handleQrConfirmed,
  manualQrString,
  autoQr,
  handleAutoCancel,
  handleAutoConfirmed,
  handleAutoPoll,
  handleAutoReissue,
  edc,
  handleTerminalDismiss,
}: PaymentQrAndEdcOverlaysProps) {
  const { l10n } = useLocalization();
  return (
    <>
  <QrisQrDisplay
    amount={effectiveTotalMoney.minor_units}
    currency={effectiveTotalMoney.currency}
    reference={qrReference}
    isOpen={showQr}
    onClose={() => setShowQr(false)}
    onPaymentConfirmed={handleQrConfirmed}
    {...(manualQrString ? { qrString: manualQrString } : {})}
  />

  {autoQr && (
    <QrisQrDisplay
      amount={effectiveTotalMoney.minor_units}
      currency={effectiveTotalMoney.currency}
      reference={autoQr.orderId}
      isOpen={true}
      onClose={handleAutoCancel}
      onPaymentConfirmed={handleAutoConfirmed}
      qrString={autoQr.qrString}
      pollSettled={handleAutoPoll}
      expiresInSeconds={autoQr.expiresIn}
      onReissue={handleAutoReissue}
    />
  )}

  {edc && (
    <div
      className="payment-edc-overlay"
      role={edc.phase === 'declined' ? 'alert' : 'status'}
      aria-live="polite"
    >
      <div className="payment-edc-panel">
        {edc.phase === 'declined' ? (
          <>
            <p className="payment-edc-declined-title">
              <Localized id="payment-edc-declined">
                <span>Card declined</span>
              </Localized>
            </p>
            {/* The reason is the terminal's own message — operator data,
                shown verbatim, not UI copy. */}
            {edc.reason && <p className="payment-edc-declined-reason">{edc.reason}</p>}
            <button
              type="button"
              className="payment-edc-btn payment-edc-btn--dismiss"
              aria-label={l10n.getString('payment-edc-dismiss')}
              onClick={handleTerminalDismiss}
            >
              <Localized id="payment-edc-dismiss">
                <span>Back to payment</span>
              </Localized>
            </button>
          </>
        ) : (
          <>
            <span className="payment-edc-spinner" aria-hidden="true" />
            <p className="payment-edc-waiting-text">
              {edc.phase === 'preflight' ? (
                <Localized id="payment-edc-preflight">
                  <span>Checking card terminal…</span>
                </Localized>
              ) : (
                <Localized id="payment-edc-waiting">
                  <span>Please tap, insert or swipe the card…</span>
                </Localized>
              )}
            </p>
          </>
        )}
      </div>
    </div>
  )}
    </>
  );
}

interface PaymentShortfallSectionProps {
  shortfallResult: PartialStockResult | null;
  lineItemsInCartCurrency: CartLine[];
  unpromotedTotalInCartCurrency: number;
  cartCurrency: string;
  tenderSnapshot: TenderSnapshot;
  promotionIds: string[] | undefined;
  storedMethod: string;
  method: PaymentMethod;
  splitMode: boolean;
  tenderedMinorInCartCurrency: number;
  paymentSplitsFromState: () => PaymentSplitArg[] | undefined;
  selectedCustomer: CustomerDto | null;
  customerName: string;
  serialNumberArgsFromState: () => SerialNumberArg[] | undefined;
  attemptId: string | undefined;
  discountPercent: number;
  discountLabel: string | undefined;
  setShortfallResult: React.Dispatch<React.SetStateAction<PartialStockResult | null>>;
  setDone: React.Dispatch<React.SetStateAction<boolean>>;
  sessionToken: string | undefined;
  setCompletedSaleId: React.Dispatch<React.SetStateAction<string | null>>;
  setReceiptArgs: React.Dispatch<React.SetStateAction<PrintSalesReceiptArgs | null>>;
  effectiveTotalInCartCurrency: number;
  storeTz: string | null;
  numLocale: string;
  methodLabel: string;
  tableNumber: string | undefined;
  activeMarketProfile: MarketProfile;
  addToast: AddToast;
  animateLeave: (done: () => void) => void;
  onClose: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentShortfallSection({
  shortfallResult,
  lineItemsInCartCurrency,
  unpromotedTotalInCartCurrency,
  cartCurrency,
  tenderSnapshot,
  promotionIds,
  storedMethod,
  method,
  splitMode,
  tenderedMinorInCartCurrency,
  paymentSplitsFromState,
  selectedCustomer,
  customerName,
  serialNumberArgsFromState,
  attemptId,
  discountPercent,
  discountLabel,
  setShortfallResult,
  setDone,
  sessionToken,
  setCompletedSaleId,
  setReceiptArgs,
  effectiveTotalInCartCurrency,
  storeTz,
  numLocale,
  methodLabel,
  tableNumber,
  activeMarketProfile,
  addToast,
  animateLeave,
  onClose,
}: PaymentShortfallSectionProps) {
  const { l10n } = useLocalization();
  if (!shortfallResult) return null;
  return (
    <StockShortfallDialog
      shortfallResult={shortfallResult}
      // FRONTEND-04: the retry must settle in the SAME currency the
      // first command used (cartCurrency, with converted lines) — not
      // the base currency — and forward the CUR-02 tender snapshot
      // (tip/service + base fields when converted) so the second
      // command records what the customer actually paid.
      cartLines={lineItemsInCartCurrency.map((l) => ({
        sku: l.sku,
        qty: l.qty,
        unitPriceMinor: l.unit_price.minor_units,
        // FRONTEND-03 follow-up: carry the line's own currency so the
        // backend can enforce it on reconstruction.
        unitPriceCurrency: l.unit_price.currency,
        // Restaurant coursing: the retry rebuilds the sale from these
        // lines, so carry the assignment or the retried sale loses it.
        ...(l.courseId ? { course: l.courseId } : {}),
      }))}
      // PROMO-3: the retry total must be the UNPROMOTED one — the
      // backend shortfall command re-applies the promotions itself
      // (reducing the sale total from this base), so the promoted
      // charge total would discount twice.
      totalMinor={unpromotedTotalInCartCurrency}
      currency={cartCurrency}
      {...tenderSnapshot}
      // PROMO-3: the SAME promotion list the first submission carried,
      // in the same order, so the retry re-applies identical discounts.
      promotionIds={promotionIds && promotionIds.length > 0 ? promotionIds : null}
      // The SAME spelling the first submission writes. This is the shortfall
      // RETRY of the same attempt, so it must agree with `storedMethod` above —
      // it kept `method.toUpperCase()` after that path was lowercased, so a cash
      // retry sent 'CASH' where the first send was 'cash'. The backend normalises
      // only `payment_splits`; the scalar `sales.payment_method` is written
      // verbatim from `kind.wire_method(...)` against the args, so the two spellings
      // both reached the column. Derived from `storedMethod` so they cannot drift again.
      paymentMethod={storedMethod}
      tenderedMinor={method === 'cash' && !splitMode ? tenderedMinorInCartCurrency : null}
      paymentSplits={paymentSplitsFromState() ?? null}
      customerId={selectedCustomer?.id ?? null}
      customerName={customerName.trim() || null}
      serialNumbers={serialNumberArgsFromState() ?? null}
      // The retry of THIS attempt, so it must carry the attempt's id —
      // not a fresh one. If the first submission committed and only its
      // response was lost, a new id here would let the backend ring up a
      // second sale, which is the exact case the guard exists for.
      {...(attemptId ? { attemptId } : {})}
      discountPercent={discountPercent}
      discountLabel={discountLabel ?? null}
      onComplete={(result) => handleShortfallComplete(result, {
        setShortfallResult,
        setDone,
        sessionToken,
        setCompletedSaleId,
        setReceiptArgs,
        effectiveTotalInCartCurrency,
        cartCurrency,
        storeTz,
        numLocale,
        paymentSplitsFromState,
        methodLabel,
        tableNumber,
        activeMarketProfile,
      })}
      onCancel={() => {
        setShortfallResult(null);
        addToast({ message: requiredLocalized(l10n, 'payment-shortfall-cancelled'), type: 'info' });
        animateLeave(onClose);
      }}
    />
  );
}

interface PaymentPanelShellProps {
  leaving: boolean;
  panelRef: React.RefObject<HTMLDivElement | null>;
  keyboardAvoidRef: ReturnType<typeof useKeyboardAvoidance>['containerRef'];
  children: React.ReactNode;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentPanelShell({
  leaving,
  panelRef,
  keyboardAvoidRef,
  children,
}: PaymentPanelShellProps) {
  return (
    // `payment-dialog-aria` is a Fluent ATTRIBUTE (.aria-label = Payment), not a
    // message value, so it must be applied through <Localized attrs> —
    // l10n.getString() returns the raw key name for an attribute, which is the
    // trap PaymentModal.test.tsx:296-298 pins. Wrapping the panel rather than
    // the backdrop keeps the accessible name on the element a screen reader
    // should announce.
    <Localized id="payment-dialog-aria" attrs={{ 'aria-label': true }}>
    <div
      className={`payment-modal ${leaving ? 'payment-modal--exit' : 'payment-modal--enter'}`}
      data-testid="payment-modal"
      role="dialog"
      aria-modal="true"
      ref={(el) => {
        // Combine panelRef (focus trap) with keyboardAvoidRef (scroll-into-view)
        (panelRef as React.MutableRefObject<HTMLDivElement | null>).current = el;
        (keyboardAvoidRef as React.MutableRefObject<HTMLDivElement | null>).current = el;
      }}
    >
        {children}
      </div>
      </Localized>
  );
}

interface PaymentPanelBodyProps {
  done: boolean;
  receiptArgs: PrintSalesReceiptArgs | null;
  sessionToken: string | undefined;
  completedSaleId: string | null;
  handleIssueTaxInvoice: () => Promise<void>;
  issuingTaxInvoice: boolean;
  addToast: AddToast;
  animateLeave: (done: () => void) => void;
  onComplete: () => void;
  changeDue: Money | null;
  children: React.ReactNode;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentPanelBody({
  done,
  receiptArgs,
  sessionToken,
  completedSaleId,
  handleIssueTaxInvoice,
  issuingTaxInvoice,
  addToast,
  animateLeave,
  onComplete,
  changeDue,
  children,
}: PaymentPanelBodyProps) {
  const { l10n } = useLocalization();
  return (
    done && receiptArgs ? (
      <ReceiptPreview
        receipt={receiptArgs}
        onIssueTaxInvoice={sessionToken && completedSaleId ? handleIssueTaxInvoice : undefined}
        issuingTaxInvoice={issuingTaxInvoice}
        onPrint={async () => {
          try {
            await printSalesReceipt(sessionToken!, receiptArgs);
          } catch (printErr) {
            // A print that failed must not read as a success. This catch used to
            // swallow the error and fall through to the same `onComplete` as a
            // successful print, which fires the success toast and the success
            // sound — so the cashier saw "Sale complete" with no paper out. On the
            // Android shell that was every single sale: nothing in kasirmu-hal
            // targets Android and the tablet's registry is empty, so
            // print_sales_receipt_scoped always rejects with "no receipt printer
            // registered". Same shape as the KDS ticket above: the sale is already
            // committed, so warn and dismiss rather than block.
            console.error('printSalesReceipt failed', printErr);
            addToast({
              message: requiredLocalized(l10n, 'payment-toast-print-failed'),
              type: 'warning',
            });
          }
          animateLeave(onComplete);
        }}
        onSkip={() => animateLeave(onComplete)}
      />
    ) : done ? (
      <div className="payment-done" role="status" aria-live="assertive">
        <svg className="payment-done-checkmark" viewBox="0 0 64 64" aria-hidden="true">
          <circle className="payment-done-checkmark-circle" cx="32" cy="32" r="26" />
          <path className="payment-done-checkmark-path" d="M20 32 l8 8 l16 -16" />
        </svg>
        <Localized id="payment-done-title">
          <h2 className="payment-done-title">Sale Complete</h2>
        </Localized>
        {changeDue && (
          <div className="payment-change">
            <Localized id="payment-change-label">
              <span className="payment-change-label">Change due</span>
            </Localized>
            <span className="payment-change-amount">
              {formatMoney(changeDue)}
            </span>
          </div>
        )}

      </div>
    ) : (
        <>{children}</>
      )
  );
}

interface PaymentHeaderProps {
  animateLeave: (done: () => void) => void;
  onClose: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentHeader({
  animateLeave,
  onClose,
}: PaymentHeaderProps) {
  return (
    <header className="payment-header">
      <Localized id="payment-title">
        <h2 className="payment-title">Complete Sale</h2>
      </Localized>
      <Localized id="payment-close-aria" attrs={{ 'aria-label': true }}>
        <button
          type="button"
          className="payment-close"
          onClick={() => animateLeave(onClose)}
        >
          &times;
        </button>
      </Localized>
    </header>
  );
}

interface PaymentCurrencySectionProps {
  multiCurrency: boolean;
  selectedCurrency: string;
  setSelectedCurrency: ReturnType<typeof useMultiCurrency>['setSelectedCurrency'];
  currencies: ReturnType<typeof useMultiCurrency>['currencies'];
  total: Money;
  currenciesUnknown: boolean;
  baseCurrencyUnknown: boolean;
  retryCurrencyLoad: ReturnType<typeof useMultiCurrency>['retryCurrencyLoad'];
  rateUnknown: boolean;
  retryRateRead: ReturnType<typeof useMultiCurrency>['retryRateRead'];
  effectiveRateInfo: ReturnType<typeof useMultiCurrency>['effectiveRateInfo'];
  baseCurrency: ReturnType<typeof useMultiCurrency>['baseCurrency'];
  convertToChargeCurrency: ReturnType<typeof useMultiCurrency>['convertToChargeCurrency'];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentCurrencySection({
  multiCurrency,
  selectedCurrency,
  setSelectedCurrency,
  currencies,
  total,
  currenciesUnknown,
  baseCurrencyUnknown,
  retryCurrencyLoad,
  rateUnknown,
  retryRateRead,
  effectiveRateInfo,
  baseCurrency,
  convertToChargeCurrency,
}: PaymentCurrencySectionProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {multiCurrency && (
        <div className="payment-currency-selector">
            <Localized id="payment-currency-aria" attrs={{ 'aria-label': true }}>
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span at runtime */}
            <label htmlFor="payment-currency-select">
              <Localized id="payment-currency-label">
                <span className="payment-currency-label">Charge Currency</span>
              </Localized>
                <Localized id="payment-currency-select-aria" attrs={{ 'aria-label': true }}>
                <select
                  id="payment-currency-select"
                  className="payment-currency-select"
                  value={selectedCurrency}
                  onChange={(e) => setSelectedCurrency(e.target.value)}
                >
                  {currencies.length === 0 && (
                    <option value={total.currency}>{total.currency}</option>
                  )}
                  {currencies.map((c) => (
                    <option key={c.code} value={c.code}>
                      {c.code} — {c.name}
                    </option>
                  ))}
                </select>
                </Localized>
            </label>
            </Localized>
        </div>
      )}
      {(currenciesUnknown || baseCurrencyUnknown) && (
        <div className="payment-currency-unknown" role="alert">
          <div className="payment-currency-unknown-text">
            {currenciesUnknown && (
              <Localized id="payment-currency-list-unknown">
                <span>The list of supported currencies could not be loaded.</span>
              </Localized>
            )}
            {baseCurrencyUnknown && (
              <Localized id="payment-default-currency-unknown">
                <span>The default currency for this store could not be loaded.</span>
              </Localized>
            )}
          </div>
          <Localized id="payment-retry-aria" attrs={{ 'aria-label': true }}>
          <button
            type="button"
            className="payment-currency-unknown-retry"
            onClick={retryCurrencyLoad}
          >
            <Localized id="payment-retry">
              <span>Retry</span>
            </Localized>
          </button>
          </Localized>
        </div>
      )}

      {selectedCurrency !== total.currency && rateUnknown && (
        <div className="payment-rate-unknown" data-rate-missing="failed" role="alert">
          <Localized id="payment-rate-unknown">
            <span className="payment-rate-unknown-text">
              Could not load the exchange rate for this pair.
            </span>
          </Localized>
          <Localized id="payment-retry-aria" attrs={{ 'aria-label': true }}>
          <button
            type="button"
            className="payment-rate-unknown-retry"
            onClick={retryRateRead}
          >
            <Localized id="payment-retry">
              <span>Retry</span>
            </Localized>
          </button>
          </Localized>
        </div>
      )}

      {selectedCurrency !== total.currency && !effectiveRateInfo && !rateUnknown && (
        <div className="payment-rate-unknown" data-rate-missing="absent" role="alert">
          <Localized id="payment-rate-unavailable">
            <span className="payment-rate-unknown-text">
              No exchange rate is available for this currency pair.
            </span>
          </Localized>
        </div>
      )}

      {selectedCurrency !== total.currency && effectiveRateInfo && (
        <Localized id="payment-exchange-aria" attrs={{ 'aria-label': true }}>
        <div className="payment-exchange-notice">
          <div className="payment-exchange-row">
            <Localized id="payment-exchange-rate">
              <span>Exchange rate</span>
            </Localized>
            <span>
              1 {effectiveRateInfo.from_currency} = {effectiveRateInfo.rate.toFixed(6)} {effectiveRateInfo.to_currency}
            </span>
          </div>
          <div className="payment-exchange-row">
            <Localized id="payment-rate-source">
              <span>Rate source</span>
            </Localized>
            <span>{effectiveRateInfo.source || l10n.getString('payment-rate-source-manual')}</span>
          </div>
          <div className="payment-exchange-row">
            <Localized id="payment-rate-timestamp">
              <span>Rate timestamp</span>
            </Localized>
            <span>{effectiveRateInfo.effective_date}</span>
          </div>
        </div>
        </Localized>
      )}

      {selectedCurrency !== total.currency && (
        <Localized id="payment-receipt-currency-aria" attrs={{ 'aria-label': true }}>
        <div className="payment-receipt-currency">
          <div className="payment-receipt-currency-row">
            <Localized id="payment-charged-in">
              <span>Charged in</span>
            </Localized>
            <span>{selectedCurrency}</span>
          </div>
          <div className="payment-receipt-currency-row">
            <Localized id="payment-default-currency">
              <span>Default currency</span>
            </Localized>
            <span>{baseCurrencyUnknown ? '—' : baseCurrency}</span>
          </div>
          <div className="payment-receipt-currency-row">
            <Localized id="payment-base-amount">
              <span>Base amount</span>
            </Localized>
            <span>{formatMoney(total)}</span>
          </div>
          <div className="payment-receipt-currency-row">
            <Localized id="payment-charge-amount">
              <span>Charge amount</span>
            </Localized>
            <span>
              {formatMoney({
                minor_units: convertToChargeCurrency(total.minor_units),
                currency: selectedCurrency,
              } as Money)}
            </span>
          </div>
        </div>
        </Localized>
      )}
    </>
  );
}

interface PaymentSummaryColumnProps {
  tableNumber: string | undefined;
  promoPreview: PreviewPromotedTotalResult | null;
  effectiveTotalInCartCurrency: number;
  cartCurrency: string;
  loyaltyDiscount: bigint;
  effectiveTotalMoney: Money;
  total: Money;
  multiCurrency: boolean;
  selectedCurrency: string;
  setSelectedCurrency: ReturnType<typeof useMultiCurrency>['setSelectedCurrency'];
  currencies: ReturnType<typeof useMultiCurrency>['currencies'];
  currenciesUnknown: boolean;
  baseCurrencyUnknown: boolean;
  retryCurrencyLoad: ReturnType<typeof useMultiCurrency>['retryCurrencyLoad'];
  rateUnknown: boolean;
  retryRateRead: ReturnType<typeof useMultiCurrency>['retryRateRead'];
  effectiveRateInfo: ReturnType<typeof useMultiCurrency>['effectiveRateInfo'];
  baseCurrency: ReturnType<typeof useMultiCurrency>['baseCurrency'];
  convertToChargeCurrency: ReturnType<typeof useMultiCurrency>['convertToChargeCurrency'];
  splitMode: boolean;
  splits: SplitRows;
  splitTotals: ReturnType<typeof useTenderMath>['splitTotals'];
  setSplitMode: ReturnType<typeof useSplitTenderState>['setSplitMode'];
  addSplit: ReturnType<typeof useSplitTenderState>['addSplit'];
  removeSplit: ReturnType<typeof useSplitTenderState>['removeSplit'];
  updateSplit: ReturnType<typeof useSplitTenderState>['updateSplit'];
  autoSplitEvenly: () => void;
  selectedCustomer: CustomerDto | null;
  setShowCustomerSearch: React.Dispatch<React.SetStateAction<boolean>>;
  notifyCustomerChange: (customer: CustomerDto | null) => void;
  pointsBlock: boolean;
  processing: boolean;
  animateLeave: (done: () => void) => void;
  onClose: () => void;
  canComplete: boolean;
  complete: () => Promise<void>;
  method: PaymentMethod;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentSummaryColumn({
  tableNumber,
  promoPreview,
  effectiveTotalInCartCurrency,
  cartCurrency,
  loyaltyDiscount,
  effectiveTotalMoney,
  total,
  multiCurrency,
  selectedCurrency,
  setSelectedCurrency,
  currencies,
  currenciesUnknown,
  baseCurrencyUnknown,
  retryCurrencyLoad,
  rateUnknown,
  retryRateRead,
  effectiveRateInfo,
  baseCurrency,
  convertToChargeCurrency,
  splitMode,
  splits,
  splitTotals,
  setSplitMode,
  addSplit,
  removeSplit,
  updateSplit,
  autoSplitEvenly,
  selectedCustomer,
  setShowCustomerSearch,
  notifyCustomerChange,
  pointsBlock,
  processing,
  animateLeave,
  onClose,
  canComplete,
  complete,
  method,
}: PaymentSummaryColumnProps) {
  return (
    <div className="payment-summary-col">
      {tableNumber && (
        <div className="payment-table-badge">
          {/* `bareTableNumber`, not `tableNumber`: the stored names already
              read "Table 12" (see tableLabel.ts) while the Fluent value is
              "Table { $number }", so passing the raw value composed
              "Table Table 12" on a real order. The var has to be the number
              WITHOUT the word. */}
          <Localized id="payment-table-number" vars={{ number: bareTableNumber(tableNumber) }}>
            <span>Table {bareTableNumber(tableNumber)}</span>
          </Localized>
        </div>
      )}

      <div className="payment-total-row">
        <Localized id="payment-total-due">
          <span className="payment-total-label">Total Due</span>
        </Localized>
        <span className="payment-total-amount">
          {promoPreview
            ? formatMoney({ minor_units: effectiveTotalInCartCurrency, currency: cartCurrency })
            : loyaltyDiscount > 0n ? formatMoney(effectiveTotalMoney) : formatMoney(total)}
        </span>
      </div>

      {promoPreview && promoPreview.discounts.length > 0 && (
        <div className="payment-promotions-row">
          {promoPreview.discounts.map((d) => (
            <div key={d.promotionId} className="payment-promotions-item">
              <span className="payment-promotions-label">{d.description}</span>
              <span className="payment-promotions-amount">
                −{formatMoney({ minor_units: d.discountMinor, currency: cartCurrency })}
              </span>
            </div>
          ))}
        </div>
      )}
        <PaymentCurrencySection
          multiCurrency={multiCurrency}
          selectedCurrency={selectedCurrency}
          setSelectedCurrency={setSelectedCurrency}
          currencies={currencies}
          total={total}
          currenciesUnknown={currenciesUnknown}
          baseCurrencyUnknown={baseCurrencyUnknown}
          retryCurrencyLoad={retryCurrencyLoad}
          rateUnknown={rateUnknown}
          retryRateRead={retryRateRead}
          effectiveRateInfo={effectiveRateInfo}
          baseCurrency={baseCurrency}
          convertToChargeCurrency={convertToChargeCurrency}
        />
      {/* ── Commit rail ───────────────────────────────────────
          Everything needed to finalise the sale, pinned in the
          non-scrolling column: the split toggle (one checkbox — it
          fits the narrow track), the customer, and the primary
          action. .payment-actions has margin-top:auto in the wide
          tier so Cancel/Complete sit on the modal's bottom edge
          instead of ending up 134px below it inside a scroller. */}
      <SplitTenderRows
        part="toggle"
        splitMode={splitMode}
        splits={splits}
        // MONEY-27: rows are parsed at `cartCurrency` and
        // `splitTotals.remaining` is in that unit, so the chip and the
        // Remaining line must use it too — `total.currency` printed a
        // rupiah figure beside a dollar amount and against a
        // charge-currency sum the guard was checking.
        currency={cartCurrency}
        remainingMinor={splitTotals.remaining}
        unreadableRows={splitTotals.unreadableRows}
        onSplitModeChange={setSplitMode}
        onAddSplit={addSplit}
        onRemoveSplit={removeSplit}
        onUpdateSplit={updateSplit}
        onAutoSplitEvenly={autoSplitEvenly}
      />

      <PaymentModalCustomerBadge
        customer={selectedCustomer}
        onOpenSearch={() => setShowCustomerSearch(true)}
        onRemove={() => notifyCustomerChange(null)}
      />

      {pointsBlock && (
        <p className="payment-points-tender-note" role="alert" data-testid="points-tender-blocked">
          <Localized id="payment-points-cash-only">
            <span>Loyalty points can only be used with a cash tender for now. Choose cash, or remove the points.</span>
          </Localized>
        </p>
      )}

      <footer className="payment-actions">
        <Localized id="payment-cancel">
          <Button variant="ghost" onClick={() => animateLeave(onClose)} disabled={processing}>
            Cancel
          </Button>
        </Localized>
        <Button
          variant="primary"
          loading={processing}
          disabled={!canComplete}
          onClick={complete}
          data-testid="settle-button"
        >
          {method === 'open_bill' ? (
            <Localized id="payment-open-bill">
              <span>Open Bill</span>
            </Localized>
          ) : method === 'credit' ? (
            <Localized id="payment-credit-sale"><span>Credit Sale</span></Localized>
          ) : method === 'pay_later' ? (
            <Localized id="payment-method-pay-later"><span>Pay Later / Kasbon</span></Localized>
          ) : (
            <Localized id="payment-complete">
              <span>Complete Sale</span>
            </Localized>
          )}
        </Button>
      </footer>
    </div>
  );
}

interface PaymentMethodStripProps {
  paymentRails: PaymentRails;
  activeMarketProfile: MarketProfile;
  creditOffered: boolean;
  cashOffered: boolean;
  cardOffered: boolean;
  method: PaymentMethod;
  setMethod: React.Dispatch<React.SetStateAction<PaymentMethod>>;
  giftCardsLicensed: boolean;
  otherLabel: string;
  setOtherLabel: React.Dispatch<React.SetStateAction<string>>;
  isRestaurantPos: boolean;
  openBillOffered: boolean;
  payLaterOffered: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentMethodStrip({
  paymentRails,
  activeMarketProfile,
  creditOffered,
  cashOffered,
  cardOffered,
  method,
  setMethod,
  giftCardsLicensed,
  otherLabel,
  setOtherLabel,
  isRestaurantPos,
  openBillOffered,
  payLaterOffered,
}: PaymentMethodStripProps) {
  const { l10n } = useLocalization();
  return (
      <fieldset className="payment-methods">
        <Localized id="payment-method-label">
          <legend className="payment-section-title">Payment Method</legend>
        </Localized>
        <div className="payment-method-options">
          {visibleMethods(paymentRails, activeMarketProfile)
            .filter((m) => m !== 'credit' || creditOffered)
            .filter((m) => m !== 'cash' || cashOffered)
            .filter((m) => m !== 'card' || cardOffered)
            .map((m) => (
            <label
              key={m}
              className={`payment-method-label payment-method-label--${m}${method === m ? ' payment-method-label--active' : ''}`}
              data-testid="quick-pay-button"
            >
              <input
                type="radio"
                name="payment-method"
                value={m}
                checked={method === m}
                onChange={() => setMethod(m)}
              />
              <span className="payment-method-name">
                {m === 'qris'
                  ? resolveTenderDisplayName('qris', paymentRails, activeMarketProfile, requiredLocalized(l10n, PAYMENT_METHOD_MESSAGE_IDS[m]))
                  : requiredLocalized(l10n, PAYMENT_METHOD_MESSAGE_IDS[m])}
              </span>
            </label>
          ))}
          {giftCardsLicensed && (
            <label
              className={`payment-method-label payment-method-label--gift_card${method === 'gift_card' ? ' payment-method-label--active' : ''}`}
              data-testid="quick-pay-button"
            >
              <input
                type="radio"
                name="payment-method"
                value="gift_card"
                checked={method === 'gift_card'}
                onChange={() => setMethod('gift_card')}
              />
              <span className="payment-method-name">
                {requiredLocalized(l10n, PAYMENT_METHOD_MESSAGE_IDS['gift_card'])}
              </span>
            </label>
          )}
          <div
            className={`payment-method-label payment-method-label--other${method === 'other' ? ' payment-method-label--active' : ''}`}
            // This row is a div, not a label, because it holds two controls —
            // the radio and the name field — so it cannot use a label's native
            // click forwarding, and nothing in the row names the radio (the
            // inaccessible-name case the aria-label below covers).
            //
            // ⚠️ Being a div costs the row its click target: the radio is
            // `pointer-events: none` (PaymentModal.css:346) and the name field
            // is a DISABLED input while unselected, so a pointer landed on the
            // disabled field and did nothing. Measured: elementFromPoint at the
            // row's centre returned the disabled input, a real mouse click left
            // the radio unchecked, and only focus()+Space selected it — so a
            // touchscreen cashier could not charge an unlisted method at all.
            // The handler restores what <label> would have done. Pinned by
            // __tests__/PaymentModalOtherTender.test.tsx.
            //
            // onPointerDown ONLY, and it is the whole fix. A DISABLED input
            // fires no click at all, so a click aimed at the row's centre —
            // exactly where that field sits — never reached a click handler on
            // the row (measured: the row responded at its 5px padding, not at
            // its centre). Pointerdown fires on the row whatever child is
            // underneath, for mouse and touch alike.
            //
            // Deliberately NO onClick counterpart: the row is a plain div, and
            // jsx-a11y/no-static-element-interactions rightly forbids a click
            // handler on one without a role and keyboard support — which this
            // row cannot take, because the radio inside it is already the
            // keyboard-reachable control. Keyboard users use that radio's own
            // onChange; the row handler exists solely to forward a POINTER.
            onPointerDown={() => setMethod('other')}
          >
            {/* An unselected "Other" shows an empty DISABLED input, so the
                accessible name has to come from here or the radio announces as
                bare "radio button". */}
            <Localized id="payment-method-other" attrs={{ 'aria-label': true }}>
            <input
              type="radio"
              name="payment-method"
              value="other"
              checked={method === 'other'}
              onChange={() => setMethod('other')}
            />
            </Localized>
            {/* .payment-method-name on the text input below is not decoration:
                the checked-tender rule (PaymentModal.css:421) is an ADJACENT-SIBLING
                selector, so that input - the radio's next sibling, and the element
                the cashier actually reads for this row - is the only one the rule
                can treat. Without the class, Other was the one selected tender
                whose name kept neither the accent nor the semibold. */}
              <Localized id="payment-other-placeholder" attrs={{ 'aria-label': true, placeholder: true }}>
              <input
                type="text"
                className="payment-other-input payment-method-name"
                value={otherLabel}
                onChange={(e) => {
                  setMethod('other');
                  setOtherLabel(e.target.value);
                }}
                disabled={method !== 'other'}
              />
              </Localized>
          </div>
          {isRestaurantPos && openBillOffered && (
            <>
              {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
              <label
                className={`payment-method-label payment-method-label--open_bill${method === 'open_bill' ? ' payment-method-label--active' : ''}`}
                htmlFor="payment-method-open-bill"
              >
                <input
                  id="payment-method-open-bill"
                  type="radio"
                  name="payment-method"
                  value="open_bill"
                  checked={method === 'open_bill'}
                  onChange={() => setMethod('open_bill')}
                />
                <span className="payment-method-name">
                  <Localized id="payment-open-bill"><span>Open Bill</span></Localized>
                </span>
              </label>
            </>
          )}
          {!isRestaurantPos && payLaterOffered && (
            <>
              {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
              <label
                className={`payment-method-label payment-method-label--pay_later${method === 'pay_later' ? ' payment-method-label--active' : ''}`}
                htmlFor="payment-method-pay-later"
                data-testid="quick-pay-button"
              >
                <input
                  id="payment-method-pay-later"
                  type="radio"
                  name="payment-method"
                  value="pay_later"
                  checked={method === 'pay_later'}
                  onChange={() => setMethod('pay_later')}
                />
                <span className="payment-method-name">
                  <Localized id="payment-method-pay-later"><span>Pay Later / Kasbon</span></Localized>
                </span>
              </label>
            </>
          )}
        </div>
      </fieldset>
  );
}

interface PaymentCreditSectionProps {
  method: PaymentMethod;
  customerName: string;
  setCustomerName: React.Dispatch<React.SetStateAction<string>>;
  creditSettingsFailed: boolean;
  creditSettings: CreditSettingsDto | null;
  total: Money;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentCreditSection({
  method,
  customerName,
  setCustomerName,
  creditSettingsFailed,
  creditSettings,
  total,
}: PaymentCreditSectionProps) {
  const { l10n } = useLocalization();
  return (
    <>
      {(method === 'open_bill' || method === 'credit') && (
        <div className="payment-open-bill-section">
          <>
            { }
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span + input aria-label at runtime */}
            <label className="payment-customer-label" htmlFor="payment-customer-input">
              <Localized id="payment-customer-name">
                <span>Customer Name</span>
              </Localized>
                <Localized id="payment-customer-name-aria" attrs={{ 'aria-label': true }}>
                <input
                  id="payment-customer-input"
                  type="text"
                  className="payment-customer-input"
                  placeholder={l10n.getString('payment-customer-placeholder')}
                  value={customerName}
                  onChange={(e) => setCustomerName(e.target.value)}
                />
                </Localized>
            </label>
          </>
          {method === 'credit' && creditSettingsFailed && (
            <p className="payment-credit-warning">
              <Localized id="payment-credit-settings-unavailable">
                <span>Credit settings could not be loaded — the store&apos;s credit limit could not be checked.</span>
              </Localized>
            </p>
          )}
          {method === 'credit' && creditSettings?.enabled === false && (
            <p className="payment-credit-warning">
              <Localized id="payment-credit-disabled">
                <span>Store credit facility is currently disabled in Settings.</span>
              </Localized>
            </p>
          )}
          {method === 'credit' && creditSettings && creditSettings.enabled && creditSettings.maxLimitMinor > 0 && total.minor_units > creditSettings.maxLimitMinor && (
            <p className="payment-credit-warning">
              <Localized id="payment-credit-limit-exceeded">
                <span>Sale total exceeds maximum credit ceiling.</span>
              </Localized>
            </p>
          )}
        </div>
      )}
    </>
  );
}

interface PaymentMethodPanelsProps {
  method: PaymentMethod;
  customerName: string;
  setCustomerName: React.Dispatch<React.SetStateAction<string>>;
  creditSettingsFailed: boolean;
  creditSettings: CreditSettingsDto | null;
  total: Money;
  tendered: string;
  setTendered: React.Dispatch<React.SetStateAction<string>>;
  tenderPayable: Money;
  cartCurrency: string;
  tenderPresets: number[] | undefined;
  sufficient: boolean;
  change: Money | null;
  tenderedUnparseable: boolean;
  locale: string;
  splitMode: boolean;
  edcOffered: boolean;
  processing: boolean;
  edc: ReturnType<typeof useEdcTenderPhase>['edc'];
  autoQr: ReturnType<typeof useAutoQr>['autoQr'];
  pointsBlock: boolean;
  refusePointsTender: () => void;
  handleTerminalPay: ReturnType<typeof useEdcTenderPhase>['handleTerminalPay'];
  edcTerminals: ReturnType<typeof useEdcTenderPhase>['terminals'];
  edcSelectedTerminalId: ReturnType<typeof useEdcTenderPhase>['selectedTerminalId'];
  setEdcSelectedTerminalId: ReturnType<typeof useEdcTenderPhase>['setSelectedTerminalId'];
  caps: ReturnType<typeof useSubscription>['caps'];
  handleQrPay: ReturnType<typeof useGatewayQr>['handleQrPay'];
  handleDynamicQrPay: ReturnType<typeof useAutoQr>['handleDynamicQrPay'];
  selectedCustomer: CustomerDto | null;
  setShowCustomerSearch: React.Dispatch<React.SetStateAction<boolean>>;
  customerReceivablesSummary: CustomerReceivablesSummary | null;
  loadingReceivablesSummary: boolean;
  sessionToken: string | undefined;
  effectiveTotalInCartCurrency: number;
  setGiftCardApplied: React.Dispatch<React.SetStateAction<{ cardNumber: string; amountMinor: number } | null>>;
  addToast: AddToast;
  setMethod: React.Dispatch<React.SetStateAction<PaymentMethod>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentMethodPanels({
  method,
  customerName,
  setCustomerName,
  creditSettingsFailed,
  creditSettings,
  total,
  tendered,
  setTendered,
  tenderPayable,
  cartCurrency,
  tenderPresets,
  sufficient,
  change,
  tenderedUnparseable,
  locale,
  splitMode,
  edcOffered,
  processing,
  edc,
  autoQr,
  pointsBlock,
  refusePointsTender,
  handleTerminalPay,
  edcTerminals,
  edcSelectedTerminalId,
  setEdcSelectedTerminalId,
  caps,
  handleQrPay,
  handleDynamicQrPay,
  selectedCustomer,
  setShowCustomerSearch,
  customerReceivablesSummary,
  loadingReceivablesSummary,
  sessionToken,
  effectiveTotalInCartCurrency,
  setGiftCardApplied,
  addToast,
  setMethod,
}: PaymentMethodPanelsProps) {
  return (
    <>
      <PaymentCreditSection
        method={method}
        customerName={customerName}
        setCustomerName={setCustomerName}
        creditSettingsFailed={creditSettingsFailed}
        creditSettings={creditSettings}
        total={total}
      />
      {method === 'cash' && (
        <CashTenderPanel
          tendered={tendered}
          onTenderedChange={setTendered}
          total={tenderPayable}
          tenderPresets={cartCurrency === total.currency ? tenderPresets : undefined}
          sufficient={sufficient}
          change={change}
          tenderedUnparseable={tenderedUnparseable}
          locale={locale}
        />
      )}

      {method === 'card' && !splitMode && (
        <CardTenderPanel
          terminalOffered={edcOffered}
          processing={processing}
          terminalPending={edc !== null}
          autoQrPending={autoQr !== null}
          onTerminalPay={() => {
            if (pointsBlock) { refusePointsTender(); return; }
            void handleTerminalPay();
          }}
          terminals={edcTerminals}
          selectedTerminalId={edcSelectedTerminalId}
          onSelectTerminal={setEdcSelectedTerminalId}
        />
      )}

      {method === 'qris' && (
        <QrisTenderPanel
          qrisAllowed={!caps || caps.supportsQris}
          locale={locale}
          processing={processing}
          autoQrPending={autoQr !== null}
          onQrPay={() => {
            if (pointsBlock) { refusePointsTender(); return; }
            handleQrPay();
          }}
          onDynamicQrPay={() => {
            if (pointsBlock) { refusePointsTender(); return; }
            void handleDynamicQrPay();
          }}
        />
      )}

      {method === 'pay_later' && (
        <PayLaterTenderPanel
          customer={selectedCustomer}
          onOpenCustomerSearch={() => setShowCustomerSearch(true)}
          summary={customerReceivablesSummary}
          loadingSummary={loadingReceivablesSummary}
          currentTotal={total}
          creditLimitMinor={creditSettings?.maxLimitMinor ?? 0}
        />
      )}

      {method === 'gift_card' && (
        <GiftCardPayment
          sessionToken={sessionToken ?? ''}
          totalMinor={Number(effectiveTotalInCartCurrency)}
          currency={cartCurrency}
          onApplied={(amount, code) => {
            setTendered(String(amount));
            setGiftCardApplied({ cardNumber: code, amountMinor: amount });
          }}
          // GiftCardPayment resolves the failure copy at source (Fluent
          // lookup or l10nErrorMessage, backend cause logged there), so the
          // toast forwards the already-classified message untouched.
          onError={(classified) => addToast({ message: classified.message, type: 'error' })}
          onCancel={() => setMethod('cash')}
          onComplete={() => {}}
        />
      )}
    </>
  );
}

interface PaymentTenderColumnProps {
  splitMode: boolean;
  paymentRails: PaymentRails;
  activeMarketProfile: MarketProfile;
  creditOffered: boolean;
  cashOffered: boolean;
  cardOffered: boolean;
  method: PaymentMethod;
  setMethod: React.Dispatch<React.SetStateAction<PaymentMethod>>;
  giftCardsLicensed: boolean;
  otherLabel: string;
  setOtherLabel: React.Dispatch<React.SetStateAction<string>>;
  isRestaurantPos: boolean;
  openBillOffered: boolean;
  payLaterOffered: boolean;
  customerName: string;
  setCustomerName: React.Dispatch<React.SetStateAction<string>>;
  creditSettingsFailed: boolean;
  creditSettings: CreditSettingsDto | null;
  total: Money;
  tendered: string;
  setTendered: React.Dispatch<React.SetStateAction<string>>;
  tenderPayable: Money;
  cartCurrency: string;
  tenderPresets: number[] | undefined;
  sufficient: boolean;
  change: Money | null;
  tenderedUnparseable: boolean;
  locale: string;
  edcOffered: boolean;
  processing: boolean;
  edc: ReturnType<typeof useEdcTenderPhase>['edc'];
  autoQr: ReturnType<typeof useAutoQr>['autoQr'];
  pointsBlock: boolean;
  refusePointsTender: () => void;
  handleTerminalPay: ReturnType<typeof useEdcTenderPhase>['handleTerminalPay'];
  edcTerminals: ReturnType<typeof useEdcTenderPhase>['terminals'];
  edcSelectedTerminalId: ReturnType<typeof useEdcTenderPhase>['selectedTerminalId'];
  setEdcSelectedTerminalId: ReturnType<typeof useEdcTenderPhase>['setSelectedTerminalId'];
  caps: ReturnType<typeof useSubscription>['caps'];
  handleQrPay: ReturnType<typeof useGatewayQr>['handleQrPay'];
  handleDynamicQrPay: ReturnType<typeof useAutoQr>['handleDynamicQrPay'];
  selectedCustomer: CustomerDto | null;
  setShowCustomerSearch: React.Dispatch<React.SetStateAction<boolean>>;
  customerReceivablesSummary: CustomerReceivablesSummary | null;
  loadingReceivablesSummary: boolean;
  sessionToken: string | undefined;
  effectiveTotalInCartCurrency: number;
  setGiftCardApplied: React.Dispatch<React.SetStateAction<{ cardNumber: string; amountMinor: number } | null>>;
  addToast: AddToast;
  splits: SplitRows;
  splitTotals: ReturnType<typeof useTenderMath>['splitTotals'];
  setSplitMode: ReturnType<typeof useSplitTenderState>['setSplitMode'];
  addSplit: ReturnType<typeof useSplitTenderState>['addSplit'];
  removeSplit: ReturnType<typeof useSplitTenderState>['removeSplit'];
  updateSplit: ReturnType<typeof useSplitTenderState>['updateSplit'];
  autoSplitEvenly: () => void;
  handleSplitWays: (ways: number) => void;
  loyaltyLicensed: boolean;
  loyaltyAccount: LoyaltyAccountWithDetails | null;
  pointsWorthMinor: number | null;
  redeemPoints: boolean;
  setRedeemPoints: React.Dispatch<React.SetStateAction<boolean>>;
  pointsToRedeem: number;
  setPointsToRedeem: React.Dispatch<React.SetStateAction<number>>;
  loyaltyDiscount: bigint;
  setLoyaltyDiscount: React.Dispatch<React.SetStateAction<bigint>>;
  paymentError: { message: string; retryable: boolean } | null;
  setPaymentError: React.Dispatch<React.SetStateAction<{ message: string; retryable: boolean } | null>>;
  complete: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentTenderColumn({
  splitMode,
  paymentRails,
  activeMarketProfile,
  creditOffered,
  cashOffered,
  cardOffered,
  method,
  setMethod,
  giftCardsLicensed,
  otherLabel,
  setOtherLabel,
  isRestaurantPos,
  openBillOffered,
  payLaterOffered,
  customerName,
  setCustomerName,
  creditSettingsFailed,
  creditSettings,
  total,
  tendered,
  setTendered,
  tenderPayable,
  cartCurrency,
  tenderPresets,
  sufficient,
  change,
  tenderedUnparseable,
  locale,
  edcOffered,
  processing,
  edc,
  autoQr,
  pointsBlock,
  refusePointsTender,
  handleTerminalPay,
  edcTerminals,
  edcSelectedTerminalId,
  setEdcSelectedTerminalId,
  caps,
  handleQrPay,
  handleDynamicQrPay,
  selectedCustomer,
  setShowCustomerSearch,
  customerReceivablesSummary,
  loadingReceivablesSummary,
  sessionToken,
  effectiveTotalInCartCurrency,
  setGiftCardApplied,
  addToast,
  splits,
  splitTotals,
  setSplitMode,
  addSplit,
  removeSplit,
  updateSplit,
  autoSplitEvenly,
  handleSplitWays,
  loyaltyLicensed,
  loyaltyAccount,
  pointsWorthMinor,
  redeemPoints,
  setRedeemPoints,
  pointsToRedeem,
  setPointsToRedeem,
  loyaltyDiscount,
  setLoyaltyDiscount,
  paymentError,
  setPaymentError,
  complete,
}: PaymentTenderColumnProps) {
  return (
    <div className="payment-tender-col">
      {!splitMode && (
        <>
          <PaymentMethodStrip
            paymentRails={paymentRails}
            activeMarketProfile={activeMarketProfile}
            creditOffered={creditOffered}
            cashOffered={cashOffered}
            cardOffered={cardOffered}
            method={method}
            setMethod={setMethod}
            giftCardsLicensed={giftCardsLicensed}
            otherLabel={otherLabel}
            setOtherLabel={setOtherLabel}
            isRestaurantPos={isRestaurantPos}
            openBillOffered={openBillOffered}
            payLaterOffered={payLaterOffered}
          />
          <PaymentMethodPanels
            method={method}
            customerName={customerName}
            setCustomerName={setCustomerName}
            creditSettingsFailed={creditSettingsFailed}
            creditSettings={creditSettings}
            total={total}
            tendered={tendered}
            setTendered={setTendered}
            tenderPayable={tenderPayable}
            cartCurrency={cartCurrency}
            tenderPresets={tenderPresets}
            sufficient={sufficient}
            change={change}
            tenderedUnparseable={tenderedUnparseable}
            locale={locale}
            splitMode={splitMode}
            edcOffered={edcOffered}
            processing={processing}
            edc={edc}
            autoQr={autoQr}
            pointsBlock={pointsBlock}
            refusePointsTender={refusePointsTender}
            handleTerminalPay={handleTerminalPay}
            edcTerminals={edcTerminals}
            edcSelectedTerminalId={edcSelectedTerminalId}
            setEdcSelectedTerminalId={setEdcSelectedTerminalId}
            caps={caps}
            handleQrPay={handleQrPay}
            handleDynamicQrPay={handleDynamicQrPay}
            selectedCustomer={selectedCustomer}
            setShowCustomerSearch={setShowCustomerSearch}
            customerReceivablesSummary={customerReceivablesSummary}
            loadingReceivablesSummary={loadingReceivablesSummary}
            sessionToken={sessionToken}
            effectiveTotalInCartCurrency={effectiveTotalInCartCurrency}
            setGiftCardApplied={setGiftCardApplied}
            addToast={addToast}
            setMethod={setMethod}
          />
        </>
      )}
      {/* The editor rows stay in this (wide) column: measured, each row
          needs ~383px and overflows its method group by 93px at the commit
          column's 266px. The toggle is rendered in the commit column. */}
      <SplitTenderRows
        part="section"
        splitMode={splitMode}
        splits={splits}
        currency={cartCurrency}
        remainingMinor={splitTotals.remaining}
        unreadableRows={splitTotals.unreadableRows}
        onSplitModeChange={setSplitMode}
        onAddSplit={addSplit}
        onRemoveSplit={removeSplit}
        onUpdateSplit={updateSplit}
        onAutoSplitEvenly={autoSplitEvenly}
        onSplitWays={handleSplitWays}
        giftCardOffered={giftCardsLicensed}
      />

      {loyaltyLicensed && loyaltyAccount && (
        <LoyaltyTenderPanel
          loyaltyOffered={loyaltyLicensed && !!loyaltyAccount}
          points={loyaltyAccount.account.points}
          pointsWorthMinor={pointsWorthMinor}
          currency={total.currency}
          redeemPoints={redeemPoints}
          pointsToRedeem={pointsToRedeem}
          loyaltyDiscount={loyaltyDiscount}
          onRedeemStart={() => {
            setRedeemPoints(true);
            setPointsToRedeem(loyaltyAccount.account.points);
          }}
          onPointsChange={setPointsToRedeem}
          onRedeemCancel={() => {
            setRedeemPoints(false);
            setPointsToRedeem(0);
            setLoyaltyDiscount(0n);
          }}
        />
      )}

          {paymentError && (
            <div className="payment-error-banner" role="alert">
              <svg className="payment-error-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" width="16" height="16" aria-hidden="true">
                <circle cx="12" cy="12" r="10" />
                <line x1="12" y1="8" x2="12" y2="12" />
                <line x1="12" y1="16" x2="12.01" y2="16" />
              </svg>
              <span className="payment-error-text">{paymentError.message}</span>
              {paymentError.retryable && (
                <Localized id="payment-retry-aria" attrs={{ 'aria-label': true }}>
                <button
                  type="button"
                  className="payment-error-retry-btn"
                  onClick={() => {
                    setPaymentError(null);
                    complete();
                  }}
                >
                  <Localized id="payment-retry">
                    <span>Retry</span>
                  </Localized>
                </button>
                </Localized>
              )}
            </div>
          )}
        </div>
  );
}

interface PaymentCustomerSearchOverlayProps {
  showCustomerSearch: boolean;
  customerSearchPanelRef: React.Ref<HTMLDivElement>;
  customerSearchQuery: string;
  setCustomerSearchQuery: React.Dispatch<React.SetStateAction<string>>;
  loadingCustomers: boolean;
  customerSearchResults: CustomerDto[];
  notifyCustomerChange: (customer: CustomerDto | null) => void;
  setShowCustomerSearch: React.Dispatch<React.SetStateAction<boolean>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentCustomerSearchOverlay({
  showCustomerSearch,
  customerSearchPanelRef,
  customerSearchQuery,
  setCustomerSearchQuery,
  loadingCustomers,
  customerSearchResults,
  notifyCustomerChange,
  setShowCustomerSearch,
}: PaymentCustomerSearchOverlayProps) {
  const { l10n } = useLocalization();
  return (
    <>
        {showCustomerSearch && (
          <>
          {/* The backdrop is a click target, not the dialog: the panel below
              owns role="dialog" and the accessible name. Marking the backdrop
              role="dialog" too made it a second, unnamed dialog (axe
              aria-dialog-name). */}
          <div
            className="payment-customer-search-overlay"
            role="presentation"
            onClick={(e) => { if (e.target === e.currentTarget) setShowCustomerSearch(false); }}
            onKeyDown={(e) => { if (e.key === 'Escape') setShowCustomerSearch(false); }}
            tabIndex={-1}
          >
            <div
              ref={customerSearchPanelRef}
              className="payment-customer-search-modal"
              role="dialog"
              aria-modal="true"
              aria-label={l10n.getString('payment-customer-search-heading', null, 'Select Customer')}
            >
              <Localized id="payment-customer-search-heading">
                <h3 className="payment-customer-search-heading">Select Customer</h3>
              </Localized>
              <input
                className="payment-customer-search-input"
                type="text"
                aria-label={l10n.getString('payment-search-customers-aria')}
                placeholder={l10n.getString('payment-search-customers-placeholder')}
                value={customerSearchQuery}
                onChange={(e) => setCustomerSearchQuery(e.target.value)}
              />
              <div className="payment-customer-search-list">
                {loadingCustomers ? (
                  <div className="payment-customer-search-list-skeleton" aria-hidden="true">
                    {Array.from({ length: 3 }).map((_, i) => (
                      <div key={i} className="payment-customer-search-item">
                        <Skeleton width="8rem" height="1rem" />
                        <Skeleton width="5rem" height="0.75rem" style={{ marginTop: '2px' }} />
                      </div>
                    ))}
                  </div>
                ) : customerSearchResults.length === 0 ? (
                  <Localized id="payment-customer-search-empty">
                    <div className="payment-customer-search-empty">No customers found</div>
                  </Localized>
                ) : (
                  customerSearchResults.map((c) => (
                    <button
                      key={c.id}
                      className="payment-customer-search-item"
                      onClick={() => {
                        notifyCustomerChange(c);
                        setShowCustomerSearch(false);
                        setCustomerSearchQuery('');
                      }}
                    >
                      <span className="payment-customer-search-item-name">{c.name}</span>
                      {(c.phone || c.email) && (
                        <span className="payment-customer-search-item-detail">
                          {c.phone || c.email}
                        </span>
                      )}
                    </button>
                  ))
                )}
              </div>
              <Localized id="payment-cancel">
                <button
                  className="payment-customer-search-close"
                  onClick={() => setShowCustomerSearch(false)}
                >
                  <Localized id="cancel"><span>Cancel</span></Localized>
                </button>
              </Localized>
            </div>
          </div>
        </>)}
    </>
  );
}

export default function PaymentModal({
  open,
  lineItems,
  total,
  discountPercent = 0,
  discountLabel,
  // `userId` is deliberately not destructured. It is declared required on PaymentModalProps and
  // passed by both callers, but the component body never reads it -- it appeared only inside two
  // useCallback dependency arrays, which is what kept it "used" and hid the fact. The backend
  // resolves the cashier from `sessionToken`, so the value is redundant on every ADR #7 path. The
  // prop is left on the interface rather than removed because 62 test call sites pass it; dropping
  // it is a real cleanup but a separate, wider change. Recorded in docs/plans/_backlog/0.0.36-backlog.md.
  sessionToken,
  tableNumber,
  orderType = 'dine_in',
  // RECEIPT-FALLBACK-SUBTOTAL-ARITHMETIC-01: the receipt's subtotal fallback is only
  // correct when it knows whether tax is inside the total. Default false = inclusive.
  cartTaxExclusive = false,
  cartTaxMinor = 0,
  // Omitted = not loaded / never written -> the model's default, which is to print.
  autoPrintKitchen = true,
  selectedCustomer: selectedCustomerProp,
  onCustomerChange,
  onComplete,
  onClose,
  serialNumbers,
  tenderPresets,
  tipMinor = 0,
  serviceChargeMinor = 0,
  tipPercent = 0,
  serviceChargeEnabled = false,
  serviceChargePercent = 0,
  promotionIds,
  taxEstimated,
  deductionLocationId,
}: PaymentModalProps) {
  const { l10n, l10nRef, storeTz, numLocale, locale, addToast } = usePaymentModalChrome(sessionToken);
  // C2.2: QRIS caps arrive from the subscription context; dynamic QRIS is
// included on every tier, so a false cap means lifecycle/server policy.
  const { caps } = useSubscription();
  // agents-5 R1: the regional slice-6 rail store is the real per-site
  // surface for "does this location offer QRIS" (the master doc's
  // payment:* keys were never implemented). Fail-open until loaded.
  const { rails: paymentRails } = useLocalPaymentRails(sessionToken);
  const { profile: activeMarketProfile } = useActiveMarketProfile(sessionToken);
  // visibleMethods() owns which tabs the tender list offers; the two reads
  // below are the gates that live OUTSIDE that list -- qrisOffered also kicks
  // the selection back to cash when a reload withholds QRIS, and edcOffered
  // gates only the pay-on-terminal button inside the card panel.
  const qrisOffered = railOffered(paymentRails, 'qris');
  const edcOffered = railOffered(paymentRails, 'edc');
  // F16: `RestaurantPaymentsScreen` renders `open_bill` as a CORE rail with an
  // enable/disable toggle, and this modal never consulted it — so the operator could
  // switch the rail off and the tender kept being offered. A toggle that silently does
  // nothing is worse than no toggle: it reads as a live control.
  //
  // This is a SECOND gate, not a replacement for the workspace check above. The two
  // answer different questions: `isRestaurantPos` is a CAPABILITY (the backend refuses
  // `bill_type: 'open_bill'` outside restaurant-pos, so offering it would submit a bill
  // that fails), while the rail flag is a MERCHANT PREFERENCE. Both must hold.
  //
  // `coreRailWithheld`, not `railOffered`: `open_bill` is a CORE rail that always
  // exists as a setting, so only an EXPLICIT `is_enabled: false` may hide it. (Using
  // `railOffered` here would withhold the tender from every store whose rail list was
  // written before that row existed — a silent withdrawal nobody asked for, caught by
  // this file's own PINNED tender-list case.) Three states, documented on the helper.
  const openBillOffered = !coreRailWithheld(paymentRails, 'open_bill');
  const creditOffered = !coreRailWithheld(paymentRails, 'credit');
  // F23, closed 2026-10-14 on an owner ruling. `cash` and `card` were the two INERT
  // core rails: RestaurantPaymentsScreen renders each as an enable/disable switch
  // that persists `is_enabled` on the rail row, and nothing here read it — so the
  // switch was a control that changed nothing, which the plan classifies as worse
  // than no control.
  //
  // The ruling was to WIRE them rather than accept them as universal, on the grounds
  // that `coreRailWithheld` already encodes the nuance the "universal" framing missed:
  // three states, not two. No row for the rail (a store whose list predates it) returns
  // FALSE — the tender is offered — so a site with no EDC terminal still takes a card
  // by hand exactly as the TENDER_RAILS note says. Only an EXPLICIT `is_enabled: false`
  // hides the tender, and that is the operator's own saved switch being honoured.
  //
  // So this cannot withdraw a capability anyone did not turn off; it makes an existing
  // toggle stop lying. Same helper, same shape as `open_bill` and `credit` above.
  const cashOffered = !coreRailWithheld(paymentRails, 'cash');
  const cardOffered = !coreRailWithheld(paymentRails, 'card');
  const payLaterOffered = !coreRailWithheld(paymentRails, 'pay_later');
  const [customerReceivablesSummary, setCustomerReceivablesSummary] = useState<CustomerReceivablesSummary | null>(null);
  const [loadingReceivablesSummary, setLoadingReceivablesSummary] = useState(false);
  const [creditSettings, setCreditSettings] = useState<CreditSettingsDto | null>(null);
  /**
   * True when `getCreditSettingsScoped` REJECTED (as opposed to not having run yet).
   *
   * Every credit guard below is written `creditSettings?.enabled === false` or
   * `creditSettings && …`, so a null value silently SKIPS them: the ceiling hint and the
   * disabled notice both disappear and the cashier meets the refusal at settle instead.
   * The ceiling itself is safe — `sales_checkout.rs` re-checks it and
   * `credit_checkout_enforces_max_credit_limit_ceiling` passes — but the operator should
   * not have to learn it from a rejected sale.
   */
  const [creditSettingsFailed, setCreditSettingsFailed] = useState(false);
  // Manual QRIS shows the merchant's real static QR when the rail
  // carries one (agents-5 R2); the dialog itself says so when not.
  const manualQrString = staticQrisPayload(paymentRails);
  const [method, setMethod] = useState<PaymentMethod>('cash');
  const [otherLabel, setOtherLabel] = useState('');
  const [tendered, setTendered] = useState('');
  const [processing, setProcessing] = useState(false);
  const [done, setDone] = useState(false);
  const [changeDue, setChangeDue] = useState<Money | null>(null);
  const [customerName, setCustomerName] = useState('');
  const { selectedCustomer, notifyCustomerChange, notifyCustomerChangeRef } =
    usePaymentCustomerSelection(selectedCustomerProp, onCustomerChange);
  const [showCustomerSearch, setShowCustomerSearch] = useState(false);
  const [loyaltyAccount, setLoyaltyAccount] = useState<LoyaltyAccountWithDetails | null>(null);
  const [redeemPoints, setRedeemPoints] = useState(false);
  const [loyaltyDiscount, setLoyaltyDiscount] = useState(0n);
  const [pointsToRedeem, setPointsToRedeem] = useState(0);
  // PROMO-3: engine-exact preview of the promotion-reduced payable, from
  // the displayed cart lines. Null when no promotions are selected (or the
  // preview failed — the checkout call then validates against the
  // un-promoted total and fails closed if the splits no longer cover it).
  const [promoPreview, setPromoPreview] = useState<PreviewPromotedTotalResult | null>(null);
  const [pointsWorthMinor, setPointsWorthMinor] = useState<number | null>(null);
  const [giftCardApplied, setGiftCardApplied] = useState<{ cardNumber: string; amountMinor: number } | null>(null);

  // Same identity-churn protection for the auto-dismiss timer: consumers
  // pass onComplete/onClose as inline arrows, and parents that re-render
  // frequently (e.g. the retail POS 1-second clock) would otherwise keep
  // re-arming the dismiss timer via the effect dependency below.
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;
  const [customerSearchQuery, setCustomerSearchQuery] = useState('');
  // The roster exactly as the last list read returned it. The rows the overlay
  // renders are DERIVED from this plus customerSearchQuery (see the memo below):
  // there is deliberately no second stored list, because a stored list is a value
  // a filter can be skipped over without anything noticing. S5 pins that pair.
  const [customerRoster, setCustomerRoster] = useState<CustomerDto[]>([]);
  const [loadingCustomers, setLoadingCustomers] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const leaveCb = useRef<(() => void) | null>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const customerSearchPanelRef = useRef<HTMLDivElement>(null);
  const attemptIdRef = usePaymentAttemptId();

  const MS_300 = animDuration(300);

  // ── Error classification ───────────────────────────────────────

  /**
   * Adapt an IPC rejection to the banner's {message, retryable} shape.
   *
   * This used to be a private ~20-line English substring scan ('timeout',
   * 'declined', 'already'…) maintained beside — and below the quality of
   * — the shared boundary classifier in utils/app-error (ERR-06), which
   * reads the typed `AppError.kind`/`subKind` every command actually
   * rejects with and keyword-sniffs only genuinely untyped values. A
   * gateway that localizes its messages or words them without the
   * hardcoded substrings classified wrong HERE but right THERE; two
   * answers to one question means one of them is dead weight. The retry
   * decision now delegates; only the message keeps this screen's own
   * fallback (raw text for unrecognized shapes, safe copy otherwise —
   * plainErrorMessage, ERR-05, unchanged).
   */
  const classifyError = useCallback((err: unknown): { message: string; retryable: boolean } => {
    const errMsg = err instanceof Error ? err.message : String(err);
    return {
      message: plainErrorMessage(err, errMsg),
      retryable: classifyRetry(err) === 'retryable',
    };
  }, []);

  const animateLeave = useCallback((done: () => void) => {
    setLeaving(true);
    leaveCb.current = done;
  }, []);

  const handleLeaveEnd = useCallback(() => {
    if (!leaving) return;
    leaveCb.current?.();
    leaveCb.current = null;
    setLeaving(false);
  }, [leaving]);

  // P7-1: Swipe right on payment modal → go back to cart
  const paymentSwipe = useSwipe({
    onSwipeRight: () => {
      if (!processing && !done) animateLeave(onClose);
    },
  });

  // P7-4: Keyboard avoidance – scroll inputs into view on mobile
  const { containerRef: keyboardAvoidRef } = useKeyboardAvoidance();

  const [shortfallResult, setShortfallResult] = useState<PartialStockResult | null>(null);
  const [receiptArgs, setReceiptArgs] = useState<PrintSalesReceiptArgs | null>(null);
  const [completedSaleId, setCompletedSaleId] = useState<string | null>(null);
  const [issuingTaxInvoice, setIssuingTaxInvoice] = useState(false);

  const [paymentError, setPaymentError] = useState<{ message: string; retryable: boolean } | null>(null);

  // W5-c: the split-mode flag, the rows, the id counter behind + Add Split and
  // the three row callbacks moved verbatim to ./payment/useSplitTenderState -
  // zero parameters, and the same hook order (two useState then one useRef in
  // the same slots). The open-reset below still re-seeds the rows through
  // setSplits; autoSplitEvenly stayed HERE because its inputs
  // (effectiveTotalInCartCurrency, cartCurrency) are returned by the two hooks
  // called below, one of which consumes these very rows as an input.
  const {
    splitMode,
    setSplitMode,
    splits,
    setSplits,
    addSplit,
    removeSplit,
    updateSplit,
    splitWays,
  } = useSplitTenderState();
  const { multiCurrency, isRestaurantPos, loyaltyLicensed, giftCardsLicensed } =
    usePaymentFeatureGates();

  // A rail that loads (or reloads) to disabled while QRIS is the chosen
  // tab must not strand the cashier on a hidden surface (agents-5 R1).
  useEffect(() => {
    if (!qrisOffered && method === 'qris') setMethod('cash');
  }, [qrisOffered, method]);

  useEffect(() => {
    if (!giftCardsLicensed && method === 'gift_card') setMethod('cash');
  }, [giftCardsLicensed, method]);

  // The Open Bill tender is restaurant-only (see `isRestaurantPos` above), so a
  // method chosen while the modal was on a restaurant terminal — or chosen on a
  // modal mounted outside a restaurant scope — must not survive as a tender the
  // cashier can no longer see: Complete would submit a bill the backend now
  // refuses. Same recovery shape as the QRIS reset above.
  useEffect(() => {
    // `openBillOffered` joins the condition for the same reason the rail gate does:
    // a rail switched off under a chosen tender must not strand the cashier on a
    // hidden surface. Same recovery shape as the QRIS reset above.
    if ((!isRestaurantPos || !openBillOffered) && method === 'open_bill') setMethod('cash');
  }, [isRestaurantPos, openBillOffered, method]);

  useEffect(() => {
    // Pay Later is retail-only (store-pos) and gated by pay_later rail.
    if ((isRestaurantPos || !payLaterOffered) && method === 'pay_later') setMethod('cash');
  }, [isRestaurantPos, payLaterOffered, method]);

  useEffect(() => {
    if (!open || !sessionToken || method !== 'pay_later' || !selectedCustomer) {
      setCustomerReceivablesSummary(null);
      setLoadingReceivablesSummary(false);
      return;
    }
    let cancelled = false;
    setLoadingReceivablesSummary(true);
    getCustomerReceivablesSummaryScoped(sessionToken, selectedCustomer.id)
      .then((summary) => {
        if (!cancelled) {
          setCustomerReceivablesSummary(summary);
          setLoadingReceivablesSummary(false);
        }
      })
      .catch((err) => {
        if (!cancelled) {
          console.warn('Failed to load customer receivables summary', err);
          setLoadingReceivablesSummary(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [open, sessionToken, method, selectedCustomer]);

  useEffect(() => {
    if (!sessionToken || !open) return;
    let cancelled = false;
    getCreditSettingsScoped(sessionToken)
      .then((settings) => {
        if (cancelled) return;
        setCreditSettings(settings);
        // CLEAR the failure flag on success, or ONE transient rejection pins the warning
        // for the component's lifetime: the effect re-runs on [sessionToken, open], so a
        // later good read (a re-login, a reopened modal) would still tell the cashier the
        // store's credit limit could not be checked. Measured: without this line the
        // warning survived a successful reload.
        setCreditSettingsFailed(false);
      })
      .catch((err) => {
        // Reported, not swallowed: see creditSettingsFailed.
        console.warn('Failed to load credit settings', err);
        if (!cancelled) setCreditSettingsFailed(true);
      });
    return () => {
      cancelled = true;
    };
  }, [sessionToken, open]);

  useEffect(() => {
    if (!creditOffered && method === 'credit') {
      setMethod('cash');
    }
  }, [creditOffered, method]);

  // F23 (closed 2026-10-14): the same recovery for the two newly-wired core rails.
  // A rail switched off under a chosen tender must not strand the cashier on a
  // hidden surface — Complete would otherwise submit a tender the operator has
  // switched off. Mirrors the qris/open_bill/credit resets above.
  useEffect(() => {
    const nextMethod = methodAfterRailChange({
      cashOffered,
      cardOffered,
      creditOffered,
      qrisOffered,
      method,
    });
    if (nextMethod) setMethod(nextMethod);
  }, [cashOffered, cardOffered, creditOffered, qrisOffered, method]);

  // ── Multi-currency (FEATURES.MULTI_CURRENCY) ───────────────────────
  // Charge-currency state, the rate reads, the converter and cartCurrency
  // moved verbatim to ./payment/useMultiCurrency (slice W5-a). It returns
  // thirteen values and writes none of the shell atoms; the totals that convert
  // through it stay here because their other inputs (loyalty, promo preview,
  // the displayed cart, the tendered string) are not currency data.
  // Both are returned by useMultiCurrency below and were declared far below the call
  // site before the W5-a slice; nothing above it read them, so their first read is
  // still the promoted/unpromoted total memos further down.
  const {
    currencies,
    selectedCurrency,
    setSelectedCurrency,
    baseCurrency,
    cartCurrency,
    effectiveRateInfo,
    convertToChargeCurrency,
    rateUnknown,
currenciesUnknown,
baseCurrencyUnknown,
retryCurrencyLoad,
    retryRateRead,
  } = useMultiCurrency({
    open,
    multiCurrency,
    sessionToken,
    totalCurrency: total.currency,
  });

  useEffect(() => {
    if (open) {
      // Fresh open = fresh checkout attempt: re-mint the idempotency id so
      // a reused mount cannot carry the previous basket's key into this one.
      attemptIdRef.current = crypto.randomUUID();
      setMethod('cash');
      setOtherLabel('');
      setTendered('');
      setProcessing(false);
      setDone(false);
      setChangeDue(null);
      setPaymentError(null);
      setSplitMode(false);
      setShowQr(false);
      setQrReference('');
      setShortfallResult(null);
      setReceiptArgs(null);
      setCompletedSaleId(null);
      setGiftCardApplied(null);
      setIssuingTaxInvoice(false);
      setSelectedCurrency(total.currency);
      setCustomerSearchQuery('');
      setCustomerRoster([]); // the derived rows are empty with it — no second list to clear
      setSplits([
        { id: 1, method: 'cash', otherLabel: '', amountMinor: '', giftCardNumber: '' },
        { id: 2, method: 'card', otherLabel: '', amountMinor: '', giftCardNumber: '' },
      ]);
      // Only clear the customer if the parent did NOT explicitly provide a selectedCustomer prop.
      // If selectedCustomerProp is undefined, the parent expects us to manage the customer internally.
      // If it's null or a CustomerDto, the parent is controlling the customer selection.
      if (selectedCustomerProp === undefined) {
        notifyCustomerChangeRef.current(null);
      }
    }
    // onCustomerChange is intentionally omitted: it is routed through
    // notifyCustomerChangeRef, so depending on it here would re-run this
    // reset (and wipe the tendered amount) on every parent re-render.
    // setShowQr / setQrReference / setSelectedCurrency stay off this list: the
    // array is evaluated during render and the hook calls that create them are
    // BELOW this effect, so listing them is a use-before-declaration error — and
    // a no-op anyway, since a useState dispatcher never changes identity. The
    // reset still fires only on open / charge-currency / controlled-customer
    // changes (W3-c + W5-a).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, total.currency, selectedCustomerProp]);

  // A staged gift card belongs to the gift-card tender only. `giftCardApplied`
  // feeds the completion payload's gift-card tender, so switching to cash (or
  // any other method) after an Apply would otherwise carry the card into the
  // next sale. The applied amount also sat in `tendered` — the cash box — so
  // clear both the moment the method leaves `gift_card`.
  useEffect(() => {
    if (method !== 'gift_card') {
      setGiftCardApplied(null);
      setTendered('');
    }
  }, [method]);

  useEffect(() => {
    if (!showCustomerSearch) return;
    if (!sessionToken) {
      // Customer data is store-scoped. Never fall back to the legacy global
      // command when this modal is rendered outside an authenticated scope.
      setCustomerRoster([]);
      setLoadingCustomers(false);
      return;
    }
    setLoadingCustomers(true);
    listCustomersScoped(sessionToken)
      // Writes the ROSTER only. The list the overlay shows is derived from it
      // below, so this can no longer publish an unfiltered result over a filter
      // that is still in the input.
      .then((customers) => {
        setCustomerRoster(customers);
      })
      .catch(() => { addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-customers-failed'), type: 'error' }); setCustomerRoster([]); })
      .finally(() => setLoadingCustomers(false));
  }, [showCustomerSearch, sessionToken, addToast, l10nRef]); // l10n via ref — stable dep chain

  // The rows the overlay renders are a DERIVED value, not a second stored list.
  // The predicate below is the old filter effect's, unchanged, now over the roster
  // state and the query as its two real inputs. As an effect writing
  // customerSearchResults it could not be trusted to re-run: on a close and
  // re-open the fetch resolves the roster again while neither of the effect's two
  // deps (showCustomerSearch, customerSearchQuery) has changed, so the input kept
  // the surviving filter and the list showed everybody. Deriving makes that pair
  // unrepresentable — rows are always f(roster, query).
  const customerSearchResults = useMemo(() => {
    const customers = customerRoster;
    const q = customerSearchQuery.trim().toLowerCase();
    if (!q) {
      return customers;
    }
    return customers.filter(
      (c) =>
        c.name.toLowerCase().includes(q) ||
        (c.phone && c.phone.includes(q)) ||
        (c.email && c.email.toLowerCase().includes(q)),
    );
  }, [customerRoster, customerSearchQuery]);

  // W5-b: the ten-memo tender/split derivation cluster moved verbatim to
  // ./payment/useTenderMath - nine plain-data inputs, no dep array changed.
  // tenderSnapshot and canComplete stayed here on purpose (3 and 4 exclusive inputs).
  const {
    totalMinor,
    effectiveTotalMoney,
    unpromotedTotalInCartCurrency,
    effectiveTotalInCartCurrency,
    lineItemsInCartCurrency,
    tenderedMinorInCartCurrency,
    sufficient,
    change,
    tenderedUnparseable,
    splitTotals,
    splitComplete,
  } = useTenderMath({
    total,
    lineItems,
    promoPreview,
    loyaltyDiscount,
    cartCurrency,
    convertToChargeCurrency,
    tendered,
    method,
    splits,
  });

  // MONEY-25: `rateUnknown` is only ONE of the two ways a charge currency can arrive
  // unconverted. A pair with no rate at all (no CUR-04 row, nothing in the in-memory
  // list) leaves `effectiveRateInfo` null while `rateUnknown` stays FALSE — and
  // `convertToChargeCurrency` then returns the base integer unchanged while
  // `cartCurrency` has already switched. The operator reads "USD" over an IDR total
  // (1,500,000 becomes "USD 1,500,000.00") and the settle gate only asked about a
  // FAILED read, so it armed. `tenderSnapshot` keys on `effectiveRateInfo` too, so the
  // sale would carry the charge currency with no base figures. One flag, both cases.
  const chargeRateMissing = isChargeRateMissing(cartCurrency, total.currency, effectiveRateInfo);

  // MONEY-24: the CASH TENDER PANEL is a currency-literal widget — it turns money
  // into the decimal text a cashier could retype, so its exponent must be the
  // exponent of the field it writes into. `tendered` is parsed at `cartCurrency`
  // (useTenderMath), while `total` is the BASE-currency Money. Handing `total` to
  // the panel meant a base-IDR / charge-USD sale showed Rp notes and wrote "162500"
  // into a USD field: parsed as $162,500.00, and `tenderedMinor` (persisted on
  // complete at :4230) was 200,000x the cash collected. The panel now gets the
  // payable in the charge currency, and no preset list (presets are denominated in
  // the base currency, so they cannot be reused across currencies — the panel falls
  // back to `defaultTenderPresets(cartCurrency)`).
  const tenderPayable = useMemo<Money>(
    () => ({ minor_units: effectiveTotalInCartCurrency, currency: cartCurrency }),
    [effectiveTotalInCartCurrency, cartCurrency],
  );

  // TWO values, because the two consumers below need different things and a single
  // variable cannot be both.
  //
  // `storedMethod` goes to `completeSaleScoped({ paymentMethod })`, i.e. the DB
  // column, whose CHECK constraint requires the lowercase enum ('cash', 'card',
  // 'qris', 'other'). `bbc530642` established that and is correct for this value.
  //
  // `methodLabel` goes to the RECEIPT (`buildCompletedSaleReceipt`, rendered
  // verbatim by ReceiptPreview.tsx:351 and printed for the customer). It must be
  // human-readable.
  const storedMethod = useMemo(
    () =>
      splitMode
        ? 'split'
        : method === 'other'
          ? (otherLabel.trim().toLowerCase() || 'other')
          : method.toLowerCase(),
    [splitMode, method, otherLabel],
  );

  const methodLabel = useMemo(
    () =>
      splitMode
        ? 'Split'
        : method === 'other'
          ? (otherLabel.trim() || 'Other')
          : method === 'qris'
            ? resolveTenderDisplayName('qris', paymentRails, activeMarketProfile, 'QRIS')
            : method.toUpperCase(),
    [splitMode, method, otherLabel, paymentRails, activeMarketProfile],
  );

  useEffect(() => {
    // Entitlement first, and the same three resets the no-customer branch below
    // performs: with the feature off there is no account, and a stale account
    // left in state would carry redeemPoints / loyaltyDiscount with it - a
    // discount that moves Total Due while nothing on screen can cancel it.
    if (!loyaltyLicensed) {
      setLoyaltyAccount(null);
      setRedeemPoints(false);
      setLoyaltyDiscount(0n);
      return;
    }
    if (selectedCustomer) {
      if (!sessionToken) {
        setLoyaltyAccount(null);
        // The other two resets here are not optional. Without a session there
        // is no account to redeem against, and redeemPoints/loyaltyDiscount
        // outlive the token: PosScreen spreads the prop conditionally
        // (`{...(sessionToken ? { sessionToken } : {})}`) while the modal stays
        // mounted, so a cleared session leaves a discount that still moves
        // Total Due with nothing on screen able to cancel it.
        setRedeemPoints(false);
        setLoyaltyDiscount(0n);
        return;
      }
      getLoyaltyAccount(sessionToken, selectedCustomer.id)
        .then((account) => {
          setLoyaltyAccount(account);
          if (account && account.account.points > 0) {
            setRedeemPoints(false);
            setLoyaltyDiscount(0n);
          }
        })
        .catch(() => { addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-loyalty-failed'), type: 'error' }); setLoyaltyAccount(null); });
    } else {
      setLoyaltyAccount(null);
      setRedeemPoints(false);
      setLoyaltyDiscount(0n);
    }
  }, [selectedCustomer, sessionToken, addToast, loyaltyLicensed, l10nRef]); // l10n via ref — stable dep chain

  // Measured and LEFT UNGUARDED on purpose, unlike the four sibling fixes
  // (CurrencyContext 51c86e9e8, SettingsContext 09ac4df43, BrandContext
  // 184fcc75e, ShiftBar 88415f10f). The deps name sessionToken, so a store
  // switch CAN overlap two of these reads -- the overlap is real. What is not
  // real is the consequence, and that is what decided it:
  //
  //   pointsWorthMinor is the value of the BALANCE, and it is read at exactly one
  //   place -- the parenthesised worth beside the points figure in
  //   LoyaltyTenderPanel:164. It is a LABEL.
  //
  // The money is moved by pointsToRedeem, and that is seeded from
  //   loyaltyAccount.account.points (the redeem-start handler in this file),
  //   NOT from this valuation. A stale worth therefore mislabels the balance and
  //   nothing else -- it cannot reach the discount, the tender math, the Settle
  //   button or the redemption payload.
  //
  // So the fix belongs where the consequence is, and adding a token here would be
  //   the seventh guard in a class whose running cost is now a comment per site.
  //   If this stops being display-only -- if a caller ever seeds pointsToRedeem
  //   from the worth -- this effect becomes money and needs the guard with it.
  useEffect(() => {
    if (loyaltyAccount?.account && loyaltyAccount.account.points > 0) {
      if (!sessionToken) {
        setPointsWorthMinor(null);
        return;
      }
      getPointsValue(sessionToken, loyaltyAccount.account.points)
        .then(setPointsWorthMinor)
        .catch(() => { addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-points-value-failed'), type: 'error' }); setPointsWorthMinor(null); });
    } else {
      setPointsWorthMinor(null);
    }
  }, [loyaltyAccount, sessionToken, addToast, l10nRef]); // l10n via ref — stable dep chain

  useEffect(() => {
    if (!redeemPoints || pointsToRedeem <= 0) {
      setLoyaltyDiscount(0n);
      return;
    }
    let cancelled = false;
    if (!sessionToken) {
      // Same reasoning as the account effect above: without a session this
      // effect cannot recompute the discount, so the stale one must go rather
      // than survive. Clearing here rather than relying on `redeemPoints`
      // being false is deliberate -- that guard is not reached here, because
      // the one above only resets when redeemPoints is ALREADY off.
      setLoyaltyDiscount(0n);
      return;
    }
    getPointsValue(sessionToken, pointsToRedeem)
      .then((val) => {
        if (!cancelled) {
          const discount = BigInt(val);
          setLoyaltyDiscount(discount > totalMinor ? totalMinor : discount);
        }
      })
      .catch(() => { /* points value calc is best-effort */ });
    return () => { cancelled = true; };
  }, [pointsToRedeem, redeemPoints, totalMinor, sessionToken]);

  // PROMO-3: keep the engine preview in sync with the displayed cart.
  // The backend cart doesn't exist yet (it is materialized at the confirm
  // step), so the preview runs over the raw lines — the same cart → sale →
  // tax → engine sequence the checkout call performs.
  useEffect(() => {
    if (!open || !sessionToken || !promotionIds || promotionIds.length === 0) {
      setPromoPreview(null);
      return;
    }
    let cancelled = false;
    const args = {
      lines: lineItemsInCartCurrency.map((l) => ({
        sku: l.sku,
        qty: l.qty,
        unitPriceMinor: l.unit_price.minor_units,
        unitPriceCurrency: l.unit_price.currency,
      })),
      discountPercent,
      promotionIds,
      // The previewed payable must match what checkout will charge, and checkout
      // includes the tip and the service charge.
      tipMinor,
      serviceChargeMinor,
    };
    if (args.lines.length === 0) {
      setPromoPreview(null);
      return;
    }
    previewPromotedTotalFromLinesScoped(sessionToken, args)
      .then((r) => {
        if (!cancelled) setPromoPreview(r);
      })
      .catch(() => {
        // Preview is best-effort display support: fall back to the
        // un-promoted total. The checkout call re-validates everything
        // server-side and fails closed on any mismatch.
        if (!cancelled) setPromoPreview(null);
      });
    return () => {
      cancelled = true;
    };
  }, [open, sessionToken, promotionIds, lineItemsInCartCurrency, discountPercent, tipMinor, serviceChargeMinor]);

  // CUR-02: snapshot of what the customer actually paid — tip/service are
  // always sent; base-currency fields appear only when the charge
  // currency differs from the sale's base currency. Shared by the QRIS
  // path, the main path, and the FRONTEND-04 shortfall retry so all three
  // settle with identical tender metadata.
  const tenderSnapshot = useMemo(
    () => ({
      tipMinor,
      serviceChargeMinor,
      ...(cartCurrency !== total.currency && effectiveRateInfo
        ? {
            baseCurrency: total.currency,
            baseTotalMinor: total.minor_units,
            // MONEY-01: persist the ORIGINAL fixed-point integer (or its
            // exact reciprocal for inverse pairs) instead of round-tripping
            // the float display rate through 1e6.
            tenderRateMillionths: effectiveRateInfo.inverted
              ? reciprocalMillionths(effectiveRateInfo.rate_millionths)
              : effectiveRateInfo.rate_millionths,
          }
        : {}),
    }),
    [tipMinor, serviceChargeMinor, cartCurrency, total.currency, total.minor_units, effectiveRateInfo],
  );

  // Restaurant coursing: publish one `order.course_fired` per course the
  // waiter fired, after the KDS fan-out created the tickets. Grouped from
  // the local lines' `coursingStatus` (the backend cart is materialized at
  // checkout, so there is no pre-checkout fire to publish). Best-effort:
  // the sale is already committed — a publish failure warns, never fails
  // the checkout. `displayNumber` comes from the fan-out ticket; when no
  // ticket exists for the sale it stays null.
  const publishFiredCourses = useCallback(
    async (saleId: string, orders: { display_number: number | null }[]) => {
      const fired = lineItems.filter((l) => l.coursingStatus === 'fired' && l.courseId);
      if (fired.length === 0 || !sessionToken) return;
      const byCourse = new Map<string, typeof fired>();
      for (const line of fired) {
        const list = byCourse.get(line.courseId!);
        if (list) list.push(line);
        else byCourse.set(line.courseId!, [line]);
      }
      const displayNumber = orders.length > 0 ? (orders[0]?.display_number ?? null) : null;
      for (const [courseId, courseLines] of byCourse) {
        try {
          await publishCourseFiredScoped(sessionToken, {
            saleId,
            courseId,
            displayNumber,
            items: courseLines.map((l) => ({ sku: l.sku, qty: l.qty, name: l.name ?? l.sku })),
          });
        } catch (fireErr) {
          console.error('publishCourseFired failed', fireErr);
          addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-kds-failed'), type: 'warning' });
        }
      }
    },
    [lineItems, sessionToken, addToast, l10nRef],
  );

  // Shared gateway-tender front half (manual QRIS, Auto QRIS, EDC card):
  // cart -> discount -> lines -> complete. The caller's split metadata
  // decides the settlement story: manual QRIS passes its cashier-asserted
  // reference + 'completed', Auto completes as 'pending' FIRST so the cloud
  // charge can bind to the real sale id (the ledger's queued finalize_sale
  // then addresses a sale the device actually has), and EDC completes
  // 'captured' with the terminal's transaction fields.
  // ── ONE KDS ORDER FETCH, TWO CALL SITES (2026-10-19) ──────────────────────
  //
  // The QR and terminal paths each used to call `createKdsOrderFromSaleScoped`
  // directly and each had its OWN error story: one bare await inside the table-claim
  // `try` (whose catch only speaks about the table), one with a local `.catch`. Both
  // now go through this helper so the failure shape cannot drift again — the reported
  // defect was exactly that drift: `orders is not iterable` reaching the console as
  // "createKdsOrderFromSale failed" with no order in hand, and no toast at all on the
  // path whose catch belonged to the table.
  //
  // Returns [] for ANY unusable answer (rejection, or a non-array payload), because
  // every downstream consumer — `printKitchenChits`, `publishFiredCourses` — iterates.
  // The caller decides how loud to be; this never throws.
  const loadKdsOrders = useCallback(
    async (
      saleId: string,
      { sessionToken: token, onError }: {
        sessionToken: string | null | undefined;
        onError: (e: unknown) => void;
      },
    ): Promise<KdsOrder[]> => {
      if (!token) return [];
      try {
        const orders = await createKdsOrderFromSaleScoped(token, saleId);
        return Array.isArray(orders) ? orders : [];
      } catch (kdsErr) {
        onError(kdsErr);
        return [];
      }
    },
    [],
  );

  const printKitchenChits = useCallback(
    async (orders: Array<{ id: string }>) => {
      if (!autoPrintKitchen || !sessionToken) return;
      for (const order of orders) {
        try {
          await printKdsChitScoped(sessionToken, order.id);
        } catch (chitErr) {
          // Non-fatal, but NOT silent. The sale is already complete and must not be
          // undone by a printer, which is why this does not throw — but a chit that
          // never printed means the kitchen has no ticket, and only the cashier can
          // fix that. The console alone was not enough: measured, a rejected
          // printKdsChitScoped left the operator with an empty toast area and no way
          // to know the kitchen was blind to the order. The sibling
          // `publishCourseFired` catch 20 lines above toasts for exactly this reason,
          // and `payment-toast-kds-failed` already exists in both bundles with the
          // right words ('notify the kitchen manually').
          console.error('printKdsChitScoped failed', order.id, chitErr);
          addToast({
            message: requiredLocalized(l10nRef.current, 'payment-toast-kds-failed'),
            type: 'warning',
          });
        }
      }
    },
    [autoPrintKitchen, sessionToken, addToast, l10nRef],
  );

  const buildGatewaySale = useCallback(
    // `gatewayStatus` is the CLOSED union (ADR-64 D4), not `string`. This is the
    // function every tender hook calls, so typing it here is the guard that stops a
    // fourth site writing a value the `payments.gateway_status` CHECK rejects.
    async (split: { method: string; gatewayReference: string; gatewayStatus: GatewayStatus; gatewayResponse: string }) => {
      const cartId = await createPaymentCart({
        sessionToken,
        cartCurrency,
        discountPercent,
        discountLabel,
        lineItemsInCartCurrency,
      });

      const serialNumberArgs = serialNumberArgsFor({ serialNumbers, lineItems });
      // CUR-02: snapshot the base currency / total / rate for the QRIS
      // settlement payload too. Tip/service always sent.
      // FRONTEND-04: shared tenderSnapshot memo (see component scope).
      return completeSaleScoped(sessionToken!, {
            cartId,
            paymentMethod: split.method,
            tenderedMinor: null,
            // COR-7: the scan-and-wait flow is ONE checkout attempt. The QR
            // was generated under this attempt's id (attemptIdRef only
            // re-mints on an open transition, so it is the same id the QR
            // generation ran under), and the confirm callback can legally
            // fire MORE than once for one QR — a poll that returns pending
            // and then succeeds twice. Every firing carries the same id, so
            // the backend's replay guard answers the second settlement with
            // the FIRST receipt instead of ringing a second sale.
            attemptId: attemptIdRef.current ?? undefined,
            ...(selectedCustomer ? { customerId: selectedCustomer.id } : {}),
            ...(serialNumberArgs && serialNumberArgs.length > 0 ? { serialNumbers: serialNumberArgs } : {}),
            paymentSplits: [
              {
                method: split.method,
                amountMinor: effectiveTotalInCartCurrency,
                gatewayReference: split.gatewayReference,
                gatewayStatus: split.gatewayStatus,
                gatewayResponse: split.gatewayResponse,
              },
            ],
            // PROMO-3: the engine re-applies and re-validates server-side.
            ...(promotionIds && promotionIds.length > 0 ? { promotionIds } : {}),
            // F2-6: the client's estimate claim — absent (falsy) means
            // the tax was freshly computed and no stamp is requested.
            ...(taxEstimated ? { taxEstimated: true } : {}),
            ...tenderSnapshot,
          } as CompleteSaleScopedArgs);
    },
    [sessionToken, cartCurrency, discountPercent, discountLabel, lineItems,
     lineItemsInCartCurrency, serialNumbers, selectedCustomer, promotionIds,
     effectiveTotalInCartCurrency, tenderSnapshot, taxEstimated, attemptIdRef],
  );

  // Shared QRIS tail (manual + Auto): server read-back for the receipt,
  // KDS ticket, ADR-20 finalize, loyalty redemption, done. Throws after
  // surfacing so the caller's catch classifies once. `voidOnFinalizeFailure`
  // splits the two flows' risk: manual's payment was only asserted, so a
  // failed finalize voids the pending sale; Auto's payment is REAL at the
  // gateway by then, so the sale must stay pending — the queued
  // finalize_sale from the settlement webhook completes it on the next
  // sync apply instead.
  const settleGatewaySale = useCallback(
    async (
      saleResult: Awaited<ReturnType<typeof completeSaleScoped>>,
      voidOnFinalizeFailure: boolean,
      tenderInfo?: { method?: string; reference?: string | null; cardLastFour?: string | null },
    ) => {
      try {
        // ADR #7: read the sale back from the same store completeSaleScoped just wrote it to.
        // The value feeds the receipt preview, so an ambient read here showed a customer a
        // total fetched from a different store than the one they had just paid into.
        const completedSale = sessionToken
          ? await getSaleScoped(sessionToken, saleResult.saleId)
          : await Promise.reject(new Error('sales read unavailable: no session token'));

        setCompletedSaleId(saleResult.saleId);
        setReceiptArgs(buildCompletedSaleReceipt({
          saleId: saleResult.saleId,
          saleTotal: saleResult.total,
          completedSale,
          cartLines: lineItemsInCartCurrency,
          cartCurrency,
          taxExclusive: cartTaxExclusive,
          fallbackTotalMinor: effectiveTotalInCartCurrency,
          storeTz,
          locale: numLocale,
          // The one field this site and the direct-checkout site below really
          // do differ: a gateway sale defaults to a single QRIS tender with no change,
          // or takes explicit tender details (e.g. Card with authCode and cardLast4 for EDC).
          payments: [
            {
              method: tenderInfo?.method ?? resolveTenderDisplayName('qris', paymentRails, activeMarketProfile, 'QRIS'),
              amount: { minorUnits: effectiveTotalInCartCurrency, currency: cartCurrency },
              change: null,
              reference: tenderInfo?.reference ?? null,
              cardLastFour: tenderInfo?.cardLastFour ?? null,
            },
          ],
          tableNumber,
          marketProfile: activeMarketProfile,
          customerName: selectedCustomer?.name,
        }));
      } catch {
        // Sale fetch may fail in edge cases — non-blocking.
      }

      await claimTableAndRunKds({
        sessionToken,
        tableNumber,
        orderType,
        saleId: saleResult.saleId,
        addToast,
        l10nRef,
        loadKdsOrders,
        printKitchenChits,
        publishFiredCourses,
        onKdsFailure: () => {
          addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-kds-failed'), type: 'warning' });
        },
      });

      // ADR-20: Finalize the pending sale after QR confirmation
      await finalizeCompletedSale({
        sessionToken,
        saleId: saleResult.saleId,
        voidOnFinalizeFailure,
        addToast,
        l10nRef,
        onFinalizeFailure: () => {
          addToast({ message: requiredLocalized(l10nRef.current, 'payment-toast-finalize-failed'), type: 'error' });
        },
      });

      toastStockWarnings({ saleResult, addToast, l10nRef });

      await redeemLoyaltyIfNeeded({
        loyaltyAccount,
        redeemPoints,
        loyaltyDiscount,
        selectedCustomer,
        sessionToken,
        saleId: saleResult.saleId,
        onRedeemFailure: () => {
          addToast({
            message: requiredLocalized(l10nRef.current, 'payment-toast-loyalty-redeem-failed'),
            type: 'warning',
          });
        },
      });

      setDone(true);
    },
    // orderType is READ in this callback (the dine-in-only table claim) and so must
    // be listed: without it the callback closes over the value from the render that
    // created it, and a cashier who switches Dine-In -> Takeaway after mount would
    // still take the dine-in branch and claim a table.
    [sessionToken, lineItemsInCartCurrency, cartCurrency, tableNumber, orderType, addToast,
     loyaltyAccount, redeemPoints, loyaltyDiscount, selectedCustomer, effectiveTotalInCartCurrency,
     publishFiredCourses, activeMarketProfile, paymentRails, printKitchenChits, loadKdsOrders, cartTaxExclusive,
    // PAPER-DATE-NOT-STORE-DAY-01: the receipt date line reads both.
    storeTz, numLocale, l10nRef],
  );

  // ── Manual QRIS (gateway tender, cashier-asserted reference) ─────────
  // State + both ends of the dialog moved verbatim to ./payment/useGatewayQr
  // (slice W3-c), called from where handleQrConfirmed was — BELOW the shared
  // gateway front/tail halves it receives, since those stay defined once here
  // for all three gateway tenders (see ./payment/useGatewayQr for why).
  // showQr/qrReference moved down with the handlers; their dispatchers come
  // back up so the open-reset effect and the dialog's onClose keep their text.
  const {
    showQr,
    qrReference,
    handleQrPay,
    handleQrConfirmed,
    setShowQr,
    setQrReference,
  } = useGatewayQr({
    buildGatewaySale,
    settleGatewaySale,
    classifyError,
    setProcessing,
    setPaymentError,
    l10nRef,
    addToast,
  });

  // ── QRIS Auto (dynamic Midtrans charge, agents-3) ────────────────
  // State + handlers moved verbatim to ./payment/useAutoQr (slice W3-a). The
  // shell keeps the shared atoms this phase reads — processing, paymentError,
  // the attempt id, the localized bundle ref, the gateway front/tail halves
  // and the charge total — and passes them down, so this slice stays
  // independently revertible. The JSX below and the tender-button
  // `autoQr !== null` guards are untouched.
  const {
    autoQr,
    handleDynamicQrPay,
    handleAutoReissue,
    handleAutoCancel,
    handleAutoConfirmed,
    handleAutoPoll,
  } = useAutoQr({
    sessionToken,
    effectiveTotalInCartCurrency,
    attemptIdRef,
    l10nRef,
    buildGatewaySale,
    settleGatewaySale,
    classifyError,
    setProcessing,
    setPaymentError,
    addToast,
  });

  // ── EDC card-present (agents-3 3.2) ────────────────────────────────
  // Capture-first, the mirror of QRIS-Auto's pending-first: the terminal
  // needs no sale_id, so money is authorized+captured BEFORE any sale is
  // built and every failed branch behind the capture leaves no orphaned
  // pending sale to void. The inverse risk (captured, then the app dies
  // before complete_sale) is the accepted one — it reconciles through the
  // terminal's own journal, and the pre-flight + decline paths never touch
  // the ledger at all.
  // B1: the edc phase atom, its preflight/waiting/declined writer and the
  // dismiss handler moved verbatim to ./payment/useEdcTenderPhase - the seam is
  // acyclic because every writer and every reader of this atom sits BELOW both
  // money hooks, so no value has to cross the boundary that held autoSplitEvenly
  // in place. The overlay JSX and the terminalPending read still consume `edc`
  // from here, and the gateway front/tail stay shell-owned and are passed down
  // exactly as useGatewayQr and useAutoQr receive them.
  const {
    edc,
    handleTerminalPay,
    handleTerminalDismiss,
    terminals: edcTerminals,
    selectedTerminalId: edcSelectedTerminalId,
    setSelectedTerminalId: setEdcSelectedTerminalId,
    terminalFailed: edcTerminalFailed,
    clearTerminalFailed: clearEdcTerminalFailed,
  } = useEdcTenderPhase({
    sessionToken,
    effectiveTotalInCartCurrency,
    cartCurrency,
    buildGatewaySale,
    settleGatewaySale,
    l10nRef,
    addToast,
    setProcessing,
  });

  // Leaving the card tender abandons that route's failure, so Complete is not
  // left blocked for a method the cashier has moved on from.
  useEffect(() => {
    if (method !== 'card') clearEdcTerminalFailed();
  }, [method, clearEdcTerminalFailed]);

  const autoSplitEvenly = useCallback(() => {
    // W5-d: the arithmetic itself moved verbatim to ./payment/splitDistribution -
    // same Math.floor base, same exact remainder on the LAST row only, same
    // exponent-explicit digit placement, and the same count === 0 outcome (no row
    // is written). What is left here is the two reads the boundary forces into the
    // shell (the total the money hook returns, the currency the multi-currency
    // hook returns, the row count the split hook owns) and the write.
    const literals = distributeEvenly(
      effectiveTotalInCartCurrency,
      splits.length,
      minorUnitExponent(cartCurrency),
    );
    // PATCH, never rebuild: method and otherLabel survive the rewrite, so an
    // `other` row labelled "voucher" keeps both after Split Evenly.
    setSplits((prev) =>
      prev.map((s, i) => ({ ...s, amountMinor: literals[i] ?? s.amountMinor })),
    );
  // setSplits is now an import from ./payment/useSplitTenderState rather than a
  // useState dispatcher declared in this file, so the rule can no longer prove it
  // stable and asks for it. It is stable - it IS the dispatcher, returned through
  // the hook - so listing it cannot re-fire this callback on any render; the value
  // and the identity of the array are unchanged in behaviour.
  }, [splits.length, effectiveTotalInCartCurrency, cartCurrency, setSplits]);

  const handleSplitWays = useCallback((ways: number) => {
    const literals = distributeEvenly(
      effectiveTotalInCartCurrency,
      ways,
      minorUnitExponent(cartCurrency),
    );
    splitWays(ways, literals);
  }, [effectiveTotalInCartCurrency, cartCurrency, splitWays]);

  // LOYALTY-TENDER-NOT-IN-SALE-01: a points discount never reaches the sale.
  // The checkout records ONE tender for the full sale total, while the split or
  // gateway payload is built from the DISCOUNTED payable - so it sums short and
  // `validate_payment_splits_cover_total` refuses it. On the card path the
  // terminal has already been charged by then, with no void. Refuse the
  // combination here, before anything moves; the root repair is filed OPEN on
  // the register (docs/records/findings/audit-open-findings.md).
  const pointsBlock = useMemo(
    () => pointsTenderBlock(loyaltyDiscount, splitMode, method),
    [loyaltyDiscount, splitMode, method],
  );

  const refusePointsTender = useCallback(() => {
    addToast({ message: requiredLocalized(l10nRef.current, 'payment-points-cash-only'), type: 'warning' });
  }, [addToast, l10nRef]);

  const canComplete = useMemo(
    () =>
      canCompletePayment({
        rateUnknown,
        chargeRateMissing,
        pointsBlock: !!pointsBlock,
        splitMode,
        splitComplete,
        hasUnnumberedGiftCardSplit: splits.some(
          (s) => s.method === 'gift_card' && s.giftCardNumber.trim() === '',
        ),
        method,
        otherLabel,
        customerName,
        orderType,
        tableNumber,
        creditOffered,
        creditSettings,
        totalMinorUnits: total.minor_units,
        isRestaurantPos,
        payLaterOffered,
        hasSelectedCustomer: !!selectedCustomer,
        sufficient,
        cashOffered,
        qrReference,
        cardOffered,
        edcTerminalFailed,
        giftCardApplied,
        effectiveTotalInCartCurrency,
      }),
    // orderType is read by the open-bill dine-in table arm and so must be
    // listed: without it this memo closes over the render-time value, and a cashier
    // who switches Dine-In -> Takeaway after mount would still be allowed to open a
    // bill on a table number. THIRD occurrence of this exact trap in this area
    // (see PosScreen's release guard and PaymentModal's claim guard), which is why
    // the class sweep asserts the rule positively rather than trusting each site.
    [rateUnknown, chargeRateMissing, pointsBlock, splitMode, splitComplete, splits, method, otherLabel, sufficient, customerName, tableNumber, orderType, qrReference, creditOffered, creditSettings, total.minor_units, edcTerminalFailed, cashOffered, cardOffered, isRestaurantPos, payLaterOffered, selectedCustomer, giftCardApplied, effectiveTotalInCartCurrency],
  );

  /**
   * Print one kitchen chit per KDS order, when the merchant asked for it (F20).
   *
   * Defined ONCE and called from both checkout paths (cash/SplitTender and the QRIS
   * auto path), because those two branches each carry their own catch — a helper
   * duplicated across them is how one site keeps working while the other silently
   * stops, the failure the `PosScreenCoreFlow` comment at :618-620 already records for
   * the create call.
   *
   * Never throws. A failed chit must not fail the sale, suppress the remaining
   * tickets, or make the caller skip `publishFiredCourses` — the sale is already
   * committed and the kitchen ticket is recoverable; the money is not.
   */

  /**
   * The tender list the sale settles with.
   *
   * ADR-82: a gift card is a TENDER inside the sale, so its card number has to
   * reach `complete_sale_scoped` as that split's `gatewayReference` — the field
   * the settlement (`settle_gift_card_tenders_in_tx`,
   * crates/kasirmu-core/src/db/sales_checkout.rs) debits the card from, inside
   * the same transaction that writes the sale and its payments rows. There is no
   * second debit call to make afterwards.
   *
   * Built once because TWO callers send it: the settlement itself, and the
   * stock-shortfall retry, which must resend the SAME tenders for the same
   * attempt.
   *
   * `currency` is a parameter rather than a closed-over value on purpose: the
   * two call sites have always parsed the rows at different exponents (the
   * settlement at `cartCurrency`, the retry at the sale's base
   * `total.currency`). That inconsistency is a separate money change; this
   * helper must not alter a single non-gift-card amount on its way through.
   */
  const buildTenderSplits = useCallback(
    (currency: string): PaymentSplitArg[] | undefined => {
      if (splitMode) {
        return splits.map((s) => {
          const split: PaymentSplitArg = {
            method: s.method === 'other' ? (s.otherLabel.trim().toLowerCase() || 'other') : s.method.toLowerCase(),
            amountMinor: parseMoneyInput(s.amountMinor || '0', currency) ?? 0,
          };
          // Only a gift-card tender names a card; every other row keeps exactly
          // the two fields it sent before.
          if (s.method === 'gift_card') split.gatewayReference = s.giftCardNumber.trim();
          return split;
        });
      }
      // The gift-card TAB is the same tender with one row: the panel stages the
      // card and the amount, and the settlement does the rest.
      if (method === 'gift_card' && giftCardApplied) {
        return [
          {
            method: 'gift_card',
            amountMinor: giftCardApplied.amountMinor,
            gatewayReference: giftCardApplied.cardNumber,
          },
        ];
      }
      return undefined;
    },
    [splitMode, splits, method, giftCardApplied],
  );

  const complete = useCallback(async () => {
    setProcessing(true);

    try {
      // ── Open Bill: save cart without payment ──────────────
      if (method === 'open_bill') {
        await completeOpenBill({
          customerName,
          orderType,
          tableNumber,
          lineItems,
          discountPercent,
          discountLabel,
          tipPercent,
          serviceChargeEnabled,
          serviceChargePercent,
          cartTaxMinor,
          total,
          sessionToken,
          deductionLocationId,
        });
        setDone(true);
        return;
      }


      const cartId = await createPaymentCart({
        sessionToken,
        cartCurrency,
        discountPercent,
        discountLabel,
        lineItemsInCartCurrency,
      });
      // ADR-82: gift-card tenders travel in this array, card number included —
      // the sale completion debits the card inside its own transaction.
      const paymentSplits = buildTenderSplits(cartCurrency);

      // TWO values, because the two consumers below need different things and a single
      // variable cannot be both.
      //
      // `storedMethod` goes to `completeSaleScoped({ paymentMethod })`, i.e. the DB
      // column, whose CHECK constraint requires the lowercase enum ('cash', 'card',
      // 'qris', 'other'). `bbc530642` established that and is correct for this value.
      //
      // `methodLabel` goes to the RECEIPT (`buildCompletedSaleReceipt`, rendered
      // verbatim by ReceiptPreview.tsx:351 and printed for the customer). It must be
      // human-readable. That commit lowercased this one too, so a cash sale started
      // printing 'cash' where it had printed 'CASH'. The two were the same variable;
      // they are not the same fact.
      // `storedMethod` and `methodLabel` are derived at COMPONENT scope (see the memo
      // near `splitComplete`) so the submit path and the shortfall-retry JSX read one
      // definition. They lived here once, and the retry kept its own `method.toUpperCase()`
      // after this one was lowercased — the same field, two spellings, and the backend
      // normalises only `payment_splits`, so both reached `sales.payment_method`.

      const serialNumberArgs = serialNumberArgsFor({ serialNumbers, lineItems });
      // CUR-02: when multi-currency checkout converted the total, snapshot
      // the original (base) currency, base total, and the fixed-point rate
      // used so the backend can persist them atomically on the sale for
      // audit/refund/reconciliation. Omitted entirely for single-currency
      // sales (the common case). Tip and service charge are always sent so
      // the backend records what the customer actually paid.
      // FRONTEND-04: shared tenderSnapshot memo (see component scope).

      const saleResult = await completeSaleScoped(sessionToken!, {
            cartId,
            paymentMethod: storedMethod,
            tenderedMinor: method === 'cash' && !splitMode ? tenderedMinorInCartCurrency : null,
            ...(selectedCustomer ? { customerId: selectedCustomer.id } : {}),
            ...(paymentSplits ? { paymentSplits } : {}),
            ...(method === 'credit' && customerName.trim() ? { customerName: customerName.trim() } : {}),
            ...(serialNumberArgs && serialNumberArgs.length > 0 ? { serialNumbers: serialNumberArgs } : {}),
            // PROMO-3: the engine re-applies and re-validates server-side.
            ...(promotionIds && promotionIds.length > 0 ? { promotionIds } : {}),
            attemptId: attemptIdRef.current ?? undefined,
            // F2-6: the client's estimate claim — absent (falsy) means
            // the tax was freshly computed and no stamp is requested.
            ...(taxEstimated ? { taxEstimated: true } : {}),
            ...tenderSnapshot,
          } as CompleteSaleScopedArgs);

      // ADR-20: Finalize the pending sale (transitions 'pending' → 'completed')
      // For cash/credit/other/split methods, capture is instantaneous — finalize immediately.
      // Note: open_bill returns early above, so this only runs for paid methods.
      //
      // FINALIZE-VOID-PAID-01 (round 126): a failed `finalize_sale` does NOT
      // mean the payment never happened. Stock was deducted and the tender
      // was captured by `complete_sale_scoped` (the sale row is `pending`
      // only because the PENDING → COMPLETED flip did not confirm). Calling
      // `void_pending_sale` here restores stock for a sale the customer has
      // paid for, and swallowing the error so the modal re-opens the tender
      // screen lets a second tap submit the whole cart again. Mirror the
      // QRIS Auto path (useAutoQr.ts: `voidOnFinalizeFailure: false`): leave
      // the pending sale intact — it stays visible to the finalize-repair
      // path — and surface the original error to the outer catch.
      await finalizeCompletedSale({
        sessionToken,
        saleId: saleResult.saleId,
        voidOnFinalizeFailure: false,
        addToast,
        l10nRef,
        onFinalizeFailure: () => {
          addToast({ message: requiredLocalized(l10n, 'payment-toast-finalize-failed'), type: 'error' });
        },
      });

      toastStockWarnings({ saleResult, addToast, l10nRef });

      await kickCashDrawerIfNeeded({
        method,
        splitMode,
        splits,
        sessionToken,
        paymentRails,
      });

      await recordDirectReceipt({
        sessionToken,
        saleResult,
        method,
        selectedCustomer,
        total,
        lineItemsInCartCurrency,
        cartCurrency,
        cartTaxExclusive,
        effectiveTotalInCartCurrency,
        storeTz,
        numLocale,
        paymentSplits,
        methodLabel,
        change,
        tableNumber,
        activeMarketProfile,
        customerName,
        customerReceivablesSummary,
        setCompletedSaleId,
        setReceiptArgs,
        addToast,
        l10n,
        l10nRef,
      });

      await claimTableAndRunKds({
        sessionToken,
        tableNumber,
        orderType,
        saleId: saleResult.saleId,
        addToast,
        l10nRef,
        loadKdsOrders,
        printKitchenChits,
        publishFiredCourses,
        onKdsFailure: () => {
          addToast({ message: requiredLocalized(l10n, 'payment-toast-kds-failed'), type: 'warning' });
        },
      });

      await redeemLoyaltyIfNeeded({
        loyaltyAccount,
        redeemPoints,
        loyaltyDiscount,
        selectedCustomer,
        sessionToken,
        saleId: saleResult.saleId,
        onRedeemFailure: () => {
          addToast({
            message: requiredLocalized(l10n, 'payment-toast-loyalty-redeem-failed'),
            type: 'warning',
          });
        },
      });

      if (change) setChangeDue(change);
      setDone(true);
    } catch (err) {
      handleCompleteError(err, {
        setShortfallResult,
        classifyError,
        setPaymentError,
        addToast,
      });
    } finally {
      setProcessing(false);
    }
  }, [method, customerName, lineItems, discountPercent, discountLabel, promotionIds, splitMode, splits, change, sessionToken, selectedCustomer, loyaltyAccount, redeemPoints, loyaltyDiscount, serialNumbers, tableNumber, orderType, addToast, classifyError, l10n, cartCurrency, effectiveTotalInCartCurrency, lineItemsInCartCurrency, tenderedMinorInCartCurrency, total, tenderSnapshot, taxEstimated, publishFiredCourses, activeMarketProfile, storedMethod, methodLabel, paymentRails, printKitchenChits, loadKdsOrders, deductionLocationId, customerReceivablesSummary, buildTenderSplits, cartTaxExclusive, cartTaxMinor, tipPercent, serviceChargeEnabled, serviceChargePercent,
    // PAPER-DATE-NOT-STORE-DAY-01: the receipt date line reads both.
    storeTz, numLocale, attemptIdRef, l10nRef]);

  const { handleBackdropClick } = usePaymentDismissal({
    done,
    receiptArgs,
    changeDue,
    animateLeave,
    onCompleteRef,
    leaving,
    handleLeaveEnd,
    ms300: MS_300,
    panelRef,
    open,
    processing,
    showCustomerSearch,
    showQr,
    onClose,
    customerSearchPanelRef,
    setShowCustomerSearch,
  });
  // Reconstruct payment splits from the current split state (for shortfall retry).
  // Same builder as the first submission, so a retried sale carries the same
  // gift-card tender (card number included) rather than losing it.
  const paymentSplitsFromState = useCallback(
    (): PaymentSplitArg[] | undefined => buildTenderSplits(total.currency),
    [buildTenderSplits, total.currency],
  );

  // Reconstruct serial number args from the current serialNumbers prop
  const serialNumberArgsFromState = useCallback(
    (): SerialNumberArg[] | undefined => serialNumberArgsFor({ serialNumbers, lineItems }),
    [serialNumbers, lineItems],
  );

  // Re-entry guard for the statutory invoice write. ReceiptPreview.tsx:266 already
  // renders the button with `loading={issuingTaxInvoice}` and `disabled={loading}`, and the
  // sibling Print / Skip buttons cross-disable on `issuingTaxInvoice` (ReceiptPreview.tsx:262, :270) -- the
  // markup clearly intends mutual exclusion. But it relies on STATE, which React commits on
  // its next render, after the second tap of a real double tap. MEASURED: two taps in one
  // act() batch both reach the handler (PaymentModalSaleFlow.test.tsx 'issues a tax invoice
  // once for a double tap'), and both are SENT.
  //
  // The backend does not fully absorb it. `issue_tax_invoice_for_sale` is idempotent ONCE A
  // NUMBER IS WRITTEN -- it reads `sales.statutory_number` and returns the existing value
  // when it already carries the series prefix
  // (crates/kasirmu-core/src/db/fiscal.rs:572-587). But that column is set by the SAME
  // transaction at the end, so two issues in one tick both read NULL and both fall through to
  // `claim_statutory_number_for_sale`, an atomic `UPDATE document_number_sequences ...
  // RETURNING` (fiscal.rs:438-455). The sequence advances TWICE. One number is written onto
  // the sale, so a legally numbered series ends up with a gap or a duplicate -- not a
  // cosmetic defect. A ref, not the state, because only the ref is authoritative at the
  // moment the second tap runs.
  const issueInvoicePendingRef = useRef(false);
  const handleIssueTaxInvoice = useCallback(async () => {
    if (issueInvoicePendingRef.current) return;
    if (!sessionToken) {
      // Reported, not dropped. The other two halves of this condition stay silent —
      // no completed sale or no receipt args is a screen state — but a missing token
      // means the invoice cannot be issued and the operator has to know.
      addToast({ message: requiredLocalized(l10nRef.current, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    if (!completedSaleId || !receiptArgs) return;
    issueInvoicePendingRef.current = true;
    setIssuingTaxInvoice(true);
    try {
      const invoiceNumber = await issueTaxInvoiceScoped(sessionToken, completedSaleId);
      setReceiptArgs((prev) =>
        prev
          ? {
              ...prev,
              isInvoice: true,
              documentKind: 'invoice',
              statutoryNumber: invoiceNumber,
              receiptNumber: invoiceNumber,
            }
          : null,
      );
      addToast({
        message: `${l10nRef.current.getString('payment-toast-invoice-issued', null, 'Tax invoice issued')}: ${invoiceNumber}`,
        type: 'success',
      });
    } catch (err) {
      console.error('issueTaxInvoiceScoped failed', err);
      addToast({
        message: l10nRef.current.getString('payment-toast-invoice-failed', null, 'Failed to issue tax invoice'),
        type: 'error',
      });
    } finally {
      issueInvoicePendingRef.current = false;
      setIssuingTaxInvoice(false);
    }
  }, [completedSaleId, sessionToken, receiptArgs, addToast, l10nRef]);

  if (!open && !leaving) return null;
  return (
    <PaymentOverlay
      leaving={leaving}
      handleBackdropClick={handleBackdropClick}
      paymentSwipe={paymentSwipe}
    >
      <PaymentQrAndEdcOverlays
        effectiveTotalMoney={effectiveTotalMoney}
        qrReference={qrReference}
        showQr={showQr}
        setShowQr={setShowQr}
        handleQrConfirmed={handleQrConfirmed}
        manualQrString={manualQrString}
        autoQr={autoQr}
        handleAutoCancel={handleAutoCancel}
        handleAutoConfirmed={handleAutoConfirmed}
        handleAutoPoll={handleAutoPoll}
        handleAutoReissue={handleAutoReissue}
        edc={edc}
        handleTerminalDismiss={handleTerminalDismiss}
      />
      <PaymentShortfallSection
        shortfallResult={shortfallResult}
        lineItemsInCartCurrency={lineItemsInCartCurrency}
        unpromotedTotalInCartCurrency={unpromotedTotalInCartCurrency}
        cartCurrency={cartCurrency}
        tenderSnapshot={tenderSnapshot}
        promotionIds={promotionIds}
        storedMethod={storedMethod}
        method={method}
        splitMode={splitMode}
        tenderedMinorInCartCurrency={tenderedMinorInCartCurrency}
        paymentSplitsFromState={paymentSplitsFromState}
        selectedCustomer={selectedCustomer}
        customerName={customerName}
        serialNumberArgsFromState={serialNumberArgsFromState}
        attemptId={attemptIdRef.current ?? undefined}
        discountPercent={discountPercent}
        discountLabel={discountLabel}
        setShortfallResult={setShortfallResult}
        setDone={setDone}
        sessionToken={sessionToken}
        setCompletedSaleId={setCompletedSaleId}
        setReceiptArgs={setReceiptArgs}
        effectiveTotalInCartCurrency={effectiveTotalInCartCurrency}
        storeTz={storeTz}
        numLocale={numLocale}
        methodLabel={methodLabel}
        tableNumber={tableNumber}
        activeMarketProfile={activeMarketProfile}
        addToast={addToast}
        animateLeave={animateLeave}
        onClose={onClose}
      />
      {!shortfallResult && (
        <PaymentPanelShell
          leaving={leaving}
          panelRef={panelRef}
          keyboardAvoidRef={keyboardAvoidRef}
        >
          <PaymentPanelBody
            done={done}
            receiptArgs={receiptArgs}
            sessionToken={sessionToken}
            completedSaleId={completedSaleId}
            handleIssueTaxInvoice={handleIssueTaxInvoice}
            issuingTaxInvoice={issuingTaxInvoice}
            addToast={addToast}
            animateLeave={animateLeave}
            onComplete={onComplete}
            changeDue={changeDue}
          >
            <PaymentHeader animateLeave={animateLeave} onClose={onClose} />
            {/* Two columns, and which one scrolls is load-bearing.
                LEFT (1fr) is the tender/entry surface and the only scroller.
                RIGHT (fixed 19rem) is the commit rail: the total, the customer,
                and the primary action. Putting .payment-actions in the RIGHT
                column is the fix for a measured defect — while it lived inside
                the scrolling tender column it sat 134px below the modal's bottom
                edge and was clipped by the modal's overflow:hidden, so the
                cashier had to scroll to reach Complete. Playwright never caught
                it because it auto-scrolls before clicking.
                DOM order is tender-then-summary so the visual order matches the
                reading order; the grid tracks below give the tender column the
                wide track. */}
            <div className="payment-modal-layout">
              <PaymentSummaryColumn
                tableNumber={tableNumber}
                promoPreview={promoPreview}
                effectiveTotalInCartCurrency={effectiveTotalInCartCurrency}
                cartCurrency={cartCurrency}
                loyaltyDiscount={loyaltyDiscount}
                effectiveTotalMoney={effectiveTotalMoney}
                total={total}
                multiCurrency={multiCurrency}
                selectedCurrency={selectedCurrency}
                setSelectedCurrency={setSelectedCurrency}
                currencies={currencies}
                currenciesUnknown={currenciesUnknown}
                baseCurrencyUnknown={baseCurrencyUnknown}
                retryCurrencyLoad={retryCurrencyLoad}
                rateUnknown={rateUnknown}
                retryRateRead={retryRateRead}
                effectiveRateInfo={effectiveRateInfo}
                baseCurrency={baseCurrency}
                convertToChargeCurrency={convertToChargeCurrency}
                splitMode={splitMode}
                splits={splits}
                splitTotals={splitTotals}
                setSplitMode={setSplitMode}
                addSplit={addSplit}
                removeSplit={removeSplit}
                updateSplit={updateSplit}
                autoSplitEvenly={autoSplitEvenly}
                selectedCustomer={selectedCustomer}
                setShowCustomerSearch={setShowCustomerSearch}
                notifyCustomerChange={notifyCustomerChange}
                pointsBlock={!!pointsBlock}
                processing={processing}
                animateLeave={animateLeave}
                onClose={onClose}
                canComplete={canComplete}
                complete={complete}
                method={method}
              />
              <PaymentTenderColumn
                splitMode={splitMode}
                paymentRails={paymentRails}
                activeMarketProfile={activeMarketProfile}
                creditOffered={creditOffered}
                cashOffered={cashOffered}
                cardOffered={cardOffered}
                method={method}
                setMethod={setMethod}
                giftCardsLicensed={giftCardsLicensed}
                otherLabel={otherLabel}
                setOtherLabel={setOtherLabel}
                isRestaurantPos={isRestaurantPos}
                openBillOffered={openBillOffered}
                payLaterOffered={payLaterOffered}
                customerName={customerName}
                setCustomerName={setCustomerName}
                creditSettingsFailed={creditSettingsFailed}
                creditSettings={creditSettings}
                total={total}
                tendered={tendered}
                setTendered={setTendered}
                tenderPayable={tenderPayable}
                cartCurrency={cartCurrency}
                tenderPresets={tenderPresets}
                sufficient={sufficient}
                change={change}
                tenderedUnparseable={tenderedUnparseable}
                locale={locale}
                edcOffered={edcOffered}
                processing={processing}
                edc={edc}
                autoQr={autoQr}
                pointsBlock={!!pointsBlock}
                refusePointsTender={refusePointsTender}
                handleTerminalPay={handleTerminalPay}
                edcTerminals={edcTerminals}
                edcSelectedTerminalId={edcSelectedTerminalId}
                setEdcSelectedTerminalId={setEdcSelectedTerminalId}
                caps={caps}
                handleQrPay={handleQrPay}
                handleDynamicQrPay={handleDynamicQrPay}
                selectedCustomer={selectedCustomer}
                setShowCustomerSearch={setShowCustomerSearch}
                customerReceivablesSummary={customerReceivablesSummary}
                loadingReceivablesSummary={loadingReceivablesSummary}
                sessionToken={sessionToken}
                effectiveTotalInCartCurrency={effectiveTotalInCartCurrency}
                setGiftCardApplied={setGiftCardApplied}
                addToast={addToast}
                splits={splits}
                splitTotals={splitTotals}
                setSplitMode={setSplitMode}
                addSplit={addSplit}
                removeSplit={removeSplit}
                updateSplit={updateSplit}
                autoSplitEvenly={autoSplitEvenly}
                handleSplitWays={handleSplitWays}
                loyaltyLicensed={loyaltyLicensed}
                loyaltyAccount={loyaltyAccount}
                pointsWorthMinor={pointsWorthMinor}
                redeemPoints={redeemPoints}
                setRedeemPoints={setRedeemPoints}
                pointsToRedeem={pointsToRedeem}
                setPointsToRedeem={setPointsToRedeem}
                loyaltyDiscount={loyaltyDiscount}
                setLoyaltyDiscount={setLoyaltyDiscount}
                paymentError={paymentError}
                setPaymentError={setPaymentError}
                complete={complete}
              />
            </div>
            <PaymentCustomerSearchOverlay
              showCustomerSearch={showCustomerSearch}
              customerSearchPanelRef={customerSearchPanelRef}
              customerSearchQuery={customerSearchQuery}
              setCustomerSearchQuery={setCustomerSearchQuery}
              loadingCustomers={loadingCustomers}
              customerSearchResults={customerSearchResults}
              notifyCustomerChange={notifyCustomerChange}
              setShowCustomerSearch={setShowCustomerSearch}
            />
          </PaymentPanelBody>
        </PaymentPanelShell>
      )}
    </PaymentOverlay>
  );
}
