import { useState, useCallback, useEffect, useRef } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import {
  listExchangeRatesScoped,
  createExchangeRateScoped,
  deleteExchangeRateScoped,
  listCurrenciesScoped,
  formatExchangeRate,
  type ExchangeRateDto,
  type CurrencyDto,
  type CreateExchangeRateArgs,
} from '@/api/currency';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { getSettingScoped, setSettingScoped } from '@/api/settings';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { Skeleton } from '@/components/Skeleton';
import { SettingsPopup, requiredLocalized } from '@/components';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { useToast } from '@/components/Toast';
import { parseMinorUnits } from '@/types/domain';
import { isoToday } from '@/features/analytics/analytics-data';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import './ExchangeRateScreen.css';

// The default effective date used to be today's date read off the DEVICE
// calendar. That is not merely a different-looking value -- it defeated a
// documented contract. create_exchange_rate_scoped resolves the store's IANA
// zone and defaults the effective date to that zone's business date (ADR #48,
// Decision 3: "as_of is a business date resolved in the location's IANA
// zone, not a raw UTC instant"). This form pre-filled the field, so
// effective_date was always sent and the backend default was never reached:
// a terminal in any zone other than the store's saved a rate one day off the
// boundary where the rate goes live.
//
// isoToday() is the shared anchor (features/analytics/analytics-data) that
// reads the store calendar, with FALLBACK_STORE_TZ (UTC, the schema's own
// column default) when the profile has not loaded. reports/DashboardScreen
// made the identical replacement for the identical reason -- see the REP-03
// comment above its own date helpers.
function todayStr(storeTz?: string | null): string {
  return isoToday(storeTz);
}

interface FormData {
  fromCurrency: string;
  toCurrency: string;
  rate: string;
  source: string;
  effectiveDate: string;
}

// The effective date is pre-filled rather than left blank, so the field opens
// on a sensible day. It takes storeTz (not the device) — see todayStr above.
const emptyForm = (storeTz?: string | null): FormData => ({
  fromCurrency: '',
  toCurrency: '',
  rate: '',
  source: '',
  effectiveDate: todayStr(storeTz),
});

/** Settings key read/written by the auto-sync toggle (platform/core keys.rs). */
const RATE_SYNC_ENABLED_KEY = 'rate_sync.enabled';

/** Props for {@link ExchangeRateScreen}. */
export interface ExchangeRateScreenProps {
  /**
   * Render as a BODY inside another page rather than as a standalone screen.
   *
   * The only difference is the title row: a composing page (Settings →
   * Exchange Rates) already renders its own <h1>, so this screen's title would
   * print twice. The Add button STAYS either way — it is the screen's primary
   * action, not decoration, and the composing page has no equivalent.
   *
   * Default false keeps the standalone route (`exchange-rates`) unchanged.
   */
  embedded?: boolean;
}

