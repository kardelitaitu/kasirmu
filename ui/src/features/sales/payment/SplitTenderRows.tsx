/**
 * SplitTenderRows — the split-tender surface of PaymentModal (slice W4-e).
 *
 * Markup only, in the shape ./CashTenderPanel and ./CardTenderPanel set: the
 * split section (title, the Split Evenly / + Add Split action row, each row's
 * method radios + "other" label + amount input + remove button, and the
 * Remaining read-out) together with the toggle that switches the modal into
 * split mode. No state, no effect and no memo moved in, and none created here.
 *
 * THE MONEY GUARD STAYED IN THE SHELL, deliberately and completely.
 * 'splits' / 'splitMode' are the shell's useState values; 'nextSplitId' is the
 * shell's useRef ID ALLOCATOR ('nextSplitId.current++' — a second allocator in
 * here would hand two rows the same React key and the same radio-group name);
 * and addSplit / removeSplit / updateSplit / autoSplitEvenly are the shell's
 * useCallback writers over that state. This component calls them, it never
 * reimplements them. The split arithmetic is likewise not here:
 * 'remainingMinor' arrives as a VALUE from ./useTenderMath
 * ('splitTotals.remaining'), the same BigInt the shell's 'splitComplete'
 * completion predicate reads — and that predicate is why 'canComplete' stays in
 * the page. Nothing in this file decides whether the sale may settle.
 *
 * Money stays i64 / Money end to end. The one amount this file renders is the
 * Remaining read-out, and it still goes through the same
 * 'formatMoney({ minor_units: Number(remainingMinor), currency } as Money)'
 * expression it used in the page — formatMoney from @/types/domain, no float
 * arithmetic, no new formatting helper. A row's amount input keeps holding the
 * decimal-literal string (s.amountMinor) exactly as before; parsing it back to
 * minor units remains the shell's and the hook's job.
 *
 * Strings: 'l10n' comes from the Fluent context here, as it does in the sibling
 * panels, and no new key is introduced — payment-split-title / -evenly / -add /
 * -method-cash / -method-card / -other-placeholder / -amount-placeholder /
 * -remove-aria / -remaining / -toggle are the ten ids the page already used. The
 * gift-card tender (ADR-82) adds no message either: its radio reuses
 * payment-method-gift-card and its number input reuses the gift-cards-payment-
 * input-placeholder / -input-aria ids the gift-card panel already shows.
 * Both Localized render paths are preserved: the 'attrs' form (the two inputs'
 * aria-label + placeholder) and the element form (the visible spans). The DOM
 * ids are unchanged too — #payment-split-toggle-cb and each row's
 * radio-group name.
 *
 * Class names are unchanged and are still styled by ../PaymentModal.css, which
 * the page imports once for the whole modal — the same arrangement the three
 * tender panels rely on. The JSX below is the block the page rendered inline —
 * the `#payment-split-toggle-cb` checkbox and the `.payment-split-section` it
 * opens — verbatim; only the nine call sites named in the props differ.
 */
import { Localized, useLocalization } from '@fluent/react';
import { requiredLocalized } from '@/components/requiredLocalized';
import { formatMoney, type Money } from '@/types/domain';
import type { PaymentMethod } from '@/api/types/payment';

/**
 * Mirror of the canonical PaymentMethod union (from @/api/types/payment).
 */
type SplitRowMethod = PaymentMethod;

/**
 * Structural twin of useSplitTenderState's SplitRow: same fields, same order,
 * plus the gift-card number the `gift_card` method tenders (ADR-82).
 */
export interface SplitTenderRow {
  id: number;
  method: SplitRowMethod;
  otherLabel: string;
  amountMinor: string;
  /** The card a `gift_card` row tenders — carried to the sale in `gateway_reference`. */
  giftCardNumber?: string;
}

/** What a row edit may patch — the hook's Partial<SplitRow>. */
export type SplitTenderPatch = Partial<SplitTenderRow>;

