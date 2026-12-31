import { useState, useCallback, useEffect, useRef } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import {
  listGiftCards,
  freezeGiftCard,
  unfreezeGiftCard,
  topUpGiftCard,
  type GiftCardWithTransactions,
  type GiftCardFilter,
} from '@/api/giftCards';
import { useToast } from '@/components/Toast';
import { requiredLocalized, EmptyState } from '@/components';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useOptionalCurrency } from '@/contexts/CurrencyContext';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { formatStoreDayShort, storeDayOf } from '@/features/sales/eodReportRows';
import { NoGiftCardsIcon } from '@/components/EmptyStateIllustrations';
import { l10nErrorMessage } from '@/utils/app-error';
import { asArray } from '@/utils/ipc-payload';
import { formatMoney, parseMoneyInput } from '@/types/domain';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { Skeleton } from '@/components/Skeleton';
import IssueGiftCardModal from './IssueGiftCardModal';
import './GiftCardsScreen.css';

const STATUS_CLASS: Record<string, string> = {
  active: 'gift-card-status--active',
  frozen: 'gift-card-status--frozen',
  redeemed: 'gift-card-status--redeemed',
  expired: 'gift-card-status--expired',
};

/** Short readable date in the active locale (guards invalid ISO strings). */
function formatDate(iso: string, locale: string, storeTz: string | null): string {
  // A gift card's issue/expiry day and every ledger row are STORE events
  // (STORE-EVENT-STAMP-DEVICE-ZONE-01, GIFT-CARD-... same class): reading them with a
  // bare toLocaleDateString() put the printed day on the DEVICE calendar.
  //
  // A date-only string ('YYYY-MM-DD') is already a store DAY, not an instant -- turning
  // it into UTC midnight and then re-reading it in a west-of-UTC zone showed the day
  // BEFORE, which is the off-by-one the store-day helpers exist to prevent. So: a day
  // stays a day; an instant is shifted into the store's zone first.
  if (/^\d{4}-\d{2}-\d{2}$/.test(iso)) return formatStoreDayShort(iso, locale);
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) return iso;
  return formatStoreDayShort(storeDayOf(ms, storeTz), locale);
}

/** Gift card management screen — list, search, filter, freeze/unfreeze, top up, and issue gift cards. */
export default function GiftCardsScreen() {
  const { l10n } = useLocalization();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  // The card list and ledger print store dates, not the device calendar.
  const storeTz = useStoreTimezone(sessionToken);
  // The store's currency, used to read the top-up amount. Each CARD carries its own
  // currency from the API for display, but the amount the operator TYPES is in the
  // store's — that is the only currency the till is ringing up in.
  const currencyCtx = useOptionalCurrency();
  const currency = currencyCtx?.currency ?? 'IDR';
  // Dates follow the active Fluent locale (not the browser default).
  const numLocale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  const [cards, setCards] = useState<GiftCardWithTransactions[]>([]);
  const [loading, setLoading] = useState(true);
  const [search, setSearch] = useState('');
  const [statusFilter, setStatusFilter] = useState('');
  const [showIssueModal, setShowIssueModal] = useState(false);
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [topUpCardId, setTopUpCardId] = useState<string | null>(null);
  const [topUpAmount, setTopUpAmount] = useState('');
  const [topUpError, setTopUpError] = useState('');
  // GIFT-CARD-DOUBLE-TOPUP-01. `top_up_gift_card` is ADDITIVE and carries no
  // idempotency key (a second call increments the balance again and writes a second
  // ledger row), so two dispatches of this handler are twice the stored value. The
  // button's disabled state is the NEXT render; a double tap both arrives before it.
  // Same shape as KasbonSettlementModal's paymentPendingRef, for the same reason.
  const topUpPendingRef = useRef(false);
  const [topUpBusy, setTopUpBusy] = useState(false);
  // Same double-tap class for freeze/unfreeze: the button has no
  // busy/disabled state, so it stayed live for the whole IPC round trip.
  // The core refuses the replay (freeze_gift_card refuses an already-frozen
  // card, unfreeze_gift_card an active one), so a second tap landed in the
  // catch and toasted 'Failed to toggle freeze' over a toggle that had
  // succeeded, and both taps raced load(). Keyed by card number so a
  // deliberate toggle on another card mid-flight is not swallowed.
  // Released in finally so a failed toggle can be retried deliberately.
  const freezePendingRef = useRef<Set<string>>(new Set());
  const { addToast } = useToast();
  // A rejected read used to be reported only by an auto-dismissing toast, so the
  // render fell through to the empty state and claimed there are no gift cards,
  // on a screen whose whole purpose is showing balances the store owes customers.
  const [loadError, setLoadError] = useState<string | null>(null);

  // GIFT-CARD-SEARCH-ANSWER-RACE-01. The search box starts one read per change, so
  // several are in flight at once and they settle in whatever order the network
  // delivers them — the handler had no idea which query it was answering. A late
  // answer for an abandoned query overwrote the newer list with another search's
  // cards (wrong stored-value balance on screen), and a late FAILURE for one raised
  // 'Failed to load gift cards' over rows that had loaded fine. Only the newest read
  // may speak: the sequence travels with the await and is compared before any state
  // is written. Same shape as the live-flag guards in usePosShifts/useStoreTimezone.
  const loadSeqRef = useRef(0);

  const load = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    setLoading(true);
    setLoadError(null);
    try {
      const filter: GiftCardFilter = {};
      if (search.trim()) filter.search = search.trim();
      if (statusFilter) filter.status = statusFilter;
      const result = await listGiftCards(sessionToken, filter);
      if (seq !== loadSeqRef.current) return;
      setCards(asArray<typeof result[number]>(result));
    } catch {
      if (seq !== loadSeqRef.current) return;
      addToast({ message: requiredLocalized(l10n, 'gift-cards-error-load'), type: 'error' });
      // Keep the cards already on screen: a failed refresh must not delete the
      // balances the operator was reading.
      setLoadError(requiredLocalized(l10n, 'gift-cards-error-load'));
    } finally {
      // The skeleton is the newest read's to clear; an abandoned read ending must not
      // hide the spinner a later read is still owed.
      if (seq === loadSeqRef.current) setLoading(false);
    }
  }, [search, statusFilter, addToast, l10n, sessionToken]);

  useEffect(() => { load(); }, [load]);

  const handleFreezeToggle = useCallback(async (cardNumber: string, currentStatus: string) => {
    if (freezePendingRef.current.has(cardNumber)) return;
    freezePendingRef.current.add(cardNumber);
    try {
      if (currentStatus === 'frozen') {
        await unfreezeGiftCard(sessionToken, cardNumber);
      } else {
        await freezeGiftCard(sessionToken, cardNumber);
      }
      await load();
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10n, 'gift-cards-error-freeze'), type: 'error' });
    } finally {
      freezePendingRef.current.delete(cardNumber);
    }
  }, [load, addToast, l10n, sessionToken]);

  const handleTopUp = useCallback(async (cardNumber: string, cardCurrency: string) => {
    // Currency-aware: the typed value is MAJOR units, so "50" is $50.00 (5000 minor)
    // on a 2-exponent currency and Rp 50 (50 minor) on IDR. Reading it as raw minor
    // units under-issued by 100x on a USD till — the same defect the issue form had.
    // `parseMoneyInput` rejects the over-precision and non-numeric cases the old
    // `Number.isInteger` guard caught, so its result is the whole validation.
    // CURRENCY GUARD, the same one the tender panel got (round 244). `amount_minor` is a
    // DENOMINATION, not a value: the operator types in the STORE's currency (:61), while
    // `top_up_gift_card` (crates/kasirmu-core/src/db/gift_cards.rs:673) credits the CARD's
    // balance and refuses a currency that disagrees with it (validate_card_for_top_up, :687).
    // Typed 50 on an IDR till against a KWD card, that is 50 fils (0.050 KWD) instead of
    // 50 KWD: a 1000x under-credit written into stored value.
    //
    // CORE NOW REFUSES THIS TOO (measured 2026-10-26). `refuse_currency_mismatch` is
    // called at gift_cards.rs:962, after the status check so a frozen card still reports
    // its status. So this guard is no longer the only line of defence -- it is the one
    // that produces a message the operator can act on, before the round trip. Keeping
    // both is deliberate: the core guard is the correctness one, this is the UX one.
    // Converting instead of refusing would need a rate and an owner ruling.
    if (cardCurrency !== currency) {
      setTopUpError(
        l10n.getString('gift-cards-payment-currency-mismatch', {
          cardCurrency,
          saleCurrency: currency,
        }),
      );
      return;
    }
    const amount = parseMoneyInput(topUpAmount, currency);
    if (amount === null || amount <= 0) {
      setTopUpError(l10n.getString('gift-cards-topup-invalid'));
      return;
    }
    setTopUpError('');
    // Taken AFTER the refusals above, which return before the finally that clears it.
    if (topUpPendingRef.current) return;
    topUpPendingRef.current = true;
    setTopUpBusy(true);
    try {
      await topUpGiftCard(sessionToken, cardNumber, amount, currency);
      setTopUpCardId(null);
      setTopUpAmount('');
      await load();
    } catch (err) {
      setTopUpError(l10nErrorMessage(err, l10n, 'gift-cards-error-topup'));
    } finally {
      // Released however the write settled: a failed top-up must not lock the card
      // out of a retry for the rest of the session.
      topUpPendingRef.current = false;
      setTopUpBusy(false);
    }
  }, [topUpAmount, load, l10n, sessionToken, currency]);

  return (
    <div className="gift-cards-page">
      <div className="gift-cards-header">
        <Localized id="gift-cards-title">
          <h1 className="gift-cards-title">Gift Cards</h1>
        </Localized>
        <Button variant="primary" onClick={() => setShowIssueModal(true)}>
          <Localized id="gift-cards-issue-btn">+ Issue New Card</Localized>
        </Button>
      </div>

      <div className="gift-cards-toolbar">          <input
            type="text"
            className="gift-cards-search"
            id="gift-cards-search"
            name="gift-cards-search"
            placeholder={l10n.getString('gift-cards-search-placeholder')}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            aria-label={l10n.getString('gift-cards-search-aria')}
          />
        <select
          className="gift-cards-status-filter"
          value={statusFilter}
          onChange={(e) => setStatusFilter(e.target.value)}
          aria-label={l10n.getString('gift-cards-status-aria')}
        >
          <Localized id="gift-cards-status-all"><option value="">All Statuses</option></Localized>
          <Localized id="gift-cards-status-active"><option value="active">Active</option></Localized>
          <Localized id="gift-cards-status-frozen"><option value="frozen">Frozen</option></Localized>
          <Localized id="gift-cards-status-redeemed"><option value="redeemed">Redeemed</option></Localized>
          <Localized id="gift-cards-status-expired"><option value="expired">Expired</option></Localized>
        </select>
      </div>

      {loadError && (
        <div className="gift-cards-load-error" role="alert">
          <span>{loadError}</span>
          <button type="button" className="gift-cards-load-retry" onClick={load}>
            <Localized id="retry"><span>Retry</span></Localized>
          </button>
        </div>
      )}

      {loading ? (
        <div className="gift-cards-loading-skeleton" aria-hidden="true">
          <div className="gift-cards-header">
            <Skeleton variant="block" width="7rem" height="1.75rem" />
            <Skeleton variant="block" width="8rem" height="2.25rem" />
          </div>
          <div className="gift-cards-toolbar">
            <Skeleton variant="block" width="100%" height="2.25rem" />
            <Skeleton variant="block" width="8.75rem" height="2.25rem" />
          </div>
          <div className="gift-cards-list">
            {Array.from({ length: 3 }).map((_, i) => (
              <Card key={i} shadow="sm" className="gift-card-card">
                <div className="gift-card-summary">
                  <div className="gift-card-summary-left">
                    <Skeleton variant="text" width={`${7 + (i % 3) * 2}rem`} />
                    <Skeleton variant="text" width="4rem" />
                  </div>
                  <div className="gift-card-summary-right">
                    <Skeleton variant="block" width="4rem" height="1.125rem" style={{ borderRadius: 'var(--radius-full)' }} />
                    <Skeleton variant="text" width="5rem" />
                    <Skeleton variant="text" width="0.625rem" />
                  </div>
                </div>
              </Card>
            ))}
          </div>
        </div>
      ) : cards.length === 0 && loadError ? null : cards.length === 0 ? (
        <Card shadow="sm">
          <EmptyState
            region="table"
            icon={<NoGiftCardsIcon />}
            title={requiredLocalized(l10n, 'gift-cards-no-cards')}
          />
        </Card>
      ) : (
        <div className="gift-cards-list">
          {cards.map((gc) => (
            <Card key={gc.card.id} shadow="sm" className="gift-card-card">
              <button
                type="button"
                className="gift-card-summary"
                aria-expanded={expandedId === gc.card.id}
                onClick={() => setExpandedId(expandedId === gc.card.id ? null : gc.card.id)}
              >
                <div className="gift-card-summary-left">
                  <span className="gift-card-number">{gc.card.card_number}</span>
                  {gc.card.issued_to && (
                    <span className="gift-card-issued-to">{gc.card.issued_to}</span>
                  )}
                </div>
                <div className="gift-card-summary-right">
                  <span className={`gift-card-status ${STATUS_CLASS[gc.card.status] || ''}`}>
                    {l10n.getString(`gift-cards-status-${gc.card.status}`, null, gc.card.status)}
                  </span>
                  <span className="gift-card-balance">
                    {formatMoney({ minor_units: gc.card.current_balance_minor, currency: gc.card.currency }, numLocale)}
                  </span>
                  <span className={`gift-card-expand ${expandedId === gc.card.id ? 'expanded' : ''}`}>
                    &#9660;
                  </span>
                </div>
              </button>

              {expandedId === gc.card.id && (
                <div className="gift-card-detail">
                  <div className="gift-card-info-grid">
                    <div className="gift-card-info-item">
                      <Localized id="gift-cards-info-initial-balance"><span className="gift-card-info-label">Initial Balance</span></Localized>
                      <span>{formatMoney({ minor_units: gc.card.initial_balance_minor, currency: gc.card.currency }, numLocale)}</span>
                    </div>
                    <div className="gift-card-info-item">
                      <Localized id="gift-cards-info-issued"><span className="gift-card-info-label">Issued</span></Localized>
                      <span>{formatDate(gc.card.issue_date, numLocale, storeTz)}</span>
                    </div>
                    {gc.card.expiry_date && (
                      <div className="gift-card-info-item">
                        <Localized id="gift-cards-info-expires"><span className="gift-card-info-label">Expires</span></Localized>
                        <span>{formatDate(gc.card.expiry_date, numLocale, storeTz)}</span>
                      </div>
                    )}
                  </div>

                  <div className="gift-card-actions">
                    {gc.card.status === 'active' || gc.card.status === 'frozen' ? (
                      <Button
                        variant="ghost"
                        onClick={() => handleFreezeToggle(gc.card.card_number, gc.card.status)}
                      >
                        {gc.card.status === 'frozen' ? (
                          <Localized id="gift-cards-unfreeze"><span>Unfreeze</span></Localized>
                        ) : (
                          <Localized id="gift-cards-freeze"><span>Freeze</span></Localized>
                        )}
                      </Button>
                    ) : null}
                    {gc.card.status === 'active' && (
                      <Button variant="primary" onClick={() => setTopUpCardId(gc.card.id)}>
                        <Localized id="gift-cards-top-up"><span>Top Up</span></Localized>
                      </Button>
                    )}
                  </div>

                  {topUpCardId === gc.card.id && (
                    <div className="gift-card-topup-form">
                      <input
                        type="number"
                        className="gift-card-topup-input"
                        id="gift-card-topup-amount"
                        name="gift-card-topup-amount"
                        placeholder={requiredLocalized(l10n, 'gift-cards-topup-placeholder', { currency })}
                        value={topUpAmount}
                        onChange={(e) => { setTopUpAmount(e.target.value); setTopUpError(''); }}
                        aria-label={requiredLocalized(l10n, 'gift-cards-topup-aria')}
                      />
                      <Localized id="gift-cards-confirm-topup">
                        <Button variant="primary" loading={topUpBusy} disabled={topUpBusy} onClick={() => handleTopUp(gc.card.card_number, gc.card.currency)}>
                          <span>Confirm Top-Up</span>
                        </Button>
                      </Localized>
                      <Localized id="gift-cards-cancel-topup">
                        <Button variant="ghost" onClick={() => { setTopUpCardId(null); setTopUpAmount(''); }}>
                          <span>Cancel</span>
                        </Button>
                      </Localized>
                      {topUpError && <div className="gift-card-topup-error">{topUpError}</div>}
                    </div>
                  )}

                  {gc.transactions.length > 0 && (
                    <div className="gift-card-transactions">
                      <Localized id="gift-cards-recent-transactions">
                        <h4 className="gift-card-txn-title">Recent Transactions</h4>
                      </Localized>
                      <table className="gift-card-txn-table">
                        <thead>
                          <tr>
                            <Localized id="gift-cards-txn-type"><th>Type</th></Localized>
                            <Localized id="gift-cards-txn-amount"><th>Amount</th></Localized>
                            <Localized id="gift-cards-txn-balance"><th>Balance</th></Localized>
                            <Localized id="gift-cards-txn-notes"><th>Notes</th></Localized>
                            <Localized id="gift-cards-txn-date"><th>Date</th></Localized>
                          </tr>
                        </thead>
                        <tbody>{gc.transactions.map((txn) => (
                            <tr key={txn.id}>
                              <td>
                                <span className={`gift-card-txn-type gift-card-txn-type--${txn.txn_type}`}>
                                  {l10n.getString(`gift-cards-txn-${txn.txn_type}`, null, txn.txn_type)}
                                </span>
                              </td>
                              <td className={`gift-card-txn-amount ${txn.amount_minor < 0 ? 'negative' : 'positive'}`}>
                                {txn.amount_minor > 0 ? '+' : ''}
                                {formatMoney({ minor_units: Math.abs(txn.amount_minor), currency: gc.card.currency }, numLocale)}
                              </td>
                              <td>{formatMoney({ minor_units: txn.balance_after_minor, currency: gc.card.currency }, numLocale)}</td>
                              <td className="gift-card-txn-notes">{txn.notes}</td>
                              <td className="gift-card-txn-date">{formatDate(txn.created_at, numLocale, storeTz)}</td>
                            </tr>
                          ))}
</tbody>
                      </table>
                    </div>
                  )}
                </div>
              )}
            </Card>
          ))}
        </div>
      )}

      {showIssueModal && (
        <IssueGiftCardModal
          sessionToken={sessionToken}
          onClose={() => setShowIssueModal(false)}
          onIssued={() => {
            setShowIssueModal(false);
            load();
          }}
        />
      )}
    </div>
  );
}