/** Exchange rate management screen — create and delete currency exchange rates for multi-currency support. */
export default function ExchangeRateScreen({ embedded = false }: ExchangeRateScreenProps = {}) {
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  // CUR-06: route every read/write through the session-scoped commands when
  // a workspace session is active — the legacy commands hit the global
  // database, which in multi-store deployments leaks configuration across
  // stores. Without a session (single-store legacy/dev) fall back to them.
  const { sessionToken: rawSessionToken } = useWorkspace();
  const sessionToken = rawSessionToken ?? '';
  const [rates, setRates] = useState<ExchangeRateDto[]>([]);
  const [currencies, setCurrencies] = useState<CurrencyDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [showModal, setShowModal] = useState(false);
  const [form, setForm] = useState<FormData>(() => emptyForm());
  const [saving, setSaving] = useState(false);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ExchangeRateDto | null>(null);

  // ── Auto-sync toggle (rate_sync.enabled) ───────────────────────────
  // The daemon behind this switch started shipping 2026-09-29 and re-reads
  // the key every cycle, so flipping it takes effect within one cycle (≤ 5
  // minutes while off) without a restart. Default off = the backend default,
  // so an untouched install never makes a network call. A failed READ is not
  // an error state for this screen (unset key, legacy no-session mode): it
  // shows off, which is the truth either way; a failed WRITE toasts.
  const [autoSync, setAutoSync] = useState(false);
  const [autoSyncLoading, setAutoSyncLoading] = useState(true);
  const [autoSyncSaving, setAutoSyncSaving] = useState(false);

  // LOAD-07: request-generation guard — a slow response from an earlier
  // load/unmount must never overwrite newer state.
  const loadSeqRef = useRef(0);

  const load = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    setLoading(true);
    setError(null);
    try {
      const [items, currs] = await Promise.all([
        listExchangeRatesScoped(sessionToken),
        listCurrenciesScoped(sessionToken),
      ]);
      if (seq !== loadSeqRef.current) return;
      // Defensive array coercion, matching the repo's other list reads
      // (EdcTerminalsCard.tsx:71, KdsDeviceStatusIndicator.tsx:98,
      // useLocalPaymentRails.ts:166). The command's declared type is
      // `Promise<ExchangeRateDto[]>`, but nothing at runtime ENFORCES that: a
      // transport that answers `null`/undefined (a legacy build, a mocked or
      // failed IPC that still resolves) stored `undefined` straight into state
      // and the render's `rates.length` (below) threw
      // "Cannot read properties of undefined", blanking the screen. An empty
      // list is the honest reading of "no rows returned", and it degrades to
      // the screen's own empty state instead of a crash.
      setRates(Array.isArray(items) ? items : []);
      setCurrencies(Array.isArray(currs) ? currs : []);
    } catch {
      if (seq !== loadSeqRef.current) return;
      setError(l10n.getString('currency-load-error'));
    } finally {
      if (seq === loadSeqRef.current) {
        setLoading(false);
      }
    }
  }, [l10n, sessionToken]);

  useEffect(() => { load(); }, [load]);

  // Same LOAD-07 request-generation guard the load() above already carries, for
  // the same reason. Deps name sessionToken, so a store switch starts a second
  // read while the first is in flight and a slower earlier one can land last.
  //
  // What makes it worth guarding rather than a label: the switch is the visible
  // state of the RATE-SYNC DAEMON, and this file already refuses to lie about that
  // daemon. The catch arm of toggleAutoSync (:219) rolls the toggle back because
  // "an optimistic toggle that stays flipped lies about the daemon's actual state"
  // -- a stale read here does the same lie from the other direction, showing a
  // daemon state that belongs to the previous store, with no error to hint at it.
  //
  // Rates themselves are NOT at risk: listExchangeRatesScoped feeds only the rate
  // table, and conversions read the stored rate rather than this boolean.
  // PINNED (round 81, 2026-10-13) -- and the three earlier attempts failed for a reason
  // worth keeping, because it tells you which scenario this guard is FOR.
  //
  // WHY EARLIER ATTEMPTS SURVIVED: they switched the token through the workspace mock,
  // which REMOUNTS the screen. A remount gives the new instance its OWN `useRef(0)`, so
  // the two reads report seq=1 against DIFFERENT refs and `seq !== ref` compares 1 to 1
  // forever. There was no race to observe; a probe that forced the stale write showed it
  // applying last while changing nothing on screen, because it landed on a tearing-down
  // instance. Both observations were true and neither implicated the guard.
  //
  // THE PATH THIS GUARD EXISTS FOR is a HOT TOKEN SWAP, not a remount:
  // `WorkspaceContext.swapSessionToken` (ADR #6) changes the token WITHOUT resetting the
  // workspace or instance. FastPINOverlay uses it for a SHARED TOUCHSCREEN, where one
  // operator hands the tablet to the next. The screen stays mounted, `loadAutoSync` deps
  // on `[sessionToken]` so the callback identity changes, the effect re-runs, and BOTH
  // reads share one `autoSyncSeqRef` -- instrumented as seq=[1, 2] against one ref.
  //
  // The pin is `exchangeRateAutoSyncSwap.test.tsx`. It holds the swap's read open, lets
  // the newer read win, then settles the superseded read with the opposite value: deleting
  // the line below fails it with 'the SUPERSEDED read set autoSync after the hot swap's
  // read had already won' (measured). The earlier note's prescription -- force the
  // SHARED-ref path rather than switching the token through the workspace mock -- was
  // right, and a hot token swap is how production reaches it.
  const autoSyncSeqRef = useRef(0);

  const loadAutoSync = useCallback(async () => {
    const seq = ++autoSyncSeqRef.current;
    try {
      const raw = await getSettingScoped(sessionToken || null, RATE_SYNC_ENABLED_KEY);
      if (seq !== autoSyncSeqRef.current) return;
      setAutoSync(raw === '1');
    } catch {
      // Unset key (never written) or no session token: the backend default
      // for this key is "0", which is also what we just rendered.
    } finally {
      if (seq === autoSyncSeqRef.current) {
        setAutoSyncLoading(false);
      }
    }
  }, [sessionToken]);

  useEffect(() => { loadAutoSync(); }, [loadAutoSync]);

  const toggleAutoSync = useCallback(
    async (next: boolean) => {
      setAutoSyncSaving(true);
      try {
        await setSettingScoped(sessionToken || null, RATE_SYNC_ENABLED_KEY, next ? '1' : '0');
        setAutoSync(next);
        addToast({
          message: requiredLocalized(
            l10n,
            next ? 'currency-autosync-enabled' : 'currency-autosync-disabled',
          ),
          type: 'success',
        });
      } catch {
        // Nothing was written, so the switch must go back — an optimistic
        // toggle that stays flipped lies about the daemon's actual state.
        addToast({ message: requiredLocalized(l10n, 'currency-autosync-error'), type: 'error' });
      } finally {
        setAutoSyncSaving(false);
      }
    },
    [sessionToken, l10n, addToast],
  );

  // ADR #48 Decision 3: the effective date is a business date in the store's
  // IANA zone. AnalyticsScreen and reports/DashboardScreen anchor to the same
  // value, so all three screens share one read instead of each inventing its own
  // default. Until it loads (or if the fetch fails) the anchor is
  // FALLBACK_STORE_TZ (UTC, the schema's column default), never the device zone.
  const storeTz = useStoreTimezone();

  const openCreate = useCallback(() => {
    setForm(emptyForm(storeTz));
    setShowModal(true);
  }, [storeTz]);

  // Re-entry guard for the delete, reset where the dialog OPENS rather than where the
  // write settles. A replay that lands while the first delete is still in flight used to
  // dispatch a SECOND deleteExchangeRateScoped for the same id; the row is already gone,
  // the backend answers NotFound (modules/currency/src/repository.rs:437-450), and the
  // catch then reports "Failed to delete exchange rate" over a delete that landed. The
  // same class of defect the Kasbon write-off (round 102) and the shift bar (round 129)
  // both carried, and the same repair: clear the latch on OPEN, never in the finally block.
  const deletePendingRef = useRef(false);

  const handleDeleteClick = useCallback((rate: ExchangeRateDto) => {
    deletePendingRef.current = false;
    setDeleteTarget(rate);
  }, []);

  const closeDelete = useCallback(() => {
    setDeleteTarget(null);
  }, []);

  // Re-entry guard. `saving` is React state and commits on the NEXT render, so the second
  // dispatch of a real double tap still enters this handler. The replay is refused by the
  // natural key -- `exchange_rates` carries UNIQUE (from_currency, to_currency,
  // effective_date) (20260813_init.sql), and the modal defaults the effective date, so both
  // taps send the same triple -- and the catch then shows `currency-save-error`. The
  // operator reads "could not save" over a rate that WAS saved.
  const savePendingRef = useRef(false);

  const handleSave = useCallback(async () => {
    if (savePendingRef.current) return;
    savePendingRef.current = true;
    setSaving(true);
    try {
      // MONEY-02: exact decimal parse at the 6-decimal rate scale;
      // rejects non-decimal garbage and unsafe magnitudes outright.
      const rateMillionths = parseMinorUnits(form.rate, 6);
      if (rateMillionths === null || rateMillionths <= 0) return;

      const args: CreateExchangeRateArgs = {
        from_currency: form.fromCurrency,
        to_currency: form.toCurrency,
        rate_millionths: rateMillionths,
      };
      if (form.source) args.source = form.source;
      if (form.effectiveDate) args.effective_date = form.effectiveDate;
      await createExchangeRateScoped(sessionToken, args);
      setShowModal(false);
      await load();
    } catch {
      addToast({ message: requiredLocalized(l10n, 'currency-save-error'), type: 'error' });
    } finally {
      savePendingRef.current = false;
      setSaving(false);
    }
  }, [form, load, l10n, addToast, sessionToken]);

  const confirmDelete = useCallback(async () => {
    if (!deleteTarget) return;
    if (deletePendingRef.current) return;
    deletePendingRef.current = true;
    const id = deleteTarget.id;
    setDeleting(id);
    setDeleteTarget(null);
    try {
      await deleteExchangeRateScoped(sessionToken, id);
      setDeleting(null);
      await load();
    } catch {
      addToast({ message: requiredLocalized(l10n, 'currency-delete-error'), type: 'error' });
      setDeleting(null);
    }
  }, [deleteTarget, load, l10n, addToast, sessionToken]);

  const currencyOptions = currencies.map((c) => (
    <option key={c.code} value={c.code}>
      {c.code} — {c.name}
    </option>
  ));

  // The rate must also survive the millionths conversion — a sub-0.000001
  // rate would otherwise pass these checks and silently do nothing on Save.
  // MONEY-02: exact parse; null means "not a plain decimal literal".
  const rateMillionths = parseMinorUnits(form.rate, 6);
  const formValid =
    !!form.fromCurrency &&
    !!form.toCurrency &&
    form.fromCurrency !== form.toCurrency &&
    form.rate.trim() !== '' &&
    rateMillionths !== null &&
    rateMillionths > 0;

  return (
    <div className="exchange-rate-config">
      {/* The title row is skipped when embedded (see `embedded` above): the
          composing page owns the <h1>. The Add button remains in both modes. */}
      <div className="exchange-rate-header">
        {!embedded && (
          <Localized id="currency-title">
            <h1 className="exchange-rate-title">Exchange Rates</h1>
          </Localized>
        )}
        <Localized id="currency-btn-add">
          <Button onClick={openCreate}>Add</Button>
        </Localized>
      </div>

      {/* Auto-sync switch — writes rate_sync.enabled; see loadAutoSync above. */}
      <Card shadow="sm">
        <div className="exchange-rate-autosync">
          <div className="exchange-rate-autosync-text">
            <span className="exchange-rate-autosync-label" id="er-autosync-label">
              <Localized id="currency-autosync-title">
                <span>Auto-update rates</span>
              </Localized>
            </span>
            <p className="exchange-rate-autosync-hint">
              <Localized id="currency-autosync-hint">
                <span>Fetches exchange rates on a schedule and stores them with their effective date.</span>
              </Localized>
            </p>
          </div>
          <label className="exchange-rate-switch" htmlFor="er-autosync">
            <input
              id="er-autosync"
              type="checkbox"
              role="switch"
              checked={autoSync}
              aria-checked={autoSync}
              aria-labelledby="er-autosync-label"
              disabled={autoSyncLoading || autoSyncSaving}
              onChange={(e) => toggleAutoSync(e.target.checked)}
            />
            <span className="exchange-rate-switch-slider" aria-hidden="true" />
          </label>
        </div>
      </Card>

      {loading ? (
        <div className="exchange-rate-loading-skeleton" aria-hidden="true">
          <div className="exchange-rate-header">
            <Skeleton variant="block" width="10rem" height="1.75rem" />
            <Skeleton variant="block" width="4rem" height="2.25rem" />
          </div>
          <div className="exchange-rate-table-wrap">
            <table className="exchange-rate-table">
              <thead>
                <tr>
                  {['From', 'To', 'Rate', 'Source', 'Effective Date', ''].map((_, i) => (
                    <th key={i}><Skeleton variant="text" width="4rem" /></th>
                  ))}
                </tr>
              </thead>
              <tbody>{Array.from({ length: 4 }).map((_, r) => (
                  <tr key={r}>
                    <td><Skeleton variant="text" width="3rem" /></td>
                    <td><Skeleton variant="text" width="3rem" /></td>
                    <td><Skeleton variant="text" width="5rem" /></td>
                    <td><Skeleton variant="text" width="4rem" /></td>
                    <td><Skeleton variant="text" width="6rem" /></td>
                    <td><Skeleton variant="block" width="3.5rem" height="1.5rem" /></td>
                  </tr>
                ))}
</tbody>
            </table>
          </div>
        </div>
      ) : error ? (
        <Card shadow="sm">
          <div className="exchange-rate-error">
            <p>{error}</p>
            <Button variant="secondary" onClick={load}>
              <Localized id="error-state-retry"><span>Retry</span></Localized>
            </Button>
          </div>
        </Card>
      ) : rates.length === 0 ? (
        <Card shadow="sm">
          <div className="exchange-rate-empty">
            <Localized id="currency-empty">
              <p>No exchange rates configured</p>
            </Localized>
            <Localized id="currency-btn-add">
              <Button variant="secondary" onClick={openCreate}>Add</Button>
            </Localized>
          </div>
        </Card>
      ) : (
        <div className="exchange-rate-table-wrap">
          <table className="exchange-rate-table" aria-label={l10n.getString('currency-table-label')}>
            <thead>
              <tr>
                <Localized id="currency-col-from"><th>From</th></Localized>
                <Localized id="currency-col-to"><th>To</th></Localized>
                <Localized id="currency-col-rate"><th>Rate</th></Localized>
                <Localized id="currency-col-source"><th>Source</th></Localized>
                <Localized id="currency-col-effective"><th>Effective Date</th></Localized>
                <th aria-label={l10n.getString('currency-table-actions')}> </th>
              </tr>
            </thead>
            <tbody>{rates.map((r) => (
                <tr key={r.id}>
                  <td>{r.from_currency}</td>
                  <td>{r.to_currency}</td>
                  <td>{formatExchangeRate(r)}</td>
                  <td>{r.source === 'manual' ? <Localized id="currency-source-manual"><span>manual</span></Localized> : r.source}</td>
                  <td>{r.effective_date}</td>
                  <td className="exchange-rate-cell-actions">
                    <button
                      type="button"
                      className="exchange-rate-action-btn exchange-rate-action-btn--danger"
                      onClick={() => handleDeleteClick(r)}
                      disabled={deleting === r.id}
                      aria-label={l10n.getString('currency-delete-label', { from: r.from_currency, to: r.to_currency })}
                    >
                      <Localized id="currency-delete">
                        <span>Delete</span>
                      </Localized>
                    </button>
                  </td>
                </tr>
              ))}
</tbody>
          </table>
        </div>
      )}

      <SettingsPopup
        open={showModal}
        onClose={() => setShowModal(false)}
        title={l10n.getString('currency-modal-title')}
        saving={saving}
        onSave={handleSave}
        saveLabel={l10n.getString('currency-btn-save')}
        saveDisabled={!formValid}
        cancelLabel={l10n.getString('currency-btn-cancel')}
      >
        <div className="exchange-rate-field exchange-rate-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="er-field-from" className="exchange-rate-label">
            <Localized id="currency-field-from">
              <span>From Currency</span>
            </Localized>
          </label>
          <select
            className="exchange-rate-input exchange-rate-select"
            id="er-field-from"
            value={form.fromCurrency}
            onChange={(e) => setForm((prev) => ({ ...prev, fromCurrency: e.target.value }))}
          >
            <Localized id="currency-select-placeholder">
              <option value="">Select currency&hellip;</option>
            </Localized>
            {currencyOptions}
          </select>
        </div>

        <div className="exchange-rate-field exchange-rate-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="er-field-to" className="exchange-rate-label">
            <Localized id="currency-field-to">
              <span>To Currency</span>
            </Localized>
          </label>
          <select
            className="exchange-rate-input exchange-rate-select"
            id="er-field-to"
            value={form.toCurrency}
            onChange={(e) => setForm((prev) => ({ ...prev, toCurrency: e.target.value }))}
          >
            <Localized id="currency-select-placeholder">
              <option value="">Select currency&hellip;</option>
            </Localized>
            {currencyOptions}
          </select>
        </div>

        <div className="exchange-rate-field exchange-rate-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="er-field-rate" className="exchange-rate-label">
            <Localized id="currency-field-rate">
              <span>Rate</span>
            </Localized>
          </label>
          <Localized id="currency-rate-placeholder" attrs={{ placeholder: true }}>
            <input
              className="exchange-rate-input"
              type="number"
              id="er-field-rate"
              min="0"
              step="any"
              value={form.rate}
              onChange={(e) => setForm((prev) => ({ ...prev, rate: e.target.value }))}
              placeholder="1.25"
            />
          </Localized>
        </div>

        <div className="exchange-rate-field exchange-rate-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="er-field-source" className="exchange-rate-label">
            <Localized id="currency-field-source">
              <span>Source (optional)</span>
            </Localized>
          </label>
          <Localized id="currency-source-placeholder" attrs={{ placeholder: true }}>
            <input
              className="exchange-rate-input"
              type="text"
              id="er-field-source"
              value={form.source}
              onChange={(e) => setForm((prev) => ({ ...prev, source: e.target.value }))}
              placeholder="e.g. ECB"
            />
          </Localized>
        </div>

        <div className="exchange-rate-field exchange-rate-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="er-field-date" className="exchange-rate-label">
            <Localized id="currency-field-date">
              <span>Effective Date</span>
            </Localized>
          </label>
          <input
            className="exchange-rate-input"
            type="date"
            id="er-field-date"
            value={form.effectiveDate}
            onChange={(e) => setForm((prev) => ({ ...prev, effectiveDate: e.target.value }))}
          />
        </div>
      </SettingsPopup>

      {/* Delete confirmation (currency-delete-confirm) */}
      <ConfirmDialog
        open={deleteTarget !== null}
        onCancel={closeDelete}
        onConfirm={confirmDelete}
        title={l10n.getString('currency-delete-title')}
        message={l10n.getString('currency-delete-confirm')}
        variant="danger"
        loading={deleting !== null}
        confirmLabel={l10n.getString('currency-delete')}
        cancelLabel={l10n.getString('currency-btn-cancel')}
      />
    </div>
  );
}