export interface SplitTenderRowsProps {
  /** The shell's splitMode value: renders the section, checks the toggle. */
  splitMode: boolean;
  /** The shell's splits value, verbatim — this file never allocates an id. */
  splits: SplitTenderRow[];
  /** The CHARGE currency (`cartCurrency`) — the unit rows are parsed in and
   *  `remainingMinor` is computed in. */
  currency: string;
  /** splitTotals.remaining from useTenderMath, minor units, BigInt. */
  remainingMinor: bigint;
  /**
   * Per-row: the cashier typed an amount the parser REFUSED. Positional, matching
   * `splits`. The sum treats a refused row as 0n, so without this the row is
   * indistinguishable from a blank one and the Remaining line can read 0 while Complete
   * stays disabled — with no explanation anywhere.
   */
  unreadableRows?: readonly boolean[];
  /** The shell's setSplitMode. */
  onSplitModeChange: (checked: boolean) => void;
  /** The shell's addSplit — allocates the id from the page's nextSplitId ref. */
  onAddSplit: () => void;
  /** The shell's removeSplit. */
  onRemoveSplit: (id: number) => void;
  /** The shell's updateSplit. */
  onUpdateSplit: (id: number, patch: SplitTenderPatch) => void;
  /** The shell's autoSplitEvenly — the minor-units split of the payable. */
  onAutoSplitEvenly: () => void;
  /** Quick party split callback — splits payable evenly across N ways (2, 3, 4, 5). */
  onSplitWays?: (ways: number) => void;
  /**
   * Whether a gift card can be tendered at all (the `gift-cards` entitlement).
   *
   * Defaults to false, the fail-closed direction: an unlicensed tenant cannot
   * submit a tender the backend would refuse. ADR-82 makes the card a TENDER
   * inside the split, settled with the sale, so this is the same gate the
   * gift-card TAB is behind in PaymentModal.
   */
  giftCardOffered?: boolean;
  /**
   * Which half of the component to render.
   *
   * The payment modal lays out in two columns: the tender/entry column on the
   * left and the commit column (total, customer, Complete) on the right. The
   * TOGGLE belongs with the commit decisions — it is one checkbox and it fits
   * the narrow track — while the EDITOR rows must stay in the wide column: each
   * row is a flex line of cash/card/other radios, an other-label input, an
   * amount input and a remove button, and it needs ~383px. Measured on the
   * tablet at the commit column's 266px it overflowed its method group by 93px
   * (76px available, 227px required), so the editor cannot move right.
   *
   * Defaults to 'both' so every existing caller and test is unaffected.
   */
  part?: 'both' | 'toggle' | 'section';
}

