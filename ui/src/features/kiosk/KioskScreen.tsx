import { useEffect, useState, useRef, useCallback } from 'react';
import { requiredLocalized } from '@/components/requiredLocalized';
import { Localized, useLocalization } from '@fluent/react';
import { useToast } from '@/components/Toast';
import { listProductsScoped, listCategoriesScoped } from '@/api/products';
import type { ProductDto, CategoryDto } from '@/api/products';
import {
  startSaleScoped,
  addLineScoped,
  completeSaleScoped,
  previewPromotedTotalFromLinesScoped,
  type AddLineArgs,
} from '@/api/sales';
import { listTablesScoped, createTableScoped, assignTableOrderScoped } from '@/api/tables';
import { createKdsOrderFromSaleScoped } from '@/api/kds';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useCurrency } from '@/contexts/CurrencyContext';
import { formatMoney, getProductModifierGroups, type Money, type Product } from '@/types/domain';
import ItemModifierModal, { type ModifierSelection } from '@/features/sales/components/ItemModifierModal';
import QrisQrDisplay from '@/components/QrisQrDisplay';
import './KioskScreen.css';

const IDLE_TIMEOUT_MS = 60000;
const PRICE_VOLATILITY_MS = 24 * 60 * 60 * 1000;

// skipcq: JS-0067 -- ES module scope, not the global scope
function isPriceRecent(p: ProductDto): boolean {
  if (!p.price_updated_at) return false;
  const elapsed = Date.now() - new Date(p.price_updated_at).getTime();
  return elapsed >= 0 && elapsed < PRICE_VOLATILITY_MS;
}

interface CartItem {
  id: string;
  product: ProductDto;
  qty: number;
  modifiers?: ModifierSelection[];
  note?: string;
}

interface OrderSuccessData {
  saleId: string;
  receiptNumber?: string | null | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  totalMinor: number;
  orderType: 'dine_in' | 'takeaway';
  tableNumber?: string | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  method: 'counter' | 'qris';
}

/**
 * The kiosk's money total.
 *
 * The two halves are deliberately separate labels: when `payable` is set the
 * backend has priced the cart and the figure includes whatever tax and charges
 * checkout will apply, so it may say "Total". When it is null the screen only
 * knows its own line sum, which is NOT the payable, so it must not claim the
 * word "Total" for it (KIOSK-PRE-TAX-TOTAL-01).
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function PayableTotal({
  payable,
  fallback,
  className,
}: {
  payable: Money | null;
  fallback: Money;
  className: string;
}) {
  return (
    <div className={className}>
      <span>
        {payable ? (
          <Localized id="kiosk-total">Total</Localized>
        ) : (
          <Localized id="kiosk-total-before-tax">Total (before tax)</Localized>
        )}
      </span>
      <span>{formatMoney(payable ?? fallback)}</span>
    </div>
  );
}

const kioskModifiersJson = (item: CartItem): string =>
  JSON.stringify([
    ...(item.modifiers ?? []).map((modifier) => ({
      name: modifier.groupName,
      choice: modifier.modifierName,
      price_minor: modifier.priceMinor,
    })),
    ...(item.note ? [{ name: 'Note', choice: item.note, price_minor: 0 }] : []),
  ]);

const kioskCartLineArgs = (cartId: AddLineArgs['cartId'], item: CartItem): AddLineArgs => {
  const hasModifiers = (item.modifiers && item.modifiers.length > 0) || item.note;
  return {
    cartId,
    sku: item.product.sku,
    qty: item.qty,
    unitPriceMinor: item.product.price.minor_units,
    unitPriceCurrency: item.product.price.currency,
    ...(hasModifiers ? { modifiersJson: kioskModifiersJson(item) } : {}),
  };
};

/** Add every cart line to the started sale. Returns false when the session
 *  ended mid-chain (KIOSK-IDLE-01): the caller abandons the order instead of
 *  completing a sale the customer walked away from. */
const addKioskCartLines = async (
  sessionToken: string,
  cartId: AddLineArgs['cartId'],
  cart: CartItem[],
  sessionIsCurrent: () => boolean,
): Promise<boolean> => {
  for (const item of cart) {
    if (!sessionIsCurrent()) return false;
    await addLineScoped(sessionToken, kioskCartLineArgs(cartId, item));
  }
  return true;
};

type KioskSaleResult = Awaited<ReturnType<typeof completeSaleScoped>>;

const completeKioskSale = (
  sessionToken: string,
  cartId: AddLineArgs['cartId'],
  method: 'counter' | 'qris',
  attemptId: string | null,
): Promise<KioskSaleResult> =>
  completeSaleScoped(sessionToken, {
    cartId,
    paymentMethod: method === 'qris' ? 'qris' : 'counter',
    tenderedMinor: null,
    // KIOSK-NO-ATTEMPT-ID-01: the same id a retry of THIS order will send.
    ...(attemptId !== null ? { attemptId } : {}),
  });

/** Wire a completed dine-in sale to its table, creating the table row when
 *  the number has never been seen. Best-effort: the sale is already durable,
 *  so a failure here warns instead of failing the order. */
const assignKioskTable = async (
  sessionToken: string,
  tableNumber: string,
  saleId: string,
): Promise<void> => {
  try {
    const tables = await listTablesScoped(sessionToken);
    const searchNumber = tableNumber.trim().toLowerCase();
    let match = tables.find(
      (table) => table.name.toLowerCase() === searchNumber || table.name.toLowerCase() === `table ${searchNumber}`,
    );
    if (!match) {
      match = await createTableScoped(sessionToken, {
        id: '',
        name: tableNumber.trim().toLowerCase().startsWith('table') ? tableNumber.trim() : `Table ${tableNumber.trim()}`,
        capacity: 4,
        pos_x: 0,
        pos_y: 0,
        shape: 'square',
        width: 100,
        height: 100,
        status: 'occupied',
        active_sale_id: null,
        section: 'main',
        active: true,
        sort_order: tables.length + 1,
      });
    }
    if (match) {
      await assignTableOrderScoped(sessionToken, match.id, saleId);
    }
  } catch (tableError) {
    console.warn('assignTableOrderScoped failed', tableError);
  }
};

/** Dispatch the completed sale to the kitchen display. Best-effort for the
 *  same reason as the table wiring: the sale is already durable. */
const dispatchKioskOrder = async (sessionToken: string, saleId: string): Promise<void> => {
  try {
    await createKdsOrderFromSaleScoped(sessionToken, saleId);
  } catch (kdsError) {
    console.warn('createKdsOrderFromSale failed', kdsError);
  }
};

interface KioskOrderSuccessArgs {
  saleResult: KioskSaleResult;
  totalMinor: number;
  orderType: 'dine_in' | 'takeaway';
  tableNumber: string;
  method: 'counter' | 'qris';
}

const buildKioskOrderSuccess = (args: KioskOrderSuccessArgs): OrderSuccessData => ({
  saleId: args.saleResult.saleId,
  receiptNumber: args.saleResult.receiptNumber,
  totalMinor: args.totalMinor,
  orderType: args.orderType,
  tableNumber: args.tableNumber.trim() || undefined,
  method: args.method,
});

/** KIOSK-DOUBLE-ORDER-01 claim: processingOrder state (and the Pay button's
 *  disabled) are one render behind, so two taps inside that window would run
 *  the whole flow twice — two sales, two stock deductions, two kitchen
 *  tickets for one customer order. The latch has to be synchronous. Also
 *  mints the attempt id on first use (KIOSK-NO-ATTEMPT-ID-01). */
const claimKioskOrder = (
  orderingRef: { current: boolean },
  attemptRef: { current: string | null },
  cartLength: number,
): boolean => {
  if (orderingRef.current || cartLength === 0) return false;
  orderingRef.current = true;
  if (attemptRef.current === null) attemptRef.current = crypto.randomUUID();
  return true;
};

/** Start the sale and add every line, abandoning (null) when the session
 *  ended mid-chain so an idle timeout cannot complete a walked-away order
 *  (KIOSK-IDLE-01). */
const startKioskCart = async (
  sessionToken: string,
  currency: string,
  cart: CartItem[],
  sessionIsCurrent: () => boolean,
): Promise<AddLineArgs['cartId'] | null> => {
  const { cartId } = await startSaleScoped(sessionToken, { currency });
  if (!sessionIsCurrent()) return null;
  const linesAdded = await addKioskCartLines(sessionToken, cartId, cart, sessionIsCurrent);
  if (!linesAdded) return null;
  if (!sessionIsCurrent()) return null;
  return cartId;
};

interface FinishKioskOrderArgs {
  sessionToken: string;
  saleResult: KioskSaleResult;
  orderType: 'dine_in' | 'takeaway';
  tableNumber: string;
  method: 'counter' | 'qris';
  totalMinor: number;
  sessionIsCurrent: () => boolean;
  setOrderSuccess: (data: OrderSuccessData) => void;
  setCart: (cart: CartItem[]) => void;
  attemptRef: { current: string | null };
}

/** Past `completeSaleScoped` the sale is durable in the database; the table
 *  and KDS writes are finished even for an abandoned session, because a
 *  recorded sale must never be left half-wired. Only the customer-facing
 *  success screen is skipped. Attempt-id rotation waits for the
 *  fully-successful branch: any failure above keeps the cart on screen and
 *  must keep the id retryable (KIOSK-NO-ATTEMPT-ID-01). */
const finishKioskOrder = async (args: FinishKioskOrderArgs): Promise<void> => {
  if (args.orderType === 'dine_in' && args.tableNumber.trim()) {
    await assignKioskTable(args.sessionToken, args.tableNumber, args.saleResult.saleId);
  }
  await dispatchKioskOrder(args.sessionToken, args.saleResult.saleId);
  if (args.sessionIsCurrent()) {
    args.setOrderSuccess(buildKioskOrderSuccess(args));
  }
  args.setCart([]);
  if (args.sessionIsCurrent()) args.attemptRef.current = crypto.randomUUID();
};

const filteredKioskProducts = (
  products: ProductDto[],
  activeCategory: string | null,
): ProductDto[] =>
  activeCategory ? products.filter((product) => product.category === activeCategory) : products;

