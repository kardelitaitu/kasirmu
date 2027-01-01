import { useState, useCallback, useEffect, useRef } from 'react';
import AdminLockedFeature from '@/components/AdminLockedFeature';
import { useAdminGate } from '@/contexts/SubscriptionContext';
import { Localized, useLocalization } from '@fluent/react';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import {
  listPromotions,
  createPromotion,
  updatePromotion,
  deletePromotion,
  type Promotion,
  type CreatePromotionArgs,
} from '@/api/promotions';
import { useExitAnimation } from '@/hooks/useExitAnimation';
import { useToast } from '@/components/Toast';
import { requiredLocalized, EmptyState } from '@/components';
import { NoPromotionsIcon } from '@/components/EmptyStateIllustrations';
import { l10nErrorMessage } from '@/utils/app-error';
import { asArray } from '@/utils/ipc-payload';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { Skeleton } from '@/components/Skeleton';
import { formatMoney, formatMoneyInput, parseBalanceInput, parseMoneyInput } from '@/types/domain';
import { useOptionalCurrency } from '@/contexts/CurrencyContext';
import './PromotionManagementScreen.css';

type ModalMode = 'add' | 'edit' | null;

const PROMO_TYPES = ['percentage', 'fixed_amount', 'buy_x_get_y'] as const;

const PROMO_TYPE_LABELS: Record<string, string> = {
  percentage: 'promotions-percentage',
  fixed_amount: 'promotions-fixed-amount',
  buy_x_get_y: 'promotions-buy-x-get-y',
};

/** Short readable date in the active locale (guards invalid ISO strings). */
function formatDate(iso: string, locale: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleDateString(locale);
}

/** Format an ISO UTC timestamp as local `YYYY-MM-DDTHH:mm` for `<input type="datetime-local">`. */
function toDatetimeLocalValue(iso: string | null | undefined): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.substring(0, 16);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

const emptyForm = (): Promotion => ({
  id: '',
  name: '',
  description: '',
  promo_type: 'percentage',
  value_minor: 10,
  min_qty: null,
  trigger_sku: null,
  reward_sku: null,
  reward_qty: null,
  starts_at: null,
  ends_at: null,
  min_order_minor: 0,
  category_id: null,
  active: true,
  created_at: '',
  updated_at: '',
});

/**
 * §B administrative gate (todo-global-saas-1.md): promotion management is
 * an administrative SaaS feature — it locks while the subscription is not
 * `active` while POS operational runtime continues through grace.
 */
export default function PromotionManagementScreen() {
  const { locked } = useAdminGate();
  if (locked) return <AdminLockedFeature />;
  return <PromotionManagementScreenContent />;
}


type PromoL10n = ReturnType<typeof useLocalization>['l10n'];
type PromoExit = ReturnType<typeof useExitAnimation>;

