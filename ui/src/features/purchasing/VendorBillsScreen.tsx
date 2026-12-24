import { useState, useCallback, useEffect, useMemo, useRef } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { Button } from '@/components/Button';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { useToast } from '@/components/Toast';
import { requiredLocalized, EmptyState } from '@/components';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { useCurrency } from '@/contexts/CurrencyContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { isoDaysAgo } from '@/features/analytics/analytics-data';
import { minorUnitExponent, parseMoneyInput } from '@/types/domain';
import {
  listPayablesScoped,
  createPayableScoped,
  recordPayablePaymentScoped,
  writeOffPayableScoped,
  type PayableDto,
} from '@/api/payables';
import { listSuppliers, type SupplierDto } from '@/api/purchasing';
import { l10nErrorMessage } from '@/utils/app-error';
import { joinPerCurrency, sumRowsByCurrency } from '@/utils/moneyByCurrency';
import { isTabletShell } from '@/utils/shellKind';
import './VendorBillsScreen.css';

function formatMinor(minor: number, currency: string): string {
  const exp = minorUnitExponent(currency);
  return (minor / 10 ** exp).toLocaleString(undefined, {
    minimumFractionDigits: exp,
    maximumFractionDigits: exp,
  });
}

/**
 * Route-level withdrawal for the tablet shell.
 *
 * Payables is a desktop-only command module: `apps/mobile-tauri` registers none of
 * its five names (the tablet section of `scripts/ipc-parity-allowlist.json` lists
 * `create_payable_scoped`, `list_payables_scoped`, `record_payable_payment_scoped`,
 * `write_off_payable_scoped` and `get_ap_aging_report_scoped`), yet this screen is
 * registered on every shell (`features/index.ts` <- `main.mobile.tsx`) with no gate.
 * On a tablet a cold start therefore showed all-zero debt stats over an empty table
 * (the list read is skipped below), and the header's "+ Add Vendor Bill" form
 * accepted a bill and reported "Vendor bill recorded successfully" while the IPC
 * behind it was skipped by `if (!isTabletShell())` -- a write the operator watched
 * succeed and that never existed. The payment and write-off handlers carry the same
 * skipped-call-then-success shape; they were unreachable only because the list above
 * them never loads.
 *
 * Deliberately hook-free and rendered before the content mounts, the same shape as
 * `TopologyTabletNotice` (TopologyScreen.tsx:65): not one payables call can fire,
 * because the component that owns them never runs.
 */
function VendorBillsTabletNotice() {
  return (
    <section className="vendor-bills-tablet-unavailable" data-testid="vendor-bills-tablet-unavailable">
      <h1 className="vendor-bills-tablet-unavailable__title">
        <Localized id="vendor-bills-tablet-unavailable-title">Vendor bills need the desktop</Localized>
      </h1>
      <p className="vendor-bills-tablet-unavailable__body">
        <Localized id="vendor-bills-tablet-unavailable-body">
          Supplier debt is recorded and settled on the desktop app. This tablet does not carry the
          payables commands, so no bill can be created or paid here.
        </Localized>
      </p>
    </section>
  );
}

export default function VendorBillsScreen() {
  if (isTabletShell()) return <VendorBillsTabletNotice />;
  return <VendorBillsScreenContent />;
}

function VendorBillsScreenContent() {
  const { l10n } = useLocalization();
  const l10nRef = useRef(l10n);
  l10nRef.current = l10n;
  const { currency } = useCurrency();
  const { addToast } = useToast();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';

  const [payables, setPayables] = useState<PayableDto[]>([]);
  const [suppliers, setSuppliers] = useState<SupplierDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [filter, setFilter] = useState<'all' | 'open' | 'partial' | 'paid' | 'overdue'>('all');

  // Repayment Modal state
  const [payingPayable, setPayingPayable] = useState<PayableDto | null>(null);
  const [paymentAmountInput, setPaymentAmountInput] = useState('');
  const [paymentMethod, setPaymentMethod] = useState('cash');
  const [paymentNote, setPaymentNote] = useState('');
  const [payingLoading, setPayingLoading] = useState(false);
  // Write-off confirmation. This was a window.confirm, which a native blocking
  // dialog cannot be styled, localised beyond the two button labels, or driven
  // by a test; ConfirmDialog is the house replacement.
  const [writeOffTarget, setWriteOffTarget] = useState<PayableDto | null>(null);
  const [writeOffLoading, setWriteOffLoading] = useState(false);

  // Manual Add Bill Modal state
  const [showAddModal, setShowAddModal] = useState(false);
  const [newSupplierId, setNewSupplierId] = useState('');
  const [newRef, setNewRef] = useState('');
  const [newAmountInput, setNewAmountInput] = useState('');
  // PURCHASING-DUE-DATE-DEVICE-CLOCK-01 (twin of the ReceivePoModal default). The due
  // date proposed here was `new Date()` plus 30 LOCAL days read back as the UTC day, so
  // it named the previous day for an eastern store until the local clock passed the
  // offset, and the next day for a western one after it — a payment-schedule error on
  // the bill the supplier holds. Anchored to the STORE's calendar (REP-03) instead, and
  // held as a draft so an untouched field re-anchors when the offset arrives late.
  const storeTz = useStoreTimezone(sessionToken);
  const defaultDueDate = isoDaysAgo(-30, storeTz);
  const [newDueDateDraft, setNewDueDateDraft] = useState<string | null>(null);
  const newDueDate = newDueDateDraft ?? defaultDueDate;
  const [newNote, setNewNote] = useState('');
  const [addLoading, setAddLoading] = useState(false);

  // VENDOR-BILL-DOUBLE-PAYMENT-01. All three writers here are ADDITIVE at the core —
  // record_payable_payment inserts a payable_payments row and decrements the balance,
  // create_payable inserts a payable, write_off_payable settles it — and `payingLoading`
  // / `addLoading` are React state, so their disabled and loading attributes are only
  // correct on the NEXT render. A double tap dispatches twice before that render and
  // disburses (or invents) the money twice. The guard has to be synchronous.
  const payPendingRef = useRef(false);
  const addPendingRef = useRef(false);
  const writeOffPendingRef = useRef(false);

  const payTrapRef = useRef<HTMLDivElement>(null);
  const addTrapRef = useRef<HTMLDivElement>(null);

  useFocusTrap(payTrapRef, !payingLoading && !!payingPayable, () => setPayingPayable(null));
  useFocusTrap(addTrapRef, !addLoading && showAddModal, () => setShowAddModal(false));

  const loadData = useCallback(async () => {
    setLoading(true);
    try {
      // `list_payables_scoped` is not registered on the tablet shell -- payables are a
      // desktop-first authoring surface (see apps/desktop-tauri/src/commands/payables.rs
      // and the `payables` note in scripts/ipc-parity-allowlist.json). Calling it there
      // rejected with `command not found`, and the catch below turned that into a load
      // error for the whole screen. Suppliers load everywhere; payables only where the
      // command actually exists.
      const suppliersRes = await listSuppliers(sessionToken);
      if (!isTabletShell()) {
        setPayables(await listPayablesScoped(sessionToken));
      }
      setSuppliers(suppliersRes);
    } catch {
      addToast({ message: requiredLocalized(l10nRef.current, 'vendor-bills-error-load'), type: 'error' });
    } finally {
      setLoading(false);
    }
  }, [sessionToken, addToast]);

  useEffect(() => {
    loadData();
  }, [loadData]);

  const supplierMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const s of suppliers) {
      map.set(s.id, s.name);
    }
    return map;
  }, [suppliers]);

  // Derived stats
  //
  // MIXED-CURRENCY-TOTALS-01: the outstanding figure used to be one running
  // `+= p.balance.minor_units` across every open/partial bill, rendered with the
  // STORE's code (`{currency} {formatMinor(total, currency)}`). A USD supplier
  // bill beside the store's IDR ones therefore produced "IDR 2,005,000" — two
  // currencies added together and labelled with one of them. The table rows below
  // were always per-currency correct. sumRowsByCurrency keeps each code's own
  // minor units so the headline can print one amount per currency.
  const stats = useMemo(() => {
    let overdueCount = 0;
    let openCount = 0;
    const outstanding: Array<{ total_minor: number; currency: string }> = [];

    for (const p of payables) {
      if (p.status === 'open' || p.status === 'partial') {
        outstanding.push({ total_minor: p.balance.minor_units, currency: p.balance.currency });
        openCount++;
        if (p.is_overdue) {
          overdueCount++;
        }
      }
    }

    return { outstandingPerCurrency: sumRowsByCurrency(outstanding), overdueCount, openCount };
  }, [payables]);

  const filteredPayables = useMemo(() => {
    if (filter === 'all') return payables;
    if (filter === 'overdue') return payables.filter((p) => p.is_overdue && (p.status === 'open' || p.status === 'partial'));
    return payables.filter((p) => p.status === filter);
  }, [payables, filter]);

  // Open Repayment Drawer
  const handleOpenPay = useCallback((p: PayableDto) => {
    setPayingPayable(p);
    const exp = minorUnitExponent(p.balance.currency);
    setPaymentAmountInput((p.balance.minor_units / 10 ** exp).toString());
    setPaymentMethod('cash');
    setPaymentNote('');
  }, []);

  const handleConfirmPayment = useCallback(async () => {
    if (!payingPayable) return;
    if (payPendingRef.current) return;
    payPendingRef.current = true;
    setPayingLoading(true);
    try {
      const minor = parseMoneyInput(paymentAmountInput, payingPayable.balance.currency);
      if (minor === null || minor <= 0) {
        addToast({ message: requiredLocalized(l10nRef.current, 'vendor-bills-error-invalid-amount'), type: 'error' });
        return;
      }
      // `record_payable_payment_scoped` is desktop-only, same as the list above.
      // Guarded rather than left to reject: without this the operator fills the
      // repayment dialog and only then meets `command not found`.
      if (!isTabletShell()) {
        await recordPayablePaymentScoped(sessionToken, {
          payableId: payingPayable.id,
          amount: { minor_units: minor, currency: payingPayable.balance.currency },
          method: paymentMethod,
          ...(paymentNote.trim() ? { note: paymentNote.trim() } : {}),
        });
      }
      addToast({ message: requiredLocalized(l10nRef.current, 'vendor-bills-payment-success'), type: 'success' });
      setPayingPayable(null);
      await loadData();
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10nRef.current, 'vendor-bills-error-pay-failed'), type: 'error' });
    } finally {
      payPendingRef.current = false;
      setPayingLoading(false);
    }
  }, [payingPayable, paymentAmountInput, paymentMethod, paymentNote, sessionToken, addToast, loadData]);

  // Write off debt. The operator confirms in a ConfirmDialog (state below),
  // and this handler runs only on that dialog's onConfirm.
  const handleWriteOffConfirmed = useCallback(async () => {
    if (!writeOffTarget) return;
    if (writeOffPendingRef.current) return;
    writeOffPendingRef.current = true;
    setWriteOffLoading(true);
    try {
      // Write-off is desktop-only too: a terminal, audited money-destruction action.
      if (!isTabletShell()) {
        await writeOffPayableScoped(sessionToken, writeOffTarget.id);
      }
      addToast({ message: requiredLocalized(l10nRef.current, 'vendor-bills-writeoff-success'), type: 'success' });
      setWriteOffTarget(null);
      await loadData();
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10nRef.current, 'vendor-bills-error-writeoff-failed'), type: 'error' });
    } finally {
      writeOffPendingRef.current = false;
      setWriteOffLoading(false);
    }
  }, [writeOffTarget, sessionToken, addToast, loadData]);

  // Add Manual Bill
  const handleCreateBill = useCallback(async () => {
    if (!newSupplierId) {
      addToast({ message: requiredLocalized(l10nRef.current, 'vendor-bills-error-supplier-required'), type: 'error' });
      return;
    }
    const minor = parseMoneyInput(newAmountInput, currency);
    if (minor === null || minor <= 0) {
      addToast({ message: requiredLocalized(l10nRef.current, 'vendor-bills-error-invalid-amount'), type: 'error' });
      return;
    }

    if (addPendingRef.current) return;
    addPendingRef.current = true;
    setAddLoading(true);
    try {
      // Same desktop-only surface: raising a vendor debt is back-office work.
      if (!isTabletShell()) {
        await createPayableScoped(sessionToken, {
          supplierId: newSupplierId,
          source: 'manual',
          amount: { minor_units: minor, currency },
          ...(newRef.trim() ? { reference: newRef.trim() } : {}),
          ...(newDueDate ? { dueDate: newDueDate } : {}),
          ...(newNote.trim() ? { note: newNote.trim() } : {}),
        });
      }
      addToast({ message: requiredLocalized(l10nRef.current, 'vendor-bills-create-success'), type: 'success' });
      setShowAddModal(false);
      setNewSupplierId('');
      setNewRef('');
      setNewAmountInput('');
      setNewNote('');
      await loadData();
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10nRef.current, 'vendor-bills-error-create-failed'), type: 'error' });
    } finally {
      addPendingRef.current = false;
      setAddLoading(false);
    }
  }, [newSupplierId, newAmountInput, currency, newRef, newDueDate, newNote, sessionToken, addToast, loadData]);

  return (
    <div className="vendor-bills-screen">
      <div className="vendor-bills-header">
        <Localized id="vendor-bills-title">
          <h1 className="vendor-bills-title">Vendor Bills (Hutang Supplier)</h1>
        </Localized>
        <Button variant="primary" onClick={() => { setNewDueDateDraft(null); setShowAddModal(true); }}>
          <Localized id="vendor-bills-add-btn">
            <span>+ Add Vendor Bill</span>
          </Localized>
        </Button>
      </div>

      <div className="vendor-bills-stats">
        <div className="vendor-bill-stat-card">
          <Localized id="vendor-bills-stat-outstanding">
            <span className="vendor-bill-stat-label">Total Outstanding Debt</span>
          </Localized>
          <span className="vendor-bill-stat-val">
            {stats.outstandingPerCurrency.length === 0
              ? `${currency} ${formatMinor(0, currency)}`
              : joinPerCurrency(stats.outstandingPerCurrency, (minor, code) => `${code} ${formatMinor(minor, code)}`)}
          </span>
        </div>

        <div className={`vendor-bill-stat-card ${stats.overdueCount > 0 ? 'vendor-bill-stat-card--danger' : ''}`}>
          <Localized id="vendor-bills-stat-overdue">
            <span className="vendor-bill-stat-label">Overdue Bills</span>
          </Localized>
          <span className="vendor-bill-stat-val">{stats.overdueCount}</span>
        </div>

        <div className="vendor-bill-stat-card">
          <Localized id="vendor-bills-stat-open">
            <span className="vendor-bill-stat-label">Unsettled Bills</span>
          </Localized>
          <span className="vendor-bill-stat-val">{stats.openCount}</span>
        </div>
      </div>

      <div className="vendor-bills-filters">
        {(['all', 'open', 'partial', 'paid', 'overdue'] as const).map((f) => (
          <button
            key={f}
            type="button"
            className={`vendor-bills-filter-btn ${filter === f ? 'vendor-bills-filter-btn--active' : ''}`}
            onClick={() => setFilter(f)}
          >
            <Localized id={`vendor-bills-filter-${f}`}>
              <span>{f}</span>
            </Localized>
          </button>
        ))}
      </div>

      <div className="vendor-bills-table-container">
        {loading ? (
          <div style={{ padding: '2rem', textAlign: 'center' }}>
            <Localized id="vendor-bills-loading">
              <span>Loading vendor bills…</span>
            </Localized>
          </div>
        ) : filteredPayables.length === 0 ? (
          <EmptyState
            title={l10n.getString('vendor-bills-empty-title')}
            description={l10n.getString('vendor-bills-empty-message')}
          />
        ) : (
          <table className="vendor-bills-table">
            <thead>
              <tr>
                <Localized id="vendor-bills-col-supplier"><th>Supplier</th></Localized>
                <Localized id="vendor-bills-col-ref"><th>Reference / Bill #</th></Localized>
                <Localized id="vendor-bills-col-status"><th>Status</th></Localized>
                <Localized id="vendor-bills-col-due"><th>Due Date</th></Localized>
                <Localized id="vendor-bills-col-amount"><th>Amount</th></Localized>
                <Localized id="vendor-bills-col-paid"><th>Paid</th></Localized>
                <Localized id="vendor-bills-col-balance"><th>Balance</th></Localized>
                <Localized id="vendor-bills-col-actions" attrs={{ 'aria-label': true }}>
                  <th aria-label={l10n.getString('actions-aria')}>Actions</th>
                </Localized>
              </tr>
            </thead>
            <tbody>
              {filteredPayables.map((p) => {
                const sName = supplierMap.get(p.supplier_id) || p.supplier_id;
                const canPay = p.status === 'open' || p.status === 'partial';
                return (
                  <tr key={p.id}>
                    <td style={{ fontWeight: 600 }}>{sName}</td>
                    <td>{p.reference || p.source || '—'}</td>
                    <td>
                      <span className={`vendor-bill-status-badge vendor-bill-status-badge--${p.status}`}>
                        <Localized id={`vendor-bill-status-${p.status}`}>
                          <span>{p.status}</span>
                        </Localized>
                      </span>
                    </td>
                    <td>
                      {p.due_date ? p.due_date.slice(0, 10) : '—'}
                      {p.is_overdue && canPay && (
                        <Localized id="vendor-bill-badge-overdue">
                          <span className="vendor-bill-overdue-tag">OVERDUE</span>
                        </Localized>
                      )}
                    </td>
                    <td>{p.amount.currency} {formatMinor(p.amount.minor_units, p.amount.currency)}</td>
                    <td>{p.paid.currency} {formatMinor(p.paid.minor_units, p.paid.currency)}</td>
                    <td style={{ fontWeight: 700, color: canPay ? '#dc2626' : undefined }}>
                      {p.balance.currency} {formatMinor(p.balance.minor_units, p.balance.currency)}
                    </td>
                    <td>
                      <div className="vendor-bills-actions-cell">
                        {canPay && (
                          <button
                            type="button"
                            className="vendor-bill-action-btn vendor-bill-action-btn--pay"
                            onClick={() => handleOpenPay(p)}
                          >
                            <Localized id="vendor-bill-action-pay">
                              <span>Pay</span>
                            </Localized>
                          </button>
                        )}
                        {canPay && (
                          <button
                            type="button"
                            className="vendor-bill-action-btn vendor-bill-action-btn--writeoff"
                            onClick={() => setWriteOffTarget(p)}
                          >
                            <Localized id="vendor-bill-action-writeoff">
                              <span>Write Off</span>
                            </Localized>
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </div>

      {/* Pay Disbursement Modal */}
      {payingPayable && (
        <div className="vendor-bills-modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="pay-modal-title">
          <div className="vendor-bills-modal" ref={payTrapRef}>
            <div className="vendor-bills-modal-header">
              <Localized id="vendor-bills-pay-title">
                <h2 id="pay-modal-title" className="vendor-bills-modal-title">Record Vendor Payment</h2>
              </Localized>
              <button
                type="button"
                className="vendor-bills-modal-close"
                onClick={() => setPayingPayable(null)}
                disabled={payingLoading}
                aria-label={l10n.getString('po-form-close-aria')}
              >
                &times;
              </button>
            </div>
            <div className="vendor-bills-modal-body">
              <div style={{ display: 'flex', justifyContent: 'space-between', padding: '0.75rem', backgroundColor: '#f3f4f6', borderRadius: 6 }}>
                <Localized id="vendor-bills-pay-balance-label">
                  <span style={{ color: '#4b5563', fontSize: '0.9rem' }}>Remaining Balance:</span>
                </Localized>
                <span style={{ fontWeight: 700, color: '#dc2626' }}>
                  {payingPayable.balance.currency} {formatMinor(payingPayable.balance.minor_units, payingPayable.balance.currency)}
                </span>
              </div>

              <div>
                {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span at runtime */}
                <label style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem', fontSize: '0.85rem', fontWeight: 500 }}>
                  <Localized id="vendor-bills-pay-tender-label">
                    <span>Payment Tender</span>
                  </Localized>
                  <select
                    className="receive-po-input"
                    value={paymentMethod}
                    onChange={(e) => setPaymentMethod(e.target.value)}
                  >
                    <option value="cash">{l10n.getString('payment-method-cash')}</option>
                    <option value="bank_transfer">{l10n.getString('payment-method-bank-transfer')}</option>
                    <option value="qris">{l10n.getString('payment-method-qris-ewallet')}</option>
                    <option value="card">{l10n.getString('payment-method-card-giro')}</option>
                  </select>
                </label>
              </div>

              <div>
                {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span at runtime */}
                <label style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem', fontSize: '0.85rem', fontWeight: 500 }}>
                  <Localized id="vendor-bills-pay-amount-label">
                    <span>Amount to Pay</span>
                  </Localized>
                  <input
                    type="text"
                    inputMode="decimal"
                    className="receive-po-input"
                    value={paymentAmountInput}
                    onChange={(e) => setPaymentAmountInput(e.target.value)}
                  />
                </label>
              </div>

              <div>
                {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span at runtime */}
                <label style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem', fontSize: '0.85rem', fontWeight: 500 }}>
                  <Localized id="vendor-bills-pay-note-label">
                    <span>Note / Reference</span>
                  </Localized>
                  <input
                    type="text"
                    className="receive-po-input"
                    value={paymentNote}
                    onChange={(e) => setPaymentNote(e.target.value)}
                    placeholder={l10n.getString('vendor-bills-pay-note-placeholder')}
                  />
                </label>
              </div>
            </div>
            <div className="vendor-bills-modal-footer">
              <Button variant="ghost" onClick={() => setPayingPayable(null)} disabled={payingLoading}>
                <Localized id="vendor-bills-btn-cancel"><span>Cancel</span></Localized>
              </Button>
              <Button variant="primary" loading={payingLoading} onClick={handleConfirmPayment}>
                <Localized id="vendor-bills-btn-confirm-pay"><span>Disburse Payment</span></Localized>
              </Button>
            </div>
          </div>
        </div>
      )}

      {/* Add Manual Bill Modal */}
      {showAddModal && (
        <div className="vendor-bills-modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="add-bill-modal-title">
          <div className="vendor-bills-modal" ref={addTrapRef}>
            <div className="vendor-bills-modal-header">
              <Localized id="vendor-bills-add-modal-title">
                <h2 id="add-bill-modal-title" className="vendor-bills-modal-title">Add Vendor Bill</h2>
              </Localized>
              <button
                type="button"
                className="vendor-bills-modal-close"
                onClick={() => setShowAddModal(false)}
                disabled={addLoading}
                aria-label={l10n.getString('po-form-close-aria')}
              >
                &times;
              </button>
            </div>
            <div className="vendor-bills-modal-body">
              <div>
                <label style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem', fontSize: '0.85rem', fontWeight: 500 }}>
                  <Localized id="vendor-bills-field-supplier">
                    <span>Supplier *</span>
                  </Localized>
                  <select
                    className="receive-po-input"
                    value={newSupplierId}
                    onChange={(e) => setNewSupplierId(e.target.value)}
                  >
                    <Localized id="po-form-supplier-select">
                      <option value="">-- Select --</option>
                    </Localized>
                    {suppliers.map((s) => (
                      <option key={s.id} value={s.id}>{s.name}</option>
                    ))}
                  </select>
                </label>
              </div>

              <div>
                {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span at runtime */}
                <label style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem', fontSize: '0.85rem', fontWeight: 500 }}>
                  <Localized id="vendor-bills-field-ref">
                    <span>Invoice / Bill Reference</span>
                  </Localized>
                  <input
                    type="text"
                    className="receive-po-input"
                    value={newRef}
                    onChange={(e) => setNewRef(e.target.value)}
                    placeholder={l10n.getString('vendor-bills-field-ref-placeholder')}
                  />
                </label>
              </div>

              <div>
                {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span at runtime */}
                <label style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem', fontSize: '0.85rem', fontWeight: 500 }}>
                  <Localized id="vendor-bills-field-amount" vars={{ currency }}>
                    <span>Bill Amount ({currency}) *</span>
                  </Localized>
                  <input
                    type="text"
                    inputMode="decimal"
                    className="receive-po-input"
                    value={newAmountInput}
                    onChange={(e) => setNewAmountInput(e.target.value)}
                    placeholder="0"
                  />
                </label>
              </div>

              <div>
                {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span at runtime */}
                <label style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem', fontSize: '0.85rem', fontWeight: 500 }}>
                  <Localized id="vendor-bills-field-due">
                    <span>Due Date</span>
                  </Localized>
                  <input
                    type="date"
                    className="receive-po-input"
                    value={newDueDate}
                    onChange={(e) => setNewDueDateDraft(e.target.value)}
                  />
                </label>
              </div>

              <div>
                {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- accessible text via Localized span at runtime */}
                <label style={{ display: 'flex', flexDirection: 'column', gap: '0.35rem', fontSize: '0.85rem', fontWeight: 500 }}>
                  <Localized id="vendor-bills-field-note">
                    <span>Notes</span>
                  </Localized>
                  <input
                    type="text"
                    className="receive-po-input"
                    value={newNote}
                    onChange={(e) => setNewNote(e.target.value)}
                  />
                </label>
              </div>
            </div>
            <div className="vendor-bills-modal-footer">
              <Button variant="ghost" onClick={() => setShowAddModal(false)} disabled={addLoading}>
                <Localized id="vendor-bills-btn-cancel"><span>Cancel</span></Localized>
              </Button>
              <Button variant="primary" loading={addLoading} onClick={handleCreateBill}>
                <Localized id="vendor-bills-btn-create-bill"><span>Save Bill</span></Localized>
              </Button>
            </div>
          </div>
        </div>
      )}

      <ConfirmDialog
        open={writeOffTarget !== null}
        onCancel={() => setWriteOffTarget(null)}
        onConfirm={handleWriteOffConfirmed}
        variant="danger"
        loading={writeOffLoading}
        title={requiredLocalized(l10nRef.current, 'vendor-bills-title-writeoff')}
        message={requiredLocalized(l10nRef.current, 'vendor-bills-writeoff-confirm')}
      />
    </div>
  );
}