interface KioskSuccessViewProps {
  orderSuccess: OrderSuccessData;
  countdown: number;
  onDone: () => void;
}

const KioskSuccessTypeLine = ({ orderSuccess }: { orderSuccess: OrderSuccessData }) => (
  <p className="kiosk-success-type">
    {orderSuccess.orderType === 'dine_in' ? (
      <Localized id="kiosk-table-assigned" vars={{ table: orderSuccess.tableNumber || '1' }}>
        <span>Table {orderSuccess.tableNumber || '1'}</span>
      </Localized>
    ) : (
      <Localized id="kiosk-takeaway-label">Takeaway</Localized>
    )}
  </p>
);

const KioskSuccessInstructions = ({ orderSuccess }: { orderSuccess: OrderSuccessData }) => (
  <p className="kiosk-success-instructions">
    {orderSuccess.method === 'counter' ? (
      <Localized id="kiosk-pay-cashier-instructions">
        Please take your order ticket and pay at the cashier counter.
      </Localized>
    ) : (
      <Localized id="kiosk-pay-qris-instructions">
        Payment confirmed! Your order is being prepared in the kitchen.
      </Localized>
    )}
  </p>
);

const KioskSuccessCard = ({ orderSuccess, countdown, onDone }: KioskSuccessViewProps) => {
  const { l10n } = useLocalization();
  const orderNumber = orderSuccess.receiptNumber || orderSuccess.saleId;
  return (
      <div className="kiosk-success-card">
        <div className="kiosk-success-icon" aria-hidden="true">&#10003;</div>
        <h2 className="kiosk-success-title">
          <Localized id="kiosk-order-success-title">Order Placed!</Localized>
        </h2>
        <p className="kiosk-success-number">
          <Localized id="kiosk-order-number" vars={{ number: orderNumber }}>
            <span>Order #{orderNumber}</span>
          </Localized>
        </p>
        <KioskSuccessTypeLine orderSuccess={orderSuccess} />
        <KioskSuccessInstructions orderSuccess={orderSuccess} />
        <p className="kiosk-success-timer">
          <Localized id="kiosk-auto-reset" vars={{ seconds: countdown }}>
            <span>Returning to start in {countdown}s</span>
          </Localized>
        </p>
        <button
          type="button"
          className="kiosk-success-btn"
          onClick={onDone}
          aria-label={requiredLocalized(l10n, 'kiosk-done')}
        >
          <Localized id="kiosk-done">Done</Localized>
        </button>
      </div>
  );
};

const KioskSuccessView = ({ orderSuccess, countdown, onDone }: KioskSuccessViewProps) => {
  const { l10n } = useLocalization();
  return (
    <div className="kiosk-success" role="region" aria-label={requiredLocalized(l10n, 'kiosk-order-success-title')}>
      <KioskSuccessCard orderSuccess={orderSuccess} countdown={countdown} onDone={onDone} />
    </div>
  );
};

interface KioskCheckoutItemsProps {
  cart: CartItem[];
  currency: string;
}

const KioskCheckoutItems = ({ cart, currency }: KioskCheckoutItemsProps) => (
  <div className="kiosk-checkout-items">
    {cart.map((item) => (
      <div key={item.id} className="kiosk-checkout-row">
        <div className="kiosk-cart-item-info">
          <span>{item.product.name} &times; {item.qty}</span>
          {item.modifiers && item.modifiers.length > 0 && (
            <span className="kiosk-checkout-modifiers">
              {item.modifiers.map((modifier) => modifier.modifierName).join(', ')}
            </span>
          )}
        </div>
        <span>{formatMoney({ minor_units: item.product.price.minor_units * item.qty, currency })}</span>
      </div>
    ))}
  </div>
);

interface KioskCheckoutViewProps {
  cart: CartItem[];
  currency: string;
  payable: Money | null;
  totalMinor: number;
  processingOrder: boolean;
  showQrisModal: boolean;
  onPayCounter: () => void;
  onPayQris: () => void;
  onBack: () => void;
  onCloseQris: () => void;
  onQrisConfirmed: () => void;
}

const KioskCheckoutView = (props: KioskCheckoutViewProps) => {
  const { l10n } = useLocalization();
  return (
    <div className="kiosk-checkout" role="region" aria-label={l10n.getString('kiosk-section-checkout')}>
      <h2><Localized id="kiosk-checkout-title">Checkout</Localized></h2>
      <KioskCheckoutItems cart={props.cart} currency={props.currency} />
      <PayableTotal
        className="kiosk-checkout-total"
        payable={props.payable}
        fallback={{ minor_units: props.totalMinor, currency: props.currency }}
      />
      <div className="kiosk-checkout-actions">
        <button
          type="button"
          className="kiosk-checkout-pay"
          disabled={props.processingOrder}
          onClick={props.onPayCounter}
          aria-label={l10n.getString('kiosk-pay')}
        >
          <Localized id="kiosk-pay">Pay</Localized>
        </button>
        <button
          type="button"
          className="kiosk-checkout-qris"
          disabled={props.processingOrder}
          onClick={props.onPayQris}
          aria-label={requiredLocalized(l10n, 'kiosk-pay-qris')}
        >
          <Localized id="kiosk-pay-qris">Pay with QRIS</Localized>
        </button>
        <button
          type="button"
          className="kiosk-checkout-back"
          disabled={props.processingOrder}
          onClick={props.onBack}
          aria-label={l10n.getString('back')}
        >
          <Localized id="back">Back</Localized>
        </button>
      </div>

      {props.showQrisModal && props.payable && (
        <QrisQrDisplay
          isOpen={props.showQrisModal}
          amount={props.payable.minor_units}
          currency={props.payable.currency}
          reference={`KIOSK-${Date.now().toString(36).toUpperCase()}`}
          onClose={props.onCloseQris}
          onPaymentConfirmed={props.onQrisConfirmed}
        />
      )}
    </div>
  );
};

interface KioskDiningBarProps {
  orderType: 'dine_in' | 'takeaway';
  tableNumber: string;
  onOrderTypeChange: (orderType: 'dine_in' | 'takeaway') => void;
  onTableNumberChange: (tableNumber: string) => void;
}

const KioskDiningBar = (props: KioskDiningBarProps) => {
  const { l10n } = useLocalization();
  return (
    <div className="kiosk-dining-bar" role="region" aria-label={requiredLocalized(l10n, 'kiosk-dining-mode')}>
      <div className="kiosk-dining-toggle" role="radiogroup" aria-label={requiredLocalized(l10n, 'kiosk-dining-mode')}>
        <button
          type="button"
          className={`kiosk-dining-btn ${props.orderType === 'dine_in' ? 'active' : ''}`}
          onClick={() => props.onOrderTypeChange('dine_in')}
          role="radio"
          aria-checked={props.orderType === 'dine_in'}
        >
          <Localized id="kiosk-dine-in">Dine In</Localized>
        </button>
        <button
          type="button"
          className={`kiosk-dining-btn ${props.orderType === 'takeaway' ? 'active' : ''}`}
          onClick={() => props.onOrderTypeChange('takeaway')}
          role="radio"
          aria-checked={props.orderType === 'takeaway'}
        >
          <Localized id="kiosk-takeaway">Takeaway</Localized>
        </button>
      </div>
      {props.orderType === 'dine_in' && (
        <div className="kiosk-table-input-wrap">
          <label htmlFor="kiosk-table-input" className="kiosk-table-label">
            <Localized id="kiosk-table-number">Table Number</Localized>:
          </label>
          <input
            id="kiosk-table-input"
            type="text"
            inputMode="numeric"
            className="kiosk-table-input"
            value={props.tableNumber}
            onChange={(event) => props.onTableNumberChange(event.target.value)}
            placeholder={requiredLocalized(l10n, 'kiosk-table-placeholder')}
            aria-label={requiredLocalized(l10n, 'kiosk-table-number')}
          />
        </div>
      )}
    </div>
  );
};

interface KioskCategoriesProps {
  categories: CategoryDto[];
  activeCategory: string | null;
  onSelectCategory: (categoryId: string | null) => void;
}

const KioskCategories = ({ categories, activeCategory, onSelectCategory }: KioskCategoriesProps) => {
  const { l10n } = useLocalization();
  return (
    <div className="kiosk-categories" role="tablist" aria-label={l10n.getString('kiosk-section-categories')}>
      <button type="button"
        className={`kiosk-cat-chip ${activeCategory === null ? 'active' : ''}`}
        onClick={() => onSelectCategory(null)}
        role="tab"
        aria-selected={activeCategory === null}
      >
        <Localized id="kiosk-all">All</Localized>
      </button>
      {categories.map((category) => (
        <button type="button"
          key={category.id}
          className={`kiosk-cat-chip ${activeCategory === category.id ? 'active' : ''}`}
          onClick={() => onSelectCategory(category.id)}
          role="tab"
          aria-selected={activeCategory === category.id}
        >
          {category.name}
        </button>
      ))}
    </div>
  );
};

interface KioskProductGridProps {
  products: ProductDto[];
  currency: string;
  onProductClick: (product: ProductDto) => void;
}

const KioskStockBadge = ({ product }: { product: ProductDto }) => {
  if (product.stock_qty === null || product.stock_qty > 5) return null;
  return (
    <span className="kiosk-stock-badge">
      <Localized id="kiosk-stock-left" vars={{ count: product.stock_qty }}>
        <span>{product.stock_qty} left</span>
      </Localized>
    </span>
  );
};

const KioskProductCard = (props: {
  product: ProductDto;
  currency: string;
  onProductClick: (product: ProductDto) => void;
}) => {
  const { l10n } = useLocalization();
  const { product, currency } = props;
  const hasModifiers = getProductModifierGroups(product as unknown as Product).length > 0;
  return (
    <div role="listitem">
      <button type="button"
        className="kiosk-product-card"
        onClick={() => props.onProductClick(product)}
        aria-label={l10n.getString('kiosk-product-label', { name: product.name, price: formatMoney({ minor_units: product.price.minor_units, currency }) })}
      >
        {isPriceRecent(product) && <span className="kiosk-price-volatility-hint" title={l10n.getString('kiosk-price-volatility-title')} />}
        <span className="kiosk-product-name">{product.name}</span>
        <span className="kiosk-product-price">{formatMoney({ minor_units: product.price.minor_units, currency })}</span>
        {hasModifiers && (
          <span className="kiosk-customizable-badge"><Localized id="kiosk-customizing">Customizable</Localized></span>
        )}
        <KioskStockBadge product={product} />
      </button>
    </div>
  );
};

const KioskProductGrid = ({ products, currency, onProductClick }: KioskProductGridProps) => {
  const { l10n } = useLocalization();
  return (
    <div className="kiosk-grid" role="list" aria-label={l10n.getString('kiosk-section-products')}>
      {products.map((product) => (
        <KioskProductCard
          key={product.sku}
          product={product}
          currency={currency}
          onProductClick={onProductClick}
        />
      ))}
    </div>
  );
};

interface KioskCartBarProps {
  cart: CartItem[];
  currency: string;
  payable: Money | null;
  totalMinor: number;
  onUpdateQty: (id: string, delta: number) => void;
  onCheckout: () => void;
}

const KioskCartBarItem = (props: {
  item: CartItem;
  currency: string;
  onUpdateQty: (id: string, delta: number) => void;
}) => {
  const { l10n } = useLocalization();
  const { item } = props;
  return (
    <div className="kiosk-cart-item">
      <div className="kiosk-cart-item-info">
        <span className="kiosk-cart-name">{item.product.name}</span>
        {item.modifiers && item.modifiers.length > 0 && (
          <span className="kiosk-cart-modifiers">
            {item.modifiers.map((modifier) => modifier.modifierName).join(', ')}
          </span>
        )}
      </div>
      <div className="kiosk-cart-controls">
        <button type="button" onClick={() => props.onUpdateQty(item.id, -1)} aria-label={l10n.getString('kiosk-decrease')}>&minus;</button>
        <span>{item.qty}</span>
        <button type="button" onClick={() => props.onUpdateQty(item.id, 1)} aria-label={l10n.getString('kiosk-increase')}>+</button>
      </div>
      <span className="kiosk-cart-price">{formatMoney({ minor_units: item.product.price.minor_units * item.qty, currency: props.currency })}</span>
    </div>
  );
};

const KioskCartBar = (props: KioskCartBarProps) => {
  const { l10n } = useLocalization();
  if (props.cart.length === 0) return null;
  return (
    <div className="kiosk-cart" role="region" aria-label={l10n.getString('kiosk-section-cart')}>
      <div className="kiosk-cart-items">
        {props.cart.map((item) => (
          <KioskCartBarItem
            key={item.id}
            item={item}
            currency={props.currency}
            onUpdateQty={props.onUpdateQty}
          />
        ))}
      </div>
      <PayableTotal
        className="kiosk-cart-total"
        payable={props.payable}
        fallback={{ minor_units: props.totalMinor, currency: props.currency }}
      />
      <button type="button" className="kiosk-checkout-btn" onClick={props.onCheckout} aria-label={l10n.getString('kiosk-checkout')}>
        <Localized id="kiosk-checkout">Checkout</Localized>
      </button>
    </div>
  );
};

const KioskAttractView = ({ onWake }: { onWake: () => void }) => {
  const { l10n } = useLocalization();
  return (
    <button type="button" className="kiosk-attract" aria-label={l10n.getString('kiosk-attract-label')} onClick={onWake}>
      <div className="kiosk-attract-content">
        <h1 className="kiosk-attract-title">kasir.mu</h1>
        <p className="kiosk-attract-subtitle"><Localized id="kiosk-tap-to-start">Tap to start</Localized></p>
      </div>
    </button>
  );
};

interface KioskCheckoutOrSuccessProps {
  orderSuccess: OrderSuccessData | null;
  countdown: number;
  onDone: () => void;
  cart: CartItem[];
  currency: string;
  payable: Money | null;
  totalMinor: number;
  processingOrder: boolean;
  showQrisModal: boolean;
  onPayCounter: () => void;
  onPayQris: () => void;
  onBack: () => void;
  onCloseQris: () => void;
  onQrisConfirmed: () => void;
}

const KioskCheckoutOrSuccess = (props: KioskCheckoutOrSuccessProps) => {
  if (props.orderSuccess) {
    return (
      <KioskSuccessView
        orderSuccess={props.orderSuccess}
        countdown={props.countdown}
        onDone={props.onDone}
      />
    );
  }
  return (
    <KioskCheckoutView
      cart={props.cart}
      currency={props.currency}
      payable={props.payable}
      totalMinor={props.totalMinor}
      processingOrder={props.processingOrder}
      showQrisModal={props.showQrisModal}
      onPayCounter={props.onPayCounter}
      onPayQris={props.onPayQris}
      onBack={props.onBack}
      onCloseQris={props.onCloseQris}
      onQrisConfirmed={props.onQrisConfirmed}
    />
  );
};

interface KioskMainViewProps {
  orderType: 'dine_in' | 'takeaway';
  tableNumber: string;
  onOrderTypeChange: (orderType: 'dine_in' | 'takeaway') => void;
  onTableNumberChange: (tableNumber: string) => void;
  categories: CategoryDto[];
  activeCategory: string | null;
  onSelectCategory: (categoryId: string | null) => void;
  loadError: boolean;
  onRetryLoad: () => void;
  products: ProductDto[];
  currency: string;
  onProductClick: (product: ProductDto) => void;
  cart: CartItem[];
  payable: Money | null;
  totalMinor: number;
  onUpdateQty: (id: string, delta: number) => void;
  onCheckout: () => void;
  customizingProduct: ProductDto | null;
  onConfirmModifiers: (selections: ModifierSelection[], totalPriceMinor: number) => void;
  onCloseModifiers: () => void;
}

const KioskLoadError = ({ onRetryLoad }: { onRetryLoad: () => void }) => {
  const { l10n } = useLocalization();
  return (
    <div className="kiosk-load-error" role="alert">
      <p><Localized id="kiosk-load-error">Failed to load the menu</Localized></p>
      <button type="button" onClick={onRetryLoad} aria-label={l10n.getString('kiosk-retry')}>
        <Localized id="kiosk-retry">Retry</Localized>
      </button>
    </div>
  );
};

const KioskModifierModalSlot = (props: KioskMainViewProps) => {
  const { customizingProduct } = props;
  if (!customizingProduct) return null;
  return (
    <ItemModifierModal
      open={Boolean(customizingProduct)}
      productName={customizingProduct.name}
      basePriceMinor={customizingProduct.price.minor_units}
      currency={customizingProduct.price.currency}
      groups={getProductModifierGroups(customizingProduct as unknown as Product)}
      onConfirm={props.onConfirmModifiers}
      onClose={props.onCloseModifiers}
    />
  );
};

const KioskMainView = (props: KioskMainViewProps) => {
  const { l10n } = useLocalization();
  return (
    <div className="kiosk" role="region" aria-label={l10n.getString('kiosk-section-kiosk')}>
      <div className="kiosk-top-bar">
        <KioskDiningBar
          orderType={props.orderType}
          tableNumber={props.tableNumber}
          onOrderTypeChange={props.onOrderTypeChange}
          onTableNumberChange={props.onTableNumberChange}
        />
        <KioskCategories
          categories={props.categories}
          activeCategory={props.activeCategory}
          onSelectCategory={props.onSelectCategory}
        />
      </div>

      {props.loadError && <KioskLoadError onRetryLoad={props.onRetryLoad} />}

      <KioskProductGrid
        products={props.products}
        currency={props.currency}
        onProductClick={props.onProductClick}
      />

      <KioskCartBar
        cart={props.cart}
        currency={props.currency}
        payable={props.payable}
        totalMinor={props.totalMinor}
        onUpdateQty={props.onUpdateQty}
        onCheckout={props.onCheckout}
      />

      <KioskModifierModalSlot {...props} />
    </div>
  );
};

/** Self-service kiosk screen — customer-facing product browsing, item modifier customization, cart management, and real checkout / KDS dispatch with idle timeout reset. */
// skipcq: JS-0067 -- ES module scope, not the global scope
export default function KioskScreen() {
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const { currency } = useCurrency();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  const [products, setProducts] = useState<ProductDto[]>([]);
  const [categories, setCategories] = useState<CategoryDto[]>([]);
  const [loadError, setLoadError] = useState(false);
  const [activeCategory, setActiveCategory] = useState<string | null>(null);
  const [cart, setCart] = useState<CartItem[]>([]);
  const [checkout, setCheckout] = useState(false);
  const [idle, setIdle] = useState(false);
  const [orderType, setOrderType] = useState<'dine_in' | 'takeaway'>('dine_in');
  const [tableNumber, setTableNumber] = useState('');
  const [customizingProduct, setCustomizingProduct] = useState<ProductDto | null>(null);
  const [showQrisModal, setShowQrisModal] = useState(false);
  const [orderSuccess, setOrderSuccess] = useState<OrderSuccessData | null>(null);
  const [countdown, setCountdown] = useState(10);
  const [processingOrder, setProcessingOrder] = useState(false);
  //
  // KIOSK-PRE-TAX-TOTAL-01: the kiosk used to name its own cart sum as the
  // "Total" and hand that same number to the QRIS prompt. The sale is priced by
  // the backend, which adds the store's tax (complete_sale_scoped ->
  // compute_sale_tax_for_location in crates/kasirmu-bridge/src/pos/checkout.rs:1100),
  // so on a taxed store the screen promised one figure and the sale recorded
  // another — and the QRIS prompt asked the customer to transfer the short one
  // (its notification matcher compares the bank amount to that same number).
  // The payable is therefore PRICED, not summed: the lines-based preview returns
  // exactly the total checkout will charge. Null means "not priced": the screen
  // then says the figure excludes tax and refuses to open a QRIS amount it
  // cannot verify, rather than printing a confident wrong number.
  const [payable, setPayable] = useState<Money | null>(null);
  const idleTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined); // skipcq: JS-W1042 -- React 19 useRef types require an explicit initial argument
  // KIOSK-DOUBLE-ORDER-01: synchronous one-order-at-a-time latch (see processOrder).
  const orderingRef = useRef(false);
  // KIOSK-NO-ATTEMPT-ID-01. complete_sale_scoped dedupes on attemptId
  // (ui/src/api/sales.ts:443-445): reusing it replays the sale already rung up, a
  // fresh id rings up a SECOND. One id per ORDER ATTEMPT — rotated when an order
  // commits and at every session boundary — so a retry after a lost response is a
  // replay, while the next customer can never replay the last one's sale.
  const attemptRef = useRef<string | null>(null);
  //
  // KIOSK-IDLE-01: the idle timeout is the only thing that discards an order, and
  // an IPC chain already in flight cannot be recalled. A generation counter is the
  // cancellation token this screen never had: `endSession` bumps it, and
  // `processOrder` captures it on the Pay tap and re-checks it after every await,
  // so an abandoned order stops before it starts the next call. Same idiom as
  // PaymentModal.tsx (`let cancelled = false;` / `return () => { cancelled = true; }`).
  const sessionGeneration = useRef(0);

  /**
   * Return the kiosk to the attract screen, DISCARDING any abandoned order.
   * Unconditionally resets cart, checkout, success, table, and modifier modals.
   *
   * Bumping `sessionGeneration` is what makes "discarding" true for a checkout
   * that is mid-flight: `processOrder` refuses to start its next step once the
   * generation has moved, so an idle timeout can no longer complete a sale the
   * customer abandoned (KIOSK-IDLE-01).
   */
  const endSession = useCallback(() => {
    sessionGeneration.current += 1;
    // KIOSK-DOUBLE-ORDER-01: the latch belongs to the SESSION, so ending one
    // releases it — otherwise a chain abandoned by the idle timeout would hold the
    // ref for the next customer's order. The stale chain's own finally skips this
    // reset via sessionIsCurrent(), exactly like setProcessingOrder below.
    orderingRef.current = false;
    attemptRef.current = crypto.randomUUID();
    setProcessingOrder(false);
    setCart([]);
    setCheckout(false);
    setOrderSuccess(null);
    setTableNumber('');
    setCustomizingProduct(null);
    setShowQrisModal(false);
    setIdle(true);
  }, []);

  const resetIdle = useCallback(() => {
    if (idle) setIdle(false);
    clearTimeout(idleTimer.current);
    idleTimer.current = setTimeout(endSession, IDLE_TIMEOUT_MS);
  }, [idle, endSession]);

  const loadMenu = useCallback(() => {
    setLoadError(false);
    listProductsScoped(sessionToken)
      .then(setProducts)
      .catch(() => setLoadError(true));
    listCategoriesScoped(sessionToken)
      .then(setCategories)
      .catch(() => setLoadError(true));
  }, [sessionToken]);

  useEffect(() => {
    loadMenu();
    idleTimer.current = setTimeout(endSession, IDLE_TIMEOUT_MS);
    return () => clearTimeout(idleTimer.current);
  }, [loadMenu, endSession]);

  useEffect(() => {
    const handler = () => resetIdle();
    window.addEventListener('touchstart', handler);
    window.addEventListener('click', handler);
    window.addEventListener('keydown', handler);
    return () => {
      window.removeEventListener('touchstart', handler);
      window.removeEventListener('click', handler);
      window.removeEventListener('keydown', handler);
    };
  }, [resetIdle]);

  // Countdown timer on order success screen before returning to attract mode
  useEffect(() => {
    if (!orderSuccess) return;
    setCountdown(10);
    const interval = setInterval(() => {
      setCountdown((prev) => {
        if (prev <= 1) {
          clearInterval(interval);
          endSession();
          return 0;
        }
        return prev - 1;
      });
    }, 1000);
    return () => clearInterval(interval);
  }, [orderSuccess, endSession]);

  // Price the cart the way checkout will. Cart mutations are one tap each, so a
  // re-price per change is affordable; a stale response is dropped by the
  // cancellation flag rather than by comparing carts.
  useEffect(() => {
    if (!sessionToken || cart.length === 0) {
      setPayable(null);
      return;
    }
    let cancelled = false;
    previewPromotedTotalFromLinesScoped(sessionToken, {
      lines: cart.map((c) => ({
        sku: c.product.sku,
        qty: c.qty,
        unitPriceMinor: c.product.price.minor_units,
        unitPriceCurrency: c.product.price.currency,
      })),
      discountPercent: 0,
      promotionIds: [],
    })
      .then((preview) => {
        if (!cancelled) setPayable({ minor_units: preview.totalMinor, currency });
      })
      .catch(() => {
        if (!cancelled) setPayable(null);
      });
    return () => {
      cancelled = true;
    };
  }, [cart, sessionToken, currency]);

  const filtered = filteredKioskProducts(products, activeCategory);

  const handleProductCardClick = (product: ProductDto) => {
    const groups = getProductModifierGroups(product as unknown as Product);
    if (groups.length > 0) {
      setCustomizingProduct(product);
    } else {
      addToCart(product);
    }
    resetIdle();
  };

  const addToCart = (product: ProductDto) => {
    setCart((prev) => {
      const existing = prev.find(
        (c) => c.product.sku === product.sku && (!c.modifiers || c.modifiers.length === 0),
      );
      if (existing) {
        return prev.map((c) =>
          c.id === existing.id
            ? { ...c, qty: c.qty + 1 }
            : c
        );
      }
      const id = `${product.sku}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
      return [...prev, { id, product, qty: 1 }];
    });
    resetIdle();
  };

  const handleConfirmModifiers = (selections: ModifierSelection[], totalPriceMinor: number) => {
    if (!customizingProduct) return;
    const prod = customizingProduct;
    setCustomizingProduct(null);
    const customizedProduct: ProductDto = {
      ...prod,
      price: {
        ...prod.price,
        minor_units: totalPriceMinor,
      },
    };
    const id = `${prod.sku}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    setCart((prev) => [
      ...prev,
      {
        id,
        product: customizedProduct,
        qty: 1,
        modifiers: selections,
      },
    ]);
    resetIdle();
  };

  const updateQty = (id: string, delta: number) => {
    setCart((prev) => {
      const next = prev
        .map((c) =>
          c.id === id
            ? { ...c, qty: Math.max(0, c.qty + delta) }
            : c
        )
        .filter((c) => c.qty > 0);
      return next;
    });
    resetIdle();
  };

  const totalMinor = cart.reduce((s, c) => s + c.product.price.minor_units * c.qty, 0);

  const processOrder = async (method: 'counter' | 'qris') => {
    if (!claimKioskOrder(orderingRef, attemptRef, cart.length)) return;
    // Capture the session this order belongs to. Every step below re-checks it,
    // so the idle timeout can discard an abandoned order instead of watching it
    // complete (KIOSK-IDLE-01).
    const generation = sessionGeneration.current;
    const sessionIsCurrent = () => sessionGeneration.current === generation;
    setProcessingOrder(true);
    try {
      const cartId = await startKioskCart(sessionToken, currency, cart, sessionIsCurrent);
      if (cartId === null) return;
      const saleResult = await completeKioskSale(sessionToken, cartId, method, attemptRef.current);
      await finishKioskOrder({
        sessionToken,
        saleResult,
        orderType,
        tableNumber,
        method,
        totalMinor,
        sessionIsCurrent,
        setOrderSuccess,
        setCart,
        attemptRef,
      });
    } catch (error) {
      console.error('Kiosk checkout failed', error);
      addToast({
        message: requiredLocalized(l10n, 'kiosk-checkout-error'),
        type: 'warning',
      });
    } finally {
      // A stale chain must not clear the flag for the session that replaced it:
      // endSession already reset its own.
      if (sessionIsCurrent()) {
        orderingRef.current = false;
        setProcessingOrder(false);
      }
    }
  };

  if (idle) {
    return <KioskAttractView onWake={resetIdle} />;
  }

  if (checkout) {
    return (
      <KioskCheckoutOrSuccess
        orderSuccess={orderSuccess}
        countdown={countdown}
        onDone={endSession}
        cart={cart}
        currency={currency}
        payable={payable}
        totalMinor={totalMinor}
        processingOrder={processingOrder}
        showQrisModal={showQrisModal}
        onPayCounter={async () => { await processOrder('counter'); }}
        onPayQris={() => {
          // A QRIS prompt moves real money and its reference is what the
          // bank-notification matcher compares against
          // (ui/src/components/QrisQrDisplay.tsx:109). Without a priced
          // payable the screen would ask for the un-taxed line sum, so it
          // says why instead (KIOSK-PRE-TAX-TOTAL-01).
          if (!payable) {
            addToast({
              message: requiredLocalized(l10n, 'kiosk-payable-unavailable'),
              type: 'warning',
            });
            return;
          }
          setShowQrisModal(true);
          resetIdle();
        }}
        onBack={() => setCheckout(false)}
        onCloseQris={() => setShowQrisModal(false)}
        onQrisConfirmed={async () => {
          setShowQrisModal(false);
          await processOrder('qris');
        }}
      />
    );
  }

  return (
    <KioskMainView
      orderType={orderType}
      tableNumber={tableNumber}
      onOrderTypeChange={(nextOrderType) => { setOrderType(nextOrderType); resetIdle(); }}
      onTableNumberChange={(nextTableNumber) => { setTableNumber(nextTableNumber); resetIdle(); }}
      categories={categories}
      activeCategory={activeCategory}
      onSelectCategory={setActiveCategory}
      loadError={loadError}
      onRetryLoad={loadMenu}
      products={filtered}
      currency={currency}
      onProductClick={handleProductCardClick}
      cart={cart}
      payable={payable}
      totalMinor={totalMinor}
      onUpdateQty={updateQty}
      onCheckout={() => setCheckout(true)}
      customizingProduct={customizingProduct}
      onConfirmModifiers={handleConfirmModifiers}
      onCloseModifiers={() => setCustomizingProduct(null)}
    />
  );
}