// skipcq: JS-0067 -- ES module scope, not the global scope
function isPromoValueValid(form: Promotion): boolean {
  return form.promo_type === 'fixed_amount'
    ? form.value_minor > 0
    : form.value_minor >= 1 && form.value_minor <= 100;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PromotionListBody({ loading, promotions, loadError, l10n, currency, numLocale, toggleActive, openEdit, setDeleteTarget }: {
  loading: boolean;
  promotions: Promotion[];
  loadError: string | null;
  l10n: PromoL10n;
  currency: string;
  numLocale: string;
  toggleActive: (p: Promotion) => Promise<void>;
  openEdit: (p: Promotion) => void;
  setDeleteTarget: (value: { id: string; name: string } | null) => void;
}) {
  return (
    <>
  {loading ? (
    <div className="promo-mgmt-loading-skeleton" aria-hidden="true">
      <div className="promo-mgmt-header">
        <Skeleton variant="block" width="10rem" height="1.75rem" />
        <Skeleton variant="block" width="9rem" height="2.25rem" />
      </div>
      <div className="promo-mgmt-table-wrap">
        <table className="promo-mgmt-table" aria-hidden="true">
          <thead>
            <tr>
              {['Name', 'Type', 'Value', 'Active', 'Starts', 'Ends', ''].map((_, i) => (
                <th key={i}><Skeleton variant="text" width={i < 6 ? '4rem' : '3rem'} height="0.75rem" /></th>
              ))}
            </tr>
          </thead>
          <tbody>{[0, 1, 2, 3].map((r) => (
              <tr key={r}>
                <td><Skeleton variant="text" width="7rem" height="0.875rem" /></td>
                <td><Skeleton variant="text" width="5rem" height="0.875rem" /></td>
                <td><Skeleton variant="text" width="3rem" height="0.875rem" /></td>
                <td><Skeleton variant="block" width="2.5rem" height="1.375rem" style={{ borderRadius: 'var(--radius-full)' }} /></td>
                <td><Skeleton variant="text" width="5rem" height="0.75rem" /></td>
                <td><Skeleton variant="text" width="5rem" height="0.75rem" /></td>
                <td className="promo-mgmt-actions">
                  <Skeleton variant="block" width="3rem" height="1.375rem" />
                  <Skeleton variant="block" width="3rem" height="1.375rem" />
                </td>
              </tr>
            ))}
</tbody>
        </table>
      </div>
    </div>
  ) : promotions.length === 0 && loadError ? null : promotions.length === 0 ? (
    <Card shadow="sm">
      <EmptyState
        region="table"
        icon={<NoPromotionsIcon />}
        title={requiredLocalized(l10n, 'promotions-no-promotions')}
      />
    </Card>
  ) : (
    <div className="promo-mgmt-table-wrap">
      <table className="promo-mgmt-table" role="grid" aria-label={l10n.getString('promotions-table-label')}>
        <thead>
          <tr>
            <Localized id="promotions-name"><th>Name</th></Localized>
            <Localized id="promotions-type"><th>Type</th></Localized>
            <Localized id="promotions-value"><th>Value</th></Localized>
            <Localized id="promotions-active"><th>Active</th></Localized>
            <Localized id="promotions-starts-at"><th>Starts</th></Localized>
            <Localized id="promotions-ends-at"><th>Ends</th></Localized>
            <th aria-label={l10n.getString('promotions-table-actions')}> </th>
          </tr>
        </thead>
        <tbody>{promotions.map((p) => (
            <tr key={p.id}>
              <td>{p.name}</td>
              <td>
                <Localized id={PROMO_TYPE_LABELS[p.promo_type] ?? 'promotions-percentage'}>
                  <span>{p.promo_type}</span>
                </Localized>
              </td>
              <td>
                {p.promo_type === 'percentage' || p.promo_type === 'buy_x_get_y'
                  ? `${p.value_minor}%`
                  : p.promo_type === 'fixed_amount'
                    ? formatMoney({ minor_units: p.value_minor, currency }, numLocale)
                    : p.value_minor}
              </td>
              <td>
                <label className="promo-mgmt-toggle" aria-label={l10n.getString('promotions-toggle-active', { name: p.name })}>
                  <input
                    type="checkbox"
                    checked={p.active}
                    onChange={() => toggleActive(p)}
                  />
                  <span className="promo-mgmt-toggle-slider" />
                </label>
              </td>
              <td>{p.starts_at ? formatDate(p.starts_at, numLocale) : '—'}</td>
              <td>{p.ends_at ? formatDate(p.ends_at, numLocale) : '—'}</td>
              <td className="promo-mgmt-actions">
                <Localized id="promotions-edit">
                  <button type="button" className="promo-mgmt-btn" onClick={() => openEdit(p)} aria-label={l10n.getString('promotions-edit-label', { name: p.name })}>Edit</button>
                </Localized>
                <Localized id="promotions-delete">
                  <button type="button" className="promo-mgmt-btn promo-mgmt-btn--danger" onClick={() => setDeleteTarget({ id: p.id, name: p.name })} aria-label={l10n.getString('promotions-delete-label', { name: p.name })}>Delete</button>
                </Localized>
              </td>
            </tr>
          ))}
</tbody>
      </table>
    </div>
  )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PromotionDeleteModal({ deleteExit, deleteTarget, deleteModalRef, l10n, deleting, confirmDelete }: {
  deleteExit: PromoExit;
  deleteTarget: { id: string; name: string } | null;
  deleteModalRef: { current: HTMLDivElement | null };
  l10n: PromoL10n;
  deleting: string | null;
  confirmDelete: () => Promise<void>;
}) {
  return (
    <>
  {/* ── Delete confirmation modal ── */}
  {deleteExit.shouldRender && deleteTarget && (
    <div className={`promo-mgmt-overlay${deleteExit.exiting ? ' promo-mgmt-overlay--exiting' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString('promotions-modal-delete-label')}>
      <div ref={deleteModalRef} className={`promo-mgmt-modal${deleteExit.exiting ? ' promo-mgmt-modal--exiting' : ''}`}>
        <div className="promo-mgmt-modal-header">
          <Localized id="promotions-delete-confirm-title">
            <h2 className="promo-mgmt-modal-title">Delete Promotion</h2>
          </Localized>
          <button type="button" className="promo-mgmt-modal-close" onClick={deleteExit.requestClose} aria-label={l10n.getString('close')}>&times;</button>
        </div>
        <div className="promo-mgmt-modal-body">
          <Localized id="promotions-delete-confirm" vars={{ name: deleteTarget.name }}>
            <p>Are you sure you want to delete &quot;{deleteTarget.name}&quot;?</p>
          </Localized>
        </div>
        <div className="promo-mgmt-modal-actions">
          <Localized id="cancel">
            <Button variant="ghost" onClick={deleteExit.requestClose} disabled={deleting !== null}>Cancel</Button>
          </Localized>
          <Localized id="delete">
            <Button variant="danger" loading={deleting !== null} onClick={confirmDelete}>Delete</Button>
          </Localized>
        </div>
      </div>
    </div>
  )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PromotionFormFields({ form, setForm, l10n, currency, valueInput, isValueValid, updateValueInput, changeType, minOrderInput, updateMinOrderInput }: {
  form: Promotion;
  setForm: (updater: (prev: Promotion) => Promotion) => void;
  l10n: PromoL10n;
  currency: string;
  valueInput: string;
  isValueValid: boolean;
  updateValueInput: (raw: string) => void;
  changeType: (next: string) => void;
  minOrderInput: string;
  updateMinOrderInput: (raw: string) => void;
}) {
  return (
    <div className="promo-mgmt-modal-body">
      <div className="promo-mgmt-form">
        <div className="promo-mgmt-field promo-mgmt-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="promo-field-name"><Localized id="promotions-name"><span>Name</span></Localized></label>
          <input id="promo-field-name" type="text" value={form.name} onChange={(e) => setForm((prev) => ({ ...prev, name: e.target.value }))} required aria-label={l10n.getString('promotions-field-name')} />
        </div>

        <div className="promo-mgmt-field promo-mgmt-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="promo-field-type"><Localized id="promotions-type"><span>Type</span></Localized></label>
          <select id="promo-field-type" value={form.promo_type} onChange={(e) => changeType(e.target.value)} aria-label={l10n.getString('promotions-field-type')}>
            {PROMO_TYPES.map((t) => (
              <option key={t} value={t}>
                {requiredLocalized(l10n, PROMO_TYPE_LABELS[t] ?? 'promotions-percentage')}
              </option>
            ))}
          </select>
        </div>

        <div className="promo-mgmt-field promo-mgmt-field--horizontal">
          {/* A fixed amount is MONEY and a percentage is not, so the label and the
              control both switch with the type. The money branch is a text field with
              `inputMode="decimal"`: a native number input cannot hold "7.50" for a
              currency with an exponent and coerces its value to a JS number, so the
              operator cannot type a trailing zero (measured on PriceOverrideModal in
              round 56, same class). */}
          <label htmlFor="promo-field-value">
            {form.promo_type === 'fixed_amount' ? (
              <Localized id="promotions-field-value-money" vars={{ currency }}>
                <span>{'Value (' + currency + ')'}</span>
              </Localized>
            ) : (
              <Localized id="promotions-field-value"><span>Value</span></Localized>
            )}
          </label>
          {form.promo_type === 'fixed_amount' ? (
            <input
              id="promo-field-value"
              type="text"
              inputMode="decimal"
              value={valueInput}
              aria-invalid={!isValueValid}
              onChange={(e) => updateValueInput(e.target.value)}
              aria-label={l10n.getString('promotions-field-value-money', { currency })}
            />
          ) : (
            <input
              id="promo-field-value"
              type="number"
              min={1}
              max={100}
              value={form.value_minor}
              aria-invalid={!isValueValid}
              onChange={(e) => {
                // Whole number only — ignore fractional in-progress input
                // instead of silently truncating it via parseInt.
                const v = Number(e.target.value);
                if (e.target.value === '' || (Number.isInteger(v) && v >= 0)) {
                  setForm((prev) => ({ ...prev, value_minor: e.target.value === '' ? 0 : v }));
                }
              }}
              aria-label={l10n.getString('promotions-field-value')}
            />
          )}
        </div>

        {form.promo_type === 'buy_x_get_y' && (
          <>
            <div className="promo-mgmt-field promo-mgmt-field--horizontal">
              {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
              <label htmlFor="promo-field-min-qty"><Localized id="promotions-min-qty"><span>Min Qty</span></Localized></label>
              <input id="promo-field-min-qty" type="number" min={0} value={form.min_qty ?? ''} onChange={(e) => {
                // Whole number only — ignore fractional in-progress input
                // instead of silently truncating it via parseInt.
                const v = Number(e.target.value);
                if (e.target.value === '' || (Number.isInteger(v) && v >= 0)) {
                  setForm((prev) => ({ ...prev, min_qty: e.target.value === '' ? null : v }));
                }
              }} aria-label={l10n.getString('promotions-field-min-qty')} />
            </div>
            <div className="promo-mgmt-field promo-mgmt-field--horizontal">
              {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
              <label htmlFor="promo-field-trigger-sku"><Localized id="promotions-trigger-sku"><span>Trigger SKU</span></Localized></label>
              <input id="promo-field-trigger-sku" type="text" value={form.trigger_sku ?? ''} onChange={(e) => setForm((prev) => ({ ...prev, trigger_sku: e.target.value || null }))} aria-label={l10n.getString('promotions-field-trigger-sku')} />
            </div>
            <div className="promo-mgmt-field promo-mgmt-field--horizontal">
              {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
              <label htmlFor="promo-field-reward-sku"><Localized id="promotions-reward-sku"><span>Reward SKU</span></Localized></label>
              <input id="promo-field-reward-sku" type="text" value={form.reward_sku ?? ''} onChange={(e) => setForm((prev) => ({ ...prev, reward_sku: e.target.value || null }))} aria-label={l10n.getString('promotions-field-reward-sku')} />
            </div>
            <div className="promo-mgmt-field promo-mgmt-field--horizontal">
              {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
              <label htmlFor="promo-field-reward-qty"><Localized id="promotions-reward-qty"><span>Reward Qty</span></Localized></label>
              <input id="promo-field-reward-qty" type="number" min={0} value={form.reward_qty ?? ''} onChange={(e) => {
                // Whole number only — ignore fractional in-progress input
                // instead of silently truncating it via parseInt.
                const v = Number(e.target.value);
                if (e.target.value === '' || (Number.isInteger(v) && v >= 0)) {
                  setForm((prev) => ({ ...prev, reward_qty: e.target.value === '' ? null : v }));
                }
              }} aria-label={l10n.getString('promotions-field-reward-qty')} />
            </div>
          </>
        )}

        <div className="promo-mgmt-field promo-mgmt-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="promo-field-starts-at"><Localized id="promotions-field-starts-at"><span>Starts At</span></Localized></label>
          <input id="promo-field-starts-at" type="datetime-local" value={toDatetimeLocalValue(form.starts_at)} onChange={(e) => setForm((prev) => ({ ...prev, starts_at: e.target.value ? new Date(e.target.value).toISOString() : null }))} aria-label={l10n.getString('promotions-field-starts-at')} />
        </div>
        <div className="promo-mgmt-field promo-mgmt-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="promo-field-ends-at"><Localized id="promotions-field-ends-at"><span>Ends At</span></Localized></label>
          <input id="promo-field-ends-at" type="datetime-local" value={toDatetimeLocalValue(form.ends_at)} onChange={(e) => setForm((prev) => ({ ...prev, ends_at: e.target.value ? new Date(e.target.value).toISOString() : null }))} aria-label={l10n.getString('promotions-field-ends-at')} />
        </div>

        <div className="promo-mgmt-field promo-mgmt-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="promo-field-min-order">
            <Localized id="promotions-field-min-order-money" vars={{ currency }}>
              <span>{'Min Order (' + currency + ')'}</span>
            </Localized>
          </label>
          {/* The minimum order is a cart SUBTOTAL, so it is money in every promotion
              type — the same raw-minor-unit defect the fixed-amount value had. */}
          <input
            id="promo-field-min-order"
            type="text"
            inputMode="decimal"
            value={minOrderInput}
            onChange={(e) => updateMinOrderInput(e.target.value)}
            aria-label={l10n.getString('promotions-field-min-order-money', { currency })}
          />
        </div>

        <div className="promo-mgmt-field promo-mgmt-field--horizontal">
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control */}
          <label htmlFor="promo-field-category"><Localized id="promotions-category"><span>Category</span></Localized></label>
          <input id="promo-field-category" type="text" value={form.category_id ?? ''} onChange={(e) => setForm((prev) => ({ ...prev, category_id: e.target.value || null }))} aria-label={l10n.getString('promotions-field-category')} />
        </div>
      </div>
    </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PromotionFormModal({ modalExit, modalMode, promoModalRef, l10n, form, setForm, currency, valueInput, isValueValid, updateValueInput, changeType, minOrderInput, updateMinOrderInput, saving, handleSave }: {
  modalExit: PromoExit;
  modalMode: ModalMode;
  promoModalRef: { current: HTMLDivElement | null };
  l10n: PromoL10n;
  form: Promotion;
  setForm: (updater: (prev: Promotion) => Promotion) => void;
  currency: string;
  valueInput: string;
  isValueValid: boolean;
  updateValueInput: (raw: string) => void;
  changeType: (next: string) => void;
  minOrderInput: string;
  updateMinOrderInput: (raw: string) => void;
  saving: boolean;
  handleSave: () => Promise<void>;
}) {
  return (
    <>
  {/* ── Add / Edit modal ── */}
  {modalExit.shouldRender && modalMode && (
    <div className={`promo-mgmt-overlay${modalExit.exiting ? ' promo-mgmt-overlay--exiting' : ''}`} role="dialog" aria-modal="true" aria-label={l10n.getString(modalMode === 'add' ? 'promotions-modal-add-label' : 'promotions-modal-edit-label')}>
      <div ref={promoModalRef} className={`promo-mgmt-modal promo-mgmt-modal--wide${modalExit.exiting ? ' promo-mgmt-modal--exiting' : ''}`}>
        <div className="promo-mgmt-modal-header">
          <Localized id={modalMode === 'add' ? 'promotions-add' : 'promotions-edit'}>
            <h2 className="promo-mgmt-modal-title">{modalMode === 'add' ? 'Add Promotion' : 'Edit Promotion'}</h2>
          </Localized>
          <button type="button" className="promo-mgmt-modal-close" onClick={modalExit.requestClose} aria-label={l10n.getString('close')}>&times;</button>
        </div>

            <PromotionFormFields
              form={form}
              setForm={setForm}
              l10n={l10n}
              currency={currency}
              valueInput={valueInput}
              isValueValid={isValueValid}
              updateValueInput={updateValueInput}
              changeType={changeType}
              minOrderInput={minOrderInput}
              updateMinOrderInput={updateMinOrderInput}
            />

        <div className="promo-mgmt-modal-actions">
          <Localized id="cancel">
            <Button variant="ghost" onClick={modalExit.requestClose} disabled={saving}>Cancel</Button>
          </Localized>
          <Localized id="save">
            <Button variant="primary" loading={saving} disabled={!form.name.trim() || !isValueValid} onClick={handleSave}>Save</Button>
          </Localized>
        </div>
      </div>
    </div>
  )}
    </>
  );
}

function PromotionManagementScreenContent() {
  const { l10n } = useLocalization();
  // Dates follow the active Fluent locale (not the browser default).
  const numLocale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  const deleteModalRef = useRef<HTMLDivElement>(null);
  const promoModalRef = useRef<HTMLDivElement>(null);
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  // The store's own currency. PROMO-FIXED-AMOUNT-MINOR-UNIT-01: a fixed-amount
  // promotion's `value_minor` is money (promotion_engine.rs:152 caps it against the
  // base), but this screen printed it with a hardcoded 'IDR' and took it as a bare
  // minor-unit count. On a USD store a $5.00 discount listed as 'Rp 5' and an operator
  // typing 5 got $0.05. The currency context is the only correct source; the 'IDR'
  // fallback matches the app default for a render outside a provider (as
  // IssueGiftCardModal does) and is never reached inside the app shell.
  const currency = useOptionalCurrency()?.currency ?? 'IDR';
  const [promotions, setPromotions] = useState<Promotion[]>([]);
  const [loading, setLoading] = useState(true);
  const [modalMode, setModalMode] = useState<ModalMode>(null);
  const [form, setForm] = useState<Promotion>(emptyForm());
  /** What the operator typed for the fixed-amount VALUE — see updateValueInput. */
  const [valueInput, setValueInput] = useState('');
  /** What the operator typed for the minimum order (always money). */
  const [minOrderInput, setMinOrderInput] = useState('');
  const [saving, setSaving] = useState(false);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<{ id: string; name: string } | null>(null);
  const { addToast } = useToast();
  // A rejected read was reported only by an auto-dismissing toast, so the render
  // fell through to the empty state and claimed there are no promotions running,
  // which reads as "nothing is discounted right now" on a screen that decides
  // what customers are charged.
  const [loadError, setLoadError] = useState<string | null>(null);

  const deleteExit = useExitAnimation(!!deleteTarget, () => setDeleteTarget(null));

  const load = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      // asArray: the render maps/filters `promotions` (see utils/ipc-payload).
      const items = await listPromotions(sessionToken);
      setPromotions(asArray<typeof items[number]>(items));
    } catch {
      addToast({ message: requiredLocalized(l10n, 'promotions-error-load'), type: 'error' });
      // Keep the promotions already on screen: a failed refresh must not delete
      // the list the operator was reading.
      setLoadError(requiredLocalized(l10n, 'promotions-error-load'));
    } finally {
      setLoading(false);
    }
  }, [l10n, addToast, sessionToken]);

  useEffect(() => { load(); }, [load]);

  const openAdd = useCallback(() => {
    const blank = emptyForm();
    setForm(blank);
    setValueInput(formatMoneyInput(blank.value_minor, currency));
    setMinOrderInput(formatMoneyInput(blank.min_order_minor, currency));
    setModalMode('add');
  }, [currency]);

  const openEdit = useCallback((p: Promotion) => {
    setForm({ ...p });
    setValueInput(formatMoneyInput(p.value_minor, currency));
    setMinOrderInput(formatMoneyInput(p.min_order_minor, currency));
    setModalMode('edit');
  }, [currency]);

  const closeModal = useCallback(() => {
    setModalMode(null);
  }, []);

  const modalExit = useExitAnimation(!!modalMode, closeModal);

  useFocusTrap(deleteModalRef, deleteExit.shouldRender && !deleteExit.exiting, deleteExit.requestClose);
  useFocusTrap(promoModalRef, modalExit.shouldRender && !modalExit.exiting, modalExit.requestClose);

  // Re-entry guard. `saving` is React state and commits on the NEXT render, so the second
  // dispatch of a real double tap still enters this handler. The create path cannot absorb
  // the replay: `promotions` has only an `id` primary key and NO natural unique (the
  // description, dates, category and value are all free or nullable -- 20260813_init.sql
  // :"CREATE TABLE promotions"), and `create_promotion` mints a fresh id, so nothing on the
  // server refuses the second INSERT. A double tap therefore creates TWO live promotions that
  // both apply at checkout -- a discount given twice, with no error to notice.
  const savePendingRef = useRef(false);

  const isValueValid = isPromoValueValid(form);

  /**
   * Accept a fixed-amount discount as the operator types it.
   *
   * The RAW text is kept so a half-typed "7." is not rewritten under the cursor, and the
   * canonical minor value advances only when the text parses — the same only-commit-valid
   * rule PurchaseOrderForm's cost field follows. An unparsable entry leaves the last good
   * value standing, so Save stays disabled rather than storing a number nobody chose.
   */
  const updateValueInput = useCallback((raw: string) => {
    setValueInput(raw);
    const parsed = parseMoneyInput(raw, currency);
    if (parsed !== null) setForm((prev) => ({ ...prev, value_minor: parsed }));
  }, [currency]);

  /** The minimum order is money in every promotion type (it is a cart subtotal). */
  const updateMinOrderInput = useCallback((raw: string) => {
    setMinOrderInput(raw);
    const parsed = parseBalanceInput(raw, currency);
    if (parsed !== null) setForm((prev) => ({ ...prev, min_order_minor: parsed }));
  }, [currency]);

  /**
   * Switching the type changes what the value field MEANS.
   *
   * A percentage and a fixed amount are different units stored in the same
   * `value_minor` column, so the text field has to be re-seeded from the value the new
   * type will actually save: switching to Fixed Amount seeded with a leftover "25"
   * percent would read as $0.25, and switching back would read as 25%.
   */
  const changeType = useCallback((next: string) => {
    // Computed from the rendered form rather than inside a setForm updater: a setter
    // called from an updater runs during React's render phase, where StrictMode invokes
    // it twice and the input text is written twice as a side effect.
    const value = next === 'fixed_amount'
      ? (form.promo_type === 'fixed_amount' ? form.value_minor : 10)
      : (form.promo_type === 'fixed_amount' ? 10 : form.value_minor);
    setForm({ ...form, promo_type: next, value_minor: value });
    setValueInput(formatMoneyInput(value, currency));
  }, [form, currency]);

  const handleSave = useCallback(async () => {
    if (!form.name.trim() || !isValueValid) return;
    if (savePendingRef.current) return;
    savePendingRef.current = true;
    setSaving(true);
    try {
      if (modalMode === 'add') {
        const args: CreatePromotionArgs = {
          name: form.name,
          description: form.description,
          promo_type: form.promo_type,
          value_minor: form.value_minor,
          min_qty: form.min_qty,
          trigger_sku: form.trigger_sku,
          reward_sku: form.reward_sku,
          reward_qty: form.reward_qty,
          starts_at: form.starts_at,
          ends_at: form.ends_at,
          min_order_minor: form.min_order_minor,
          category_id: form.category_id,
        };
        await createPromotion(sessionToken, args);
      } else {
        await updatePromotion(sessionToken, form);
      }
      closeModal();
      await load();
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10n, 'promotions-error-save'), type: 'error' });
    } finally {
      savePendingRef.current = false;
      setSaving(false);
    }
  }, [form, isValueValid, modalMode, load, closeModal, addToast, l10n, sessionToken]);

  const confirmDelete = useCallback(async () => {
    if (!deleteTarget) return;
    setDeleting(deleteTarget.id);
    setDeleteTarget(null);
    try {
      await deletePromotion(sessionToken, deleteTarget.id);
      await load();
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10n, 'promotions-error-delete'), type: 'error' });
    } finally {
      setDeleting(null);
    }
  }, [deleteTarget, load, addToast, l10n, sessionToken]);

  const toggleActive = useCallback(async (p: Promotion) => {
    try {
      await updatePromotion(sessionToken, { ...p, active: !p.active });
      await load();
    } catch (err) {
      addToast({ message: l10nErrorMessage(err, l10n, 'promotions-error-toggle'), type: 'error' });
    }
  }, [load, addToast, l10n, sessionToken]);

  return (
    <div className="promo-mgmt">
      <div className="promo-mgmt-header">
        <Localized id="promotions-title">
          <h1 className="promo-mgmt-title">Promotions</h1>
        </Localized>
        <Localized id="promotions-add">
          <Button onClick={openAdd}>Add Promotion</Button>
        </Localized>
      </div>

      {loadError && (
        <div className="promo-mgmt-load-error" role="alert">
          <span>{loadError}</span>
          <button type="button" className="promo-mgmt-load-retry" onClick={load}>
            <Localized id="retry"><span>Retry</span></Localized>
          </button>
        </div>
      )}

      <PromotionListBody
        loading={loading}
        promotions={promotions}
        loadError={loadError}
        l10n={l10n}
        currency={currency}
        numLocale={numLocale}
        toggleActive={toggleActive}
        openEdit={openEdit}
        setDeleteTarget={setDeleteTarget}
      />

      <PromotionDeleteModal
        deleteExit={deleteExit}
        deleteTarget={deleteTarget}
        deleteModalRef={deleteModalRef}
        l10n={l10n}
        deleting={deleting}
        confirmDelete={confirmDelete}
      />

      <PromotionFormModal
        modalExit={modalExit}
        modalMode={modalMode}
        promoModalRef={promoModalRef}
        l10n={l10n}
        form={form}
        setForm={setForm}
        currency={currency}
        valueInput={valueInput}
        isValueValid={isValueValid}
        updateValueInput={updateValueInput}
        changeType={changeType}
        minOrderInput={minOrderInput}
        updateMinOrderInput={updateMinOrderInput}
        saving={saving}
        handleSave={handleSave}
      />
    </div>
  );
}