/** The split-tender section plus the split-mode toggle. */
export default function SplitTenderRows({
  splitMode,
  splits,
  currency,
  remainingMinor,
  unreadableRows = [],
  onSplitModeChange,
  onAddSplit,
  onRemoveSplit,
  onUpdateSplit,
  onAutoSplitEvenly,
  onSplitWays,
  giftCardOffered = false,
  part = 'both',
}: SplitTenderRowsProps) {
  const { l10n } = useLocalization();
  const showSection = part === 'both' || part === 'section';
  const showToggle = part === 'both' || part === 'toggle';

  return (
    <>
            {showSection && splitMode && (
              <div className="payment-split-section">
                <div className="payment-split-header">
                  <Localized id="payment-split-title">
                    <span className="payment-section-title">Split Payments</span>
                  </Localized>
                  <div className="payment-split-actions">
                    {onSplitWays && (
                      <div className="payment-split-ways-group" role="group" aria-label={requiredLocalized(l10n, 'payment-split-ways-label')}>
                        <span className="payment-split-ways-label">
                          <Localized id="payment-split-ways-label">
                            <span>Split:</span>
                          </Localized>
                        </span>
                        {[2, 3, 4, 5].map((count) => (
                          <button
                            key={count}
                            type="button"
                            className={`payment-split-way-btn ${splits.length === count ? 'payment-split-way-btn--active' : ''}`}
                            aria-label={requiredLocalized(l10n, 'payment-split-ways-aria', { count })}
                            data-testid={`payment-split-ways-${count}`}
                            onClick={() => onSplitWays(count)}
                          >
                            {count}x
                          </button>
                        ))}
                      </div>
                    )}
                    <button
                      type="button"
                      className="payment-split-btn"
                      aria-label={l10n.getString('payment-split-evenly')}
                      onClick={onAutoSplitEvenly}
                    >
                      <Localized id="payment-split-evenly">
                        <span>Split Evenly</span>
                      </Localized>
                    </button>
                    <button
                      type="button"
                      className="payment-split-btn"
                      aria-label={l10n.getString('payment-split-add')}
                      onClick={onAddSplit}
                    >
                      <Localized id="payment-split-add">
                        <span>+ Add Split</span>
                      </Localized>
                    </button>
                  </div>
                </div>

                <div className="payment-split-rows">
                  {splits.map((s, rowIndex) => (
                    <div key={s.id} className="payment-split-row">
                      <div className="payment-split-method-group">
                        {(['cash', 'card'] as const).map((m) => (
                          <label key={m} className="payment-split-radio-label">
                            <input
                              type="radio"
                              name={`split-method-${s.id}`}
                              value={m}
                              checked={s.method === m}
                              onChange={() => onUpdateSplit(s.id, { method: m, otherLabel: '' })}
                            />
                            <span>{m === 'cash' ? l10n.getString('payment-split-method-cash') : l10n.getString('payment-split-method-card')}</span>
                          </label>
                        ))}
                        {/* ADR-82: a gift card is a TENDER, not a post-commit
                            debit. The row names the card so the settlement can
                            carry it as this tender's gateway_reference; the
                            balance and the amount-due cap are re-derived on the
                            server inside the sale's transaction, so nothing here
                            is authoritative. Hidden when the tenant is not
                            licensed for gift cards. */}
                        {giftCardOffered && (
                          <>
                            <label className="payment-split-radio-label">
                              <input
                                type="radio"
                                name={`split-method-${s.id}`}
                                value="gift_card"
                                checked={s.method === 'gift_card'}
                                onChange={() => onUpdateSplit(s.id, { method: 'gift_card', otherLabel: '' })}
                              />
                              <span>{l10n.getString('payment-method-gift-card')}</span>
                            </label>
                            {s.method === 'gift_card' && (
                              <input
                                type="text"
                                className="payment-split-other-input payment-split-gift-card-input"
                                value={s.giftCardNumber ?? ''}
                                onChange={(e) => onUpdateSplit(s.id, { giftCardNumber: e.target.value })}
                                aria-label={l10n.getString('gift-cards-payment-input-aria')}
                                placeholder={l10n.getString('gift-cards-payment-input-placeholder')}
                                autoComplete="off"
                                spellCheck={false}
                              />
                            )}
                          </>
                        )}
                        <div className="payment-split-radio-label">
                          {/* The radio needs its OWN accessible name: it is not
                              wrapped in a <label> like the cash/card pair above
                              (the sibling text input is), so without this it
                              announced as a bare "radio button" and a screen
                              reader could not tell it from the other two. The
                              key already carries the wording. */}
                          <Localized id="payment-split-other-placeholder" attrs={{ 'aria-label': true }}>
                            <input
                              type="radio"
                              name={`split-method-${s.id}`}
                              value="other"
                              checked={s.method === 'other'}
                              onChange={() => onUpdateSplit(s.id, { method: 'other' })}
                            />
                          </Localized>
                            <Localized id="payment-split-other-placeholder" attrs={{ 'aria-label': true, placeholder: true }}>
                            <input
                              type="text"
                              className="payment-split-other-input"
                              value={s.otherLabel}
                              onChange={(e) => onUpdateSplit(s.id, { otherLabel: e.target.value })}
                              disabled={s.method !== 'other'}
                            />
                            </Localized>
                        </div>
                      </div>
                      <div className="payment-split-amount-group">
                        <span className="payment-split-currency">{currency}</span>
                          <Localized id="payment-split-amount-placeholder" attrs={{ placeholder: true, 'aria-label': true }}>
                            <input
                              type="text"
                              className="payment-split-amount-input"
                              inputMode="decimal"
                              value={s.amountMinor}
                              onChange={(e) => onUpdateSplit(s.id, { amountMinor: e.target.value })}
                            />
                          </Localized>
                      </div>
                      {unreadableRows[rowIndex] === true && (
                        <span className="payment-split-unreadable" role="alert">
                          <Localized id="payment-tender-unreadable">
                            <span>Check the amount — use the store&apos;s usual thousands and decimal separators</span>
                          </Localized>
                        </span>
                      )}
                      <button
                        type="button"
                        className="payment-split-remove"
                        aria-label={l10n.getString('payment-split-remove-aria')}
                        onClick={() => onRemoveSplit(s.id)}
                        disabled={splits.length <= 1}
                      >
                        &times;
                      </button>
                    </div>
                  ))}
                </div>

                <div className="payment-split-remaining">
                  <Localized id="payment-split-remaining">
                    <span className="payment-split-remaining-label">Remaining</span>
                  </Localized>
                  <span
                    className={`payment-split-remaining-amount ${
                      remainingMinor !== 0n ? 'payment-split-remaining-positive' : ''
                    }`}
                  >
                    {formatMoney({
                      minor_units: Number(remainingMinor),
                      currency,
                    } as Money)}
                  </span>
                </div>
              </div>
            )}

            {showToggle && (
              <div className="payment-split-toggle">
                <label className="payment-split-toggle-label" htmlFor="payment-split-toggle-cb">
                  <input
                    id="payment-split-toggle-cb"
                    type="checkbox"
                    checked={splitMode}
                    onChange={(e) => onSplitModeChange(e.target.checked)}
                  />
                  {l10n.getString('payment-split-toggle')}
                </label>
              </div>
            )}
    </>
  );
}