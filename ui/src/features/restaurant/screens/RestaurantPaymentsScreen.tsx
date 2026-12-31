import { useState, useEffect, useCallback, useMemo, useRef, type ReactNode } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { requiredLocalized } from '@/components';
import { useToast } from '@/components/Toast';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useTerminalHardware } from '@/hooks/useTerminalHardware';
import { UnsavedChangesDialog } from '@/components/UnsavedChangesDialog';
import SettingsSelect from '@/features/settings/SettingsSelect';
import { getPrimaryLocationScoped } from '@/api/locations';
import { SwitchToggle } from '@/components/SwitchToggle';
import {
  getLocalPaymentMethodsScoped,
  setLocalPaymentMethodsScoped,
  readStaticQrPayload,
  writeStaticQrPayload,
  type LocalPaymentRailArgs,
} from '@/api/local-payment';
import {
  listEdcTerminalsScoped,
  edcTerminalStatusScoped,
  type EdcTerminalDto,
} from '@/api/edc';
import {
  getPaymentGatewayConfigScoped,
  setPaymentGatewayConfigScoped,
} from '@/api/payment-gateways';
import {
  isCoreRail,
  mergeCoreRails,
  computeRailsDirty,
  sanitizeRailCode,
  sanitizeRailParams,
  type DraftRail,
} from './paymentRailsLogic';
import { parseMdrPercent } from './mdrPercent';
import './RestaurantSettingsScreens.css';

// ── Icons ───────────────────────────────────────────────────────────

function CashIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
      <rect x="2" y="6" width="20" height="12" rx="2" />
      <circle cx="12" cy="12" r="2" />
      <path d="M6 12h.01M18 12h.01" />
    </svg>
  );
}

function QrisIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
      <rect x="3" y="3" width="7" height="7" />
      <rect x="14" y="3" width="7" height="7" />
      <rect x="14" y="14" width="7" height="7" />
      <rect x="3" y="14" width="7" height="7" />
    </svg>
  );
}

function EdcIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
      <rect x="4" y="2" width="16" height="20" rx="2" />
      <line x1="8" y1="6" x2="16" y2="6" />
      <line x1="8" y1="10" x2="16" y2="10" />
      <circle cx="8" cy="15" r="1" />
      <circle cx="12" cy="15" r="1" />
      <circle cx="16" cy="15" r="1" />
      <circle cx="8" cy="18" r="1" />
      <circle cx="12" cy="18" r="1" />
      <circle cx="16" cy="18" r="1" />
    </svg>
  );
}

function MidtransIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
      <path d="M12 2L2 7l10 5 10-5-10-5zM2 17l10 5 10-5M2 12l10 5 10-5" />
    </svg>
  );
}

function StripeIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
      <path d="M2 16.1A5 5 0 0 1 5.9 14h12.2a5 5 0 0 1 3.9 2.1" />
      <line x1="12" y1="3" x2="12" y2="15" />
      <path d="m7 8 5-5 5 5" />
    </svg>
  );
}

function GenericRailIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
      <rect x="2" y="5" width="20" height="14" rx="2" />
      <line x1="2" y1="10" x2="22" y2="10" />
    </svg>
  );
}

// ── Payment Method Card Template ────────────────────────────────────

export interface PaymentMethodCardProps {
  id: string;
  title: string;
  description?: string | undefined;
  code: string;
  icon?: ReactNode | undefined;
  badge?: string | undefined;
  badgeVariant?: ('default' | 'primary' | 'success' | 'warning') | undefined;
  enabled: boolean;
  onToggle: (enabled: boolean) => void;
  isCore?: boolean | undefined;
  onRemove?: (() => void) | undefined;
  removeAriaLabel?: string | undefined;
  mountBodyWhenCollapsed?: boolean | undefined;
  children?: ReactNode | undefined;
}

export function PaymentMethodCard({
  id,
  title,
  code,
  icon,
  enabled,
  onToggle,
  isCore = true,
  onRemove,
  removeAriaLabel,
  mountBodyWhenCollapsed = false,
  children,
}: PaymentMethodCardProps) {
  const [isExpanded, setIsExpanded] = useState(enabled);

  useEffect(() => {
    setIsExpanded(enabled);
  }, [enabled]);

  const shouldMountBody = isExpanded || mountBodyWhenCollapsed;

  return (
    <div
      className={`resto-payment-card-wrapper ${isExpanded ? 'resto-payment-card-wrapper--expanded' : 'resto-payment-card-wrapper--collapsed'}`}
      data-testid={`payment-card-${id}`}
    >
      <div className={`resto-payment-card ${isExpanded ? 'resto-payment-card--expanded' : 'resto-payment-card--collapsed'}`}>
        <div className="restaurant-settings-card-header resto-payment-card-header restaurant-rail-row">
          <div className="resto-payment-card-title-group">
            <button
              type="button"
              className="resto-card-expand-btn"
              onClick={() => setIsExpanded((prev) => !prev)}
              aria-expanded={isExpanded}
              aria-controls={`payment-card-body-${id}`}
              aria-label={isExpanded ? `Collapse ${title}` : `Expand ${title}`}
              data-testid={`payment-card-expand-${id}`}
            >
              <span
                className={`resto-card-chevron ${isExpanded ? 'resto-card-chevron--expanded' : ''}`}
                aria-hidden="true"
              >
                <svg
                  width="14"
                  height="14"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2.5"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                >
                  <polyline points="6 9 12 15 18 9" />
                </svg>
              </span>
              {icon && (
                <span className="restaurant-settings-header-icon" aria-hidden="true">
                  {icon}
                </span>
              )}
              <span className="resto-payment-card-title">{title}</span>
            </button>
            <span className="restaurant-rail-code sr-only">{code}</span>
          </div>

          <div className="resto-payment-card-header-actions restaurant-rail-actions">
            {!isCore && onRemove && (
              <button
                type="button"
                className="restaurant-rail-remove"
                onClick={onRemove}
                aria-label={removeAriaLabel || `Remove ${title}`}
                data-testid={`payment-card-remove-${id}`}
              >
                &times;
              </button>
            )}
            <label className="settings-toggle-switch" htmlFor={`rail-toggle-${code}`}>
              <input
                id={`rail-toggle-${code}`}
                type="checkbox"
                role="switch"
                checked={enabled}
                aria-checked={enabled}
                aria-label={title}
                data-testid={`payment-card-toggle-${id}`}
                onChange={(e) => {
                  onToggle(e.target.checked);
                  setIsExpanded(e.target.checked);
                }}
              />
              <span className="settings-toggle-slider" aria-hidden="true" />
            </label>
          </div>
        </div>

        {shouldMountBody && children && (
          <div
            id={`payment-card-body-${id}`}
            className={`resto-payment-card-body ${!isExpanded ? 'resto-payment-card-body--hidden' : ''}`}
          >
            {children}
          </div>
        )}
      </div>
    </div>
  );
}

// ── Main Screen Component ───────────────────────────────────────────

interface PaymentHydrationSetters {
  setCashLocalEnabled: (enabled: boolean) => void;
  setCashCustomLabel: (label: string) => void;
  setCashDrawerAutoKick: (enabled: boolean) => void;
  setActiveCashPresets: (presets: string[]) => void;
  setQrisLocalEnabled: (enabled: boolean) => void;
  setQrisMode: (mode: 'static' | 'dynamic') => void;
  setQrisNmid: (nmid: string) => void;
  setQrisSurcharge: (surcharge: string) => void;
  setCardLocalEnabled: (enabled: boolean) => void;
  setMidtransLocalEnabled: (enabled: boolean) => void;
  setMidtransEnv: (env: 'sandbox' | 'production') => void;
  setMidtransMerchantId: (id: string) => void;
  setMidtransClientKey: (key: string) => void;
  setMidtransServerKey: (key: string) => void;
  setMidtransChannels: (channels: Record<string, boolean>) => void;
  setStripeLocalEnabled: (enabled: boolean) => void;
  setStripeMode: (mode: 'test' | 'live') => void;
  setStripePublishableKey: (key: string) => void;
  setStripeSecretKey: (key: string) => void;
  setStripeReader: (reader: string) => void;
  setStripeCurrency: (currency: string) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function hydrateCashRail(fullDrafts: DraftRail[], setters: PaymentHydrationSetters): void {
  const {
    setCashLocalEnabled,
    setCashCustomLabel,
    setCashDrawerAutoKick,
    setActiveCashPresets,
  } = setters;
  // Hydrate card configurations from merged parameters
          const cash = fullDrafts.find((d) => d.rail_code.toLowerCase() === 'cash');
          if (cash) {
            setCashLocalEnabled(cash.is_enabled);
            setCashCustomLabel(cash.label || 'Cash');
            try {
              const p = JSON.parse(cash.parameters);
              if (typeof p.autoKick === 'boolean') setCashDrawerAutoKick(p.autoKick);
              if (Array.isArray(p.presets) && p.presets.length > 0) setActiveCashPresets(p.presets);
            } catch {
              // Ignore parse error, keep defaults
            }
          }

}

// skipcq: JS-0067 -- ES module scope, not the global scope
function hydrateQrisAndCardRails(fullDrafts: DraftRail[], setters: PaymentHydrationSetters): void {
  const {
    setQrisLocalEnabled,
    setQrisMode,
    setQrisNmid,
    setQrisSurcharge,
    setCardLocalEnabled,
  } = setters;
          const qris = fullDrafts.find((d) => d.rail_code.toLowerCase() === 'qris');
          if (qris) {
            setQrisLocalEnabled(qris.is_enabled);
            try {
              const p = JSON.parse(qris.parameters);
              if (p.mode === 'static' || p.mode === 'dynamic') setQrisMode(p.mode);
              if (p.nmid) setQrisNmid(p.nmid);
              if (p.surcharge) setQrisSurcharge(p.surcharge);
            } catch {
              // Ignore parse error, keep defaults
            }
          }

          const card = fullDrafts.find((d) => d.rail_code.toLowerCase() === 'card');
          if (card) {
            setCardLocalEnabled(card.is_enabled);
          }

}

// skipcq: JS-0067 -- ES module scope, not the global scope
function hydrateMidtransRail(fullDrafts: DraftRail[], setters: PaymentHydrationSetters): void {
  const {
    setMidtransLocalEnabled,
    setMidtransEnv,
    setMidtransMerchantId,
    setMidtransClientKey,
    setMidtransServerKey,
    setMidtransChannels,
  } = setters;
          const midtrans = fullDrafts.find((d) => d.rail_code.toLowerCase() === 'midtrans');
          if (midtrans) {
            setMidtransLocalEnabled(midtrans.is_enabled);
            try {
              const p = JSON.parse(midtrans.parameters);
              if (p.env === 'sandbox' || p.env === 'production') setMidtransEnv(p.env);
              if (p.merchantId) setMidtransMerchantId(p.merchantId);
              if (p.clientKey) setMidtransClientKey(p.clientKey);
              if (p.serverKey) setMidtransServerKey(p.serverKey);
              if (p.channels && typeof p.channels === 'object') setMidtransChannels(p.channels);
            } catch {
              // Ignore parse error, keep defaults
            }
          }

}

// skipcq: JS-0067 -- ES module scope, not the global scope
function hydrateStripeRail(fullDrafts: DraftRail[], setters: PaymentHydrationSetters): void {
  const {
    setStripeLocalEnabled,
    setStripeMode,
    setStripePublishableKey,
    setStripeSecretKey,
    setStripeReader,
    setStripeCurrency,
  } = setters;
          const stripe = fullDrafts.find((d) => d.rail_code.toLowerCase() === 'stripe');
          if (stripe) {
            setStripeLocalEnabled(stripe.is_enabled);
            try {
              const p = JSON.parse(stripe.parameters);
              if (p.mode === 'test' || p.mode === 'live') setStripeMode(p.mode);
              if (p.publishableKey) setStripePublishableKey(p.publishableKey);
              if (p.secretKey) setStripeSecretKey(p.secretKey);
              if (p.reader) setStripeReader(p.reader);
              if (p.currency) setStripeCurrency(p.currency);
            } catch {
              // Ignore parse error, keep defaults
            }
          }

}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyMidtransGateway(
  midtransGw: Awaited<ReturnType<typeof getPaymentGatewayConfigScoped>> | null,
  setters: PaymentHydrationSetters,
): void {
  const {
    setMidtransLocalEnabled,
    setMidtransEnv,
    setMidtransMerchantId,
    setMidtransClientKey,
    setMidtransServerKey,
  } = setters;
            if (midtransGw) {
              setMidtransLocalEnabled(midtransGw.isActive);
              try {
                const p = JSON.parse(midtransGw.configJson);
                if (p.env === 'sandbox' || p.env === 'production') setMidtransEnv(p.env);
                if (p.merchantId) setMidtransMerchantId(p.merchantId);
                if (p.clientKey) setMidtransClientKey(p.clientKey);
                if (p.serverKey) setMidtransServerKey(p.serverKey);
              } catch {
                // Ignore parse error
              }
            }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyStripeGateway(
  stripeGw: Awaited<ReturnType<typeof getPaymentGatewayConfigScoped>> | null,
  setters: PaymentHydrationSetters,
): void {
  const {
    setStripeLocalEnabled,
    setStripeMode,
    setStripePublishableKey,
    setStripeSecretKey,
  } = setters;
            if (stripeGw) {
              setStripeLocalEnabled(stripeGw.isActive);
              try {
                const p = JSON.parse(stripeGw.configJson);
                if (p.mode === 'test' || p.mode === 'live') setStripeMode(p.mode);
                if (p.publishableKey) setStripePublishableKey(p.publishableKey);
                if (p.secretKey) setStripeSecretKey(p.secretKey);
              } catch {
                // Ignore parse error
              }
            }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
async function hydrateGatewayConfigs(
  sessionToken: string,
  setters: PaymentHydrationSetters,
  setLoadFailed: (failed: boolean) => void,
): Promise<void> {
          // Load payment gateway credentials (stored separately in payment_gateways).
          //
          // F4: these two used to `.catch(() => null)` INDEPENDENTLY, which swallowed a
          // failed read. Combined with the `if (midtransGw)` / `if (stripeGw)` guards
          // and the baseline seeded on the success path (the `originalsRef.current.drafts =`
          // assignment) or in the load effect's `finally` (the `draftsRef.current.map` one),
          // both before this point, a failure left the
          // screen looking CLEAN while showing empty fields — so saving wrote the
          // blanks over the stored credentials. The flag is what makes that visible.
          try {
            const [midtransGw, stripeGw] = await Promise.all([
              getPaymentGatewayConfigScoped(sessionToken, 'midtrans').catch(() => {
                setLoadFailed(true);
                return null;
              }),
              getPaymentGatewayConfigScoped(sessionToken, 'stripe').catch(() => {
                setLoadFailed(true);
                return null;
              }),
            ]);
            applyMidtransGateway(midtransGw, setters);
            applyStripeGateway(stripeGw, setters);
          } catch {
            // Ignore error
          }
}

interface SeedPaymentsDirtyBaselineParams {
  cancelled: boolean;
  originalsRef: React.MutableRefObject<{ drafts: DraftRail[]; defaultEdcTerminalId: string }>;
  loadedDraftsRef: React.MutableRefObject<DraftRail[] | null>;
  draftsRef: React.MutableRefObject<DraftRail[]>;
  defaultEdcTerminalIdRef: React.MutableRefObject<string>;
  setDirtyVersion: React.Dispatch<React.SetStateAction<number>>;
  setLoading: (loading: boolean) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function seedPaymentsDirtyBaseline({
  cancelled,
  originalsRef,
  loadedDraftsRef,
  draftsRef,
  defaultEdcTerminalIdRef,
  setDirtyVersion,
  setLoading,
}: SeedPaymentsDirtyBaselineParams): void {
        if (!cancelled) {
          if (originalsRef.current.drafts.length === 0) {
            // Seed from the list the load RECEIVED when there is one. `draftsRef` is
            // mirrored during render, so on the first load it still holds the `useState`
            // initializer — the default rails, not the server's — and seeding that made an
            // untouched screen read dirty, so Back popped the unsaved-changes dialog and
            // Discard could throw away work against a baseline that never existed.
            const seed = loadedDraftsRef.current ?? draftsRef.current;
            draftsRef.current = seed;
            originalsRef.current.drafts = seed.map((d) => ({ ...d }));
            originalsRef.current.defaultEdcTerminalId = defaultEdcTerminalIdRef.current;
            setDirtyVersion((v) => v + 1);
          }
          setLoading(false);
        }
}

interface PaymentsHeaderProps {
  loading: boolean;
  l10n: ReturnType<typeof useLocalization>['l10n'];
  onBack: (() => void) | undefined;
  handleRequestBack: () => void;
  dirty: boolean;
  loadFailed: boolean;
  saving: boolean;
  mdrInvalid: boolean;
  handleSave: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentsHeader({ loading, l10n, onBack, handleRequestBack, dirty, loadFailed, saving, mdrInvalid, handleSave }: PaymentsHeaderProps) {
  return (
    <>
      <header className="restaurant-settings-header" data-testid="restaurant-payments-header">
        <div className="restaurant-settings-header-lead">
          {onBack && (
            <button
              type="button"
              className="restaurant-settings-back-btn"
              onClick={handleRequestBack}
              aria-label={requiredLocalized(l10n, 'back')}
              data-testid="restaurant-payments-back-btn"
            >
              <svg
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                width="18"
                height="18"
                aria-hidden="true"
              >
                <line x1="19" y1="12" x2="5" y2="12" />
                <polyline points="12 19 5 12 12 5" />
              </svg>
            </button>
          )}
          <div className="restaurant-settings-header-title-group">
            <span
              className="restaurant-settings-header-icon"
              data-testid="restaurant-payments-icon"
              aria-hidden="true"
            >
              <svg
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                width="20"
                height="20"
                aria-hidden="true"
              >
                <rect x="2" y="5" width="20" height="14" rx="2" />
                <line x1="2" y1="10" x2="22" y2="10" />
              </svg>
            </span>
            <Localized id="restaurant-payments-title">
              <h1 className="restaurant-settings-title" data-testid="restaurant-payments-title">
                Payment Settings
              </h1>
            </Localized>
          </div>
        </div>

        {!loading && (
          <div className="restaurant-settings-header-actions">
            <span
              className="restaurant-settings-header-dirty"
              style={{ color: dirty || loadFailed ? 'var(--color-warning)' : 'var(--color-fg-muted)' }}
            >
              {/* F4/F18: on `loadFailed` the drafts are DEFAULTS, so "All changes saved"
                  would be a claim about values that were never read. Say what is true. */}
              {loadFailed ? (
                <Localized id="settings-load-failed">
                  <span>Failed to load settings</span>
                </Localized>
              ) : dirty ? (
                <Localized id="restaurant-unsaved-changes">Unsaved changes</Localized>
              ) : (
                <Localized id="restaurant-all-saved">All changes saved</Localized>
              )}
            </span>
            <button
              type="button"
              className={`btn btn--primary btn--md resto-anim-btn ${saving ? 'resto-anim-btn--loading' : ''}`}
              disabled={!dirty || saving || loadFailed || mdrInvalid}
              aria-busy={saving || undefined}
              onClick={handleSave}
              data-testid="restaurant-payments-save-btn"
            >
              <span className="resto-anim-btn__spinner-wrap" aria-hidden="true">
                <span className="resto-anim-btn__spinner" />
              </span>
              <span className="resto-anim-btn__content">
                <Localized id="save">Save Changes</Localized>
              </span>
            </button>
          </div>
        )}
      </header>

    </>
  );
}

interface PaymentsLoadFailedBannerProps {
  loadFailed: boolean;
  setReloadNonce: React.Dispatch<React.SetStateAction<number>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PaymentsLoadFailedBanner({ loadFailed, setReloadNonce }: PaymentsLoadFailedBannerProps) {
  return (
    <>
      {/* F4: the read failed, so the values shown are defaults. Without Retry the
          flag is a one-way latch and Save could never return this session. */}
      {loadFailed && (
        <div className="settings-error-banner" role="alert" data-testid="restaurant-payments-load-error">
          <span>
            <Localized id="settings-load-failed">
              <span>Failed to load settings</span>
            </Localized>
          </span>
          <button
            type="button"
            className="btn btn--secondary btn--sm"
            data-testid="restaurant-payments-load-retry-btn"
            onClick={() => setReloadNonce((n) => n + 1)}
          >
            <Localized id="retry"><span>Retry</span></Localized>
          </button>
        </div>
      )}

    </>
  );
}

interface CashPaymentCardProps {
  l10n: ReturnType<typeof useLocalization>['l10n'];
  cashDraft: DraftRail | undefined;
  cashLocalEnabled: boolean;
  handleToggleCode: (code: string, checked: boolean) => void;
  cashCustomLabel: string;
  setCashCustomLabel: (label: string) => void;
  updateRailLabel: (code: string, label: string) => void;
  cashDrawerAutoKick: boolean;
  setCashDrawerAutoKick: (enabled: boolean) => void;
  updateRailParams: (code: string, newParams: Record<string, unknown>) => void;
  activeCashPresets: string[];
  setActiveCashPresets: React.Dispatch<React.SetStateAction<string[]>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function CashPaymentCard({ l10n, cashDraft, cashLocalEnabled, handleToggleCode, cashCustomLabel, setCashCustomLabel, updateRailLabel, cashDrawerAutoKick, setCashDrawerAutoKick, updateRailParams, activeCashPresets, setActiveCashPresets }: CashPaymentCardProps) {
  return (
    <>
            {/* ── 1. Cash Payment Card ────────────────────────────── */}
            <PaymentMethodCard
              id="cash"
              code="cash"
              title={cashDraft?.label || 'Cash'}
              description={l10n.getString('restaurant-payment-cash-desc')}
              badge={l10n.getString('restaurant-payment-badge-core')}
              badgeVariant="primary"
              icon={<CashIcon />}
              enabled={cashDraft ? cashDraft.is_enabled : cashLocalEnabled}
              onToggle={(enabled) => handleToggleCode('cash', enabled)}
              isCore={true}
            >
              <div className="resto-compact-form">
                <div className="resto-compact-row">
                  <span className="resto-compact-label">{l10n.getString('restaurant-payment-display-label')}</span>
                  <div className="resto-compact-control">
                    <input
                      id="cash-custom-label"
                      type="text"
                      className="settings-input"
                      value={cashCustomLabel}
                      onChange={(e) => {
                        const val = e.target.value;
                        setCashCustomLabel(val);
                        updateRailLabel('cash', val);
                      }}
                      placeholder={l10n.getString('restaurant-payment-cash-placeholder')}
                      aria-label={l10n.getString('restaurant-payment-display-label')}
                      data-testid="cash-custom-label-input"
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <span className="resto-compact-label">{l10n.getString('restaurant-payment-auto-cash-drawer')}</span>
                  <div className="resto-compact-control">
                    {/* The shared control (round 181) rather than a THIRD hand-written copy
                        of this markup. The inline version is where round 179 found `aria-checked`
                        missing while the rail switch above had it; the requirement now lives
                        once, in the component, and is pinned by SwitchToggle.test.tsx. */}
                    <SwitchToggle
                      id="cash-drawer-kick"
                      label={l10n.getString('restaurant-payment-auto-cash-drawer')}
                      checked={cashDrawerAutoKick}
                      onChange={(val) => {
                        setCashDrawerAutoKick(val);
                        updateRailParams('cash', { autoKick: val });
                      }}
                      testId="cash-drawer-kick-toggle"
                    />
                  </div>
                </div>

                <div className="resto-compact-block">
                  <span className="resto-compact-block-title">{l10n.getString('restaurant-payment-cash-presets')}</span>
                  <div className="resto-compact-chips">
                    {['exact', '1000', '2000', '5000', '10000', '20000', '50000', '100000'].map((preset) => {
                      const active = activeCashPresets.some((p) => p.toLowerCase() === preset.toLowerCase());
                      return (
                        <button
                          key={preset}
                          type="button"
                          className={`resto-compact-chip ${active ? 'resto-compact-chip--active' : ''}`}
                          onClick={() => {
                            const next = active
                              ? activeCashPresets.filter((p) => p.toLowerCase() !== preset.toLowerCase())
                              : [...activeCashPresets, preset];
                            setActiveCashPresets(next);
                            updateRailParams('cash', { presets: next });
                          }}
                          aria-pressed={active}
                          data-testid={`cash-preset-${preset.toLowerCase().replace('.', '')}`}
                        >
                          {preset}
                        </button>
                      );
                    })}
                  </div>
                </div>


              </div>
            </PaymentMethodCard>

    </>
  );
}

interface QrisPaymentCardProps {
  l10n: ReturnType<typeof useLocalization>['l10n'];
  mdrInvalid: boolean;
  handleToggleCode: (code: string, checked: boolean) => void;
  updateRailParams: (code: string, newParams: Record<string, unknown>) => void;
  qrisDraft: DraftRail | undefined;
  qrisLocalEnabled: boolean;
  qrisMode: 'static' | 'dynamic';
  setQrisMode: (mode: 'static' | 'dynamic') => void;
  qrisNmid: string;
  setQrisNmid: (nmid: string) => void;
  qrisSurcharge: string;
  setQrisSurcharge: (surcharge: string) => void;
  staticQrValue: string;
  handleStaticQrChange: (value: string) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function QrisPaymentCard({ l10n, mdrInvalid, handleToggleCode, updateRailParams, qrisDraft, qrisLocalEnabled, qrisMode, setQrisMode, qrisNmid, setQrisNmid, qrisSurcharge, setQrisSurcharge, staticQrValue, handleStaticQrChange }: QrisPaymentCardProps) {
  return (
    <>
            {/* ── 2. QRIS Payment Card ────────────────────────────── */}
            <PaymentMethodCard
              id="qris"
              code="qris"
              title={qrisDraft?.label || 'QRIS'}
              description={l10n.getString('restaurant-payment-qris-desc')}
              badge={l10n.getString('restaurant-payment-badge-national-qr')}
              badgeVariant="success"
              icon={<QrisIcon />}
              enabled={qrisDraft ? qrisDraft.is_enabled : qrisLocalEnabled}
              onToggle={(enabled) => handleToggleCode('qris', enabled)}
              isCore={true}
              mountBodyWhenCollapsed={false}
            >
              <div className="resto-compact-form">
                <div className="resto-compact-row">
                  <span className="resto-compact-label">{l10n.getString('restaurant-payment-mode')}</span>
                  <div className="resto-compact-control">
                    <div className="resto-segmented-group" role="group" aria-label={l10n.getString('restaurant-payment-qr-mode')}>
                      <button
                        type="button"
                        className={`resto-segmented-btn ${qrisMode === 'static' ? 'resto-segmented-btn--active' : ''}`}
                        onClick={() => {
                          setQrisMode('static');
                          updateRailParams('qris', { mode: 'static' });
                        }}
                        data-testid="qris-mode-static"
                      >
                        {l10n.getString('restaurant-payment-qr-static')}
                      </button>
                      <button
                        type="button"
                        className={`resto-segmented-btn ${qrisMode === 'dynamic' ? 'resto-segmented-btn--active' : ''}`}
                        onClick={() => {
                          setQrisMode('dynamic');
                          updateRailParams('qris', { mode: 'dynamic' });
                        }}
                        data-testid="qris-mode-dynamic"
                      >
                        {l10n.getString('restaurant-payment-qr-dynamic')}
                      </button>
                    </div>
                  </div>
                </div>

                <div className="resto-compact-block">
                  <label htmlFor="resto-static-qris" className="resto-compact-block-title">
                    <Localized id="settings-localpay-static-qr-label">Static QR payload (EMVCo string)</Localized>
                  </label>
                  <div className="restaurant-static-qr-box">
                    <textarea
                      id="resto-static-qris"
                      className="settings-input"
                      rows={2}
                      placeholder={l10n.getString('restaurant-payment-qr-payload-placeholder')}
                      value={staticQrValue}
                      onChange={(e) => handleStaticQrChange(e.target.value)}
                      aria-label={l10n.getString('restaurant-payment-qr-payload')}
                      spellCheck={false}
                      data-testid="qris-static-payload-input"
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="qris-nmid" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-midtrans-nmid')}
                  </label>
                  <div className="resto-compact-control">
                    <input
                      id="qris-nmid"
                      type="text"
                      className="settings-input"
                      value={qrisNmid}
                      onChange={(e) => {
                        const val = e.target.value;
                        setQrisNmid(val);
                        updateRailParams('qris', { nmid: val });
                      }}
                      placeholder={l10n.getString('restaurant-payment-midtrans-nmid-placeholder')}
                      data-testid="qris-nmid-input"
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="qris-surcharge" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-midtrans-mdr')}
                  </label>
                  <div className="resto-compact-control">
                    <input
                      id="qris-surcharge"
                      type="text"
                      className="settings-input"
                      value={qrisSurcharge}
                      onChange={(e) => {
                        const val = e.target.value;
                        setQrisSurcharge(val);
                        // Only a rate the fee engine can parse reaches the bag. An
                        // empty field clears the intent and writes nothing; an
                        // unreadable one stays on screen (aria-invalid, error below)
                        // so the operator can see and fix it instead of losing it.
                        const parsed = parseMdrPercent(val);
                        if (parsed !== null) updateRailParams('qris', { surcharge: parsed });
                      }}
                      placeholder="0.7"
                      aria-invalid={mdrInvalid ? true : undefined}
                      aria-describedby={mdrInvalid ? 'qris-surcharge-error' : 'qris-surcharge-hint'}
                      data-testid="qris-surcharge-input"
                    />
                  </div>
                </div>
                <p id="qris-surcharge-hint" className="resto-compact-hint" data-testid="qris-surcharge-hint">
                  <Localized id="restaurant-payment-midtrans-mdr-hint">
                    Saved for your records. QRIS sales are not charged this rate.
                  </Localized>
                </p>
                {mdrInvalid && (
                  <p
                    id="qris-surcharge-error"
                    className="resto-compact-error"
                    role="alert"
                    data-testid="qris-surcharge-error"
                  >
                    <Localized id="restaurant-payment-midtrans-mdr-invalid">
                      Enter a percentage like 0.7, with up to 4 decimal places.
                    </Localized>
                  </p>
                )}


              </div>
            </PaymentMethodCard>

    </>
  );
}

interface EdcPaymentCardProps {
  l10n: ReturnType<typeof useLocalization>['l10n'];
  handleToggleCode: (code: string, checked: boolean) => void;
  updateRailParams: (code: string, newParams: Record<string, unknown>) => void;
  cardDraft: DraftRail | undefined;
  cardLocalEnabled: boolean;
  edcTerminals: EdcTerminalDto[];
  defaultEdcTerminalId: string;
  setDefaultEdcTerminalId: (id: string) => void;
  testingEdc: boolean;
  handleTestEdc: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EdcPaymentCard({ l10n, handleToggleCode, updateRailParams, cardDraft, cardLocalEnabled, edcTerminals, defaultEdcTerminalId, setDefaultEdcTerminalId, testingEdc, handleTestEdc }: EdcPaymentCardProps) {
  return (
    <>
            {/* ── 3. EDC Terminal Card ────────────────────────────── */}
            <PaymentMethodCard
              id="card"
              code="card"
              title={cardDraft?.label || 'Card / EDC Terminal'}
              description={l10n.getString('restaurant-payment-card-desc')}
              badge={l10n.getString('restaurant-payment-badge-hardware')}
              badgeVariant="primary"
              icon={<EdcIcon />}
              enabled={cardDraft ? cardDraft.is_enabled : cardLocalEnabled}
              onToggle={(enabled) => handleToggleCode('card', enabled)}
              isCore={true}
              mountBodyWhenCollapsed={true}
            >
              <div className="resto-compact-form">
                <div className="resto-compact-row">
                  <label htmlFor="resto-default-edc" className="resto-compact-label">
                    <Localized id="settings-edc-default-select">Default EDC</Localized>
                  </label>
                  <div className="resto-compact-control">
                    <SettingsSelect
                      id="resto-default-edc"
                      data-testid="edc-default-select"
                      value={defaultEdcTerminalId}
                      onChange={(v: string) => {
                        setDefaultEdcTerminalId(v);
                        updateRailParams('card', { defaultTerminalId: v });
                      }}
                      options={[
                        { value: '', label: l10n.getString('restaurant-payment-edc-none') },
                        ...edcTerminals.map((t) => ({
                          value: t.id,
                          label: `${t.name} (${t.transport} - ${t.address})`,
                        })),
                      ]}
                    />
                    {defaultEdcTerminalId && (
                      <button
                        type="button"
                        className="resto-compact-btn"
                        onClick={handleTestEdc}
                        disabled={testingEdc}
                        data-testid="edc-test-connection-btn"
                      >
                        <Localized id="settings-edc-test">Test Connection</Localized>
                      </button>
                    )}
                  </div>
                </div>


              </div>
            </PaymentMethodCard>

    </>
  );
}

interface MidtransPaymentCardProps {
  addToast: ReturnType<typeof useToast>['addToast'];
  l10n: ReturnType<typeof useLocalization>['l10n'];
  handleToggleCode: (code: string, checked: boolean) => void;
  updateRailParams: (code: string, newParams: Record<string, unknown>) => void;
  midtransDraft: DraftRail | undefined;
  midtransLocalEnabled: boolean;
  midtransEnv: 'sandbox' | 'production';
  setMidtransEnv: (env: 'sandbox' | 'production') => void;
  midtransMerchantId: string;
  setMidtransMerchantId: (id: string) => void;
  midtransClientKey: string;
  setMidtransClientKey: (key: string) => void;
  midtransServerKey: string;
  setMidtransServerKey: (key: string) => void;
  midtransChannels: Record<string, boolean>;
  setMidtransChannels: React.Dispatch<React.SetStateAction<Record<string, boolean>>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function MidtransPaymentCard({ addToast, l10n, handleToggleCode, updateRailParams, midtransDraft, midtransLocalEnabled, midtransEnv, setMidtransEnv, midtransMerchantId, setMidtransMerchantId, midtransClientKey, setMidtransClientKey, midtransServerKey, setMidtransServerKey, midtransChannels, setMidtransChannels }: MidtransPaymentCardProps) {
  return (
    <>
            {/* ── 4. Midtrans Gateway Card ─────────────────────────── */}
            <PaymentMethodCard
              id="midtrans"
              code="midtrans"
              title={midtransDraft?.label || 'Midtrans Gateway'}
              description={l10n.getString('restaurant-payment-midtrans-desc')}
              badge={l10n.getString('restaurant-payment-badge-cloud')}
              badgeVariant="warning"
              icon={<MidtransIcon />}
              enabled={midtransDraft ? midtransDraft.is_enabled : midtransLocalEnabled}
              onToggle={(enabled) => handleToggleCode('midtrans', enabled)}
              isCore={true}
            >
              <div className="resto-compact-form">
                <div className="resto-compact-row">
                  <span className="resto-compact-label">{l10n.getString('restaurant-payment-environment')}</span>
                  <div className="resto-compact-control">
                    <div className="resto-segmented-group" role="group" aria-label={l10n.getString('restaurant-payment-midtrans-env')}>
                      <button
                        type="button"
                        className={`resto-segmented-btn ${midtransEnv === 'sandbox' ? 'resto-segmented-btn--active' : ''}`}
                        onClick={() => {
                          setMidtransEnv('sandbox');
                          updateRailParams('midtrans', { env: 'sandbox' });
                        }}
                        data-testid="midtrans-env-sandbox"
                      >
                        {l10n.getString('restaurant-payment-midtrans-sandbox')}
                      </button>
                      <button
                        type="button"
                        className={`resto-segmented-btn ${midtransEnv === 'production' ? 'resto-segmented-btn--active' : ''}`}
                        onClick={() => {
                          setMidtransEnv('production');
                          updateRailParams('midtrans', { env: 'production' });
                        }}
                        data-testid="midtrans-env-production"
                      >
                        {l10n.getString('restaurant-payment-midtrans-production')}
                      </button>
                    </div>
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="midtrans-merchant-id" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-midtrans-merchant-id')}
                  </label>
                  <div className="resto-compact-control">
                    <input
                      id="midtrans-merchant-id"
                      type="text"
                      className="settings-input"
                      value={midtransMerchantId}
                      onChange={(e) => {
                        const val = e.target.value;
                        setMidtransMerchantId(val);
                        updateRailParams('midtrans', { merchantId: val });
                      }}
                      placeholder={l10n.getString('restaurant-payment-midtrans-merchant-id-placeholder')}
                      data-testid="midtrans-merchant-id-input"
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="midtrans-client-key" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-midtrans-client-key')}
                  </label>
                  <div className="resto-compact-control">
                    <input
                      id="midtrans-client-key"
                      type="text"
                      className="settings-input"
                      value={midtransClientKey}
                      onChange={(e) => {
                        const val = e.target.value;
                        setMidtransClientKey(val);
                        updateRailParams('midtrans', { clientKey: val });
                      }}
                      placeholder={l10n.getString('restaurant-payment-midtrans-client-key-placeholder')}
                      data-testid="midtrans-client-key-input"
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="midtrans-server-key" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-midtrans-server-key')}
                  </label>
                  <div className="resto-compact-control">
                    <input
                      id="midtrans-server-key"
                      type="password"
                      className="settings-input"
                      value={midtransServerKey}
                      onChange={(e) => {
                        const val = e.target.value;
                        setMidtransServerKey(val);
                        updateRailParams('midtrans', { serverKey: val });
                      }}
                      placeholder={l10n.getString('restaurant-payment-midtrans-server-key-placeholder')}
                      data-testid="midtrans-server-key-input"
                    />
                  </div>
                </div>

                <div className="resto-compact-block">
                  <span className="resto-compact-block-title">{l10n.getString('restaurant-payment-payment-channels')}</span>
                  <div className="resto-compact-chips">
                    {[
                      { key: 'gopay', label: l10n.getString('restaurant-payment-midtrans-channel-gopay') },
                      { key: 'shopeepay', label: l10n.getString('restaurant-payment-midtrans-channel-shopeepay') },
                      { key: 'bca_va', label: l10n.getString('restaurant-payment-midtrans-channel-bca') },
                      { key: 'mandiri_va', label: l10n.getString('restaurant-payment-midtrans-channel-mandiri') },
                      { key: 'bni_va', label: l10n.getString('restaurant-payment-midtrans-channel-bni') },
                      { key: 'bri_va', label: l10n.getString('restaurant-payment-midtrans-channel-bri') },
                    ].map((ch) => {
                      const active = Boolean(midtransChannels[ch.key]);
                      return (
                        <button
                          key={ch.key}
                          type="button"
                          className={`resto-compact-chip ${active ? 'resto-compact-chip--active' : ''}`}
                          onClick={() => {
                            const next = { ...midtransChannels, [ch.key]: !midtransChannels[ch.key] };
                            setMidtransChannels(next);
                            updateRailParams('midtrans', { channels: next });
                          }}
                          aria-pressed={active}
                          data-testid={`midtrans-channel-${ch.key}`}
                        >
                          {ch.label}
                        </button>
                      );
                    })}
                  </div>
                </div>



                <div className="resto-compact-row">
                  <span className="resto-compact-label">{l10n.getString('restaurant-payment-connection')}</span>
                  <div className="resto-compact-control">
                    <button
                      type="button"
                      className="resto-compact-btn"
                      onClick={() => {
                        const isConfigured = Boolean(midtransClientKey && midtransServerKey);
                        addToast({
                          // Mirrors the Stripe branch just below, which was already
                          // localized: this screen's credential checks are one pattern
                          // applied per provider, and only Midtrans was left as literals.
                          message: isConfigured
                            ? l10n.getString('restaurant-payment-midtrans-keys-valid', {
                                env: midtransEnv.toUpperCase(),
                              })
                            : l10n.getString('restaurant-payment-midtrans-keys-missing'),
                          type: isConfigured ? 'success' : 'warning',
                        });
                      }}
                      data-testid="midtrans-test-api-btn"
                    >
                      {l10n.getString('restaurant-payment-midtrans-test-keys')}
                    </button>
                  </div>
                </div>
              </div>
            </PaymentMethodCard>

    </>
  );
}

interface StripePaymentCardProps {
  addToast: ReturnType<typeof useToast>['addToast'];
  l10n: ReturnType<typeof useLocalization>['l10n'];
  handleToggleCode: (code: string, checked: boolean) => void;
  updateRailParams: (code: string, newParams: Record<string, unknown>) => void;
  stripeDraft: DraftRail | undefined;
  stripeLocalEnabled: boolean;
  stripeMode: 'test' | 'live';
  setStripeMode: (mode: 'test' | 'live') => void;
  stripePublishableKey: string;
  setStripePublishableKey: (key: string) => void;
  stripeSecretKey: string;
  setStripeSecretKey: (key: string) => void;
  stripeReader: string;
  setStripeReader: (reader: string) => void;
  stripeCurrency: string;
  setStripeCurrency: (currency: string) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function StripePaymentCard({ addToast, l10n, handleToggleCode, updateRailParams, stripeDraft, stripeLocalEnabled, stripeMode, setStripeMode, stripePublishableKey, setStripePublishableKey, stripeSecretKey, setStripeSecretKey, stripeReader, setStripeReader, stripeCurrency, setStripeCurrency }: StripePaymentCardProps) {
  return (
    <>
            {/* ── 5. Stripe Processing Card ────────────────────────── */}
            <PaymentMethodCard
              id="stripe"
              code="stripe"
              title={stripeDraft?.label || 'Stripe Processing'}
              description={l10n.getString('restaurant-payment-stripe-desc')}
              badge={l10n.getString('restaurant-payment-badge-global')}
              badgeVariant="default"
              icon={<StripeIcon />}
              enabled={stripeDraft ? stripeDraft.is_enabled : stripeLocalEnabled}
              onToggle={(enabled) => handleToggleCode('stripe', enabled)}
              isCore={true}
            >
              <div className="resto-compact-form">
                <div className="resto-compact-row">
                  <span className="resto-compact-label">{l10n.getString('restaurant-payment-mode')}</span>
                  <div className="resto-compact-control">
                    <div className="resto-segmented-group" role="group" aria-label={l10n.getString('restaurant-payment-stripe-mode')}>
                      <button
                        type="button"
                        className={`resto-segmented-btn ${stripeMode === 'test' ? 'resto-segmented-btn--active' : ''}`}
                        onClick={() => {
                          setStripeMode('test');
                          updateRailParams('stripe', { mode: 'test' });
                        }}
                        data-testid="stripe-mode-test"
                      >
                        {l10n.getString('restaurant-payment-stripe-test')}
                      </button>
                      <button
                        type="button"
                        className={`resto-segmented-btn ${stripeMode === 'live' ? 'resto-segmented-btn--active' : ''}`}
                        onClick={() => {
                          setStripeMode('live');
                          updateRailParams('stripe', { mode: 'live' });
                        }}
                        data-testid="stripe-mode-live"
                      >
                        {l10n.getString('restaurant-payment-stripe-live')}
                      </button>
                    </div>
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="stripe-pub-key" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-stripe-pub-key')}
                  </label>
                  <div className="resto-compact-control">
                    <input
                      id="stripe-pub-key"
                      type="text"
                      className="settings-input"
                      value={stripePublishableKey}
                      onChange={(e) => {
                        const val = e.target.value;
                        setStripePublishableKey(val);
                        updateRailParams('stripe', { publishableKey: val });
                      }}
                      placeholder="pk_test_51..."
                      data-testid="stripe-pub-key-input"
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="stripe-sec-key" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-stripe-sec-key')}
                  </label>
                  <div className="resto-compact-control">
                    <input
                      id="stripe-sec-key"
                      type="password"
                      className="settings-input"
                      value={stripeSecretKey}
                      onChange={(e) => {
                        const val = e.target.value;
                        setStripeSecretKey(val);
                        updateRailParams('stripe', { secretKey: val });
                      }}
                      placeholder="sk_test_51..."
                      data-testid="stripe-sec-key-input"
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="stripe-reader" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-stripe-reader')}
                  </label>
                  <div className="resto-compact-control">
                    <SettingsSelect
                      id="stripe-reader"
                      data-testid="stripe-reader-select"
                      value={stripeReader}
                      onChange={(v: string) => {
                        setStripeReader(v);
                        updateRailParams('stripe', { reader: v });
                      }}
                      options={[
                        { value: 'wisepos_e', label: l10n.getString('restaurant-payment-reader-wisepos') },
                        { value: 'reader_s700', label: l10n.getString('restaurant-payment-reader-s700') },
                        { value: 'tap_to_pay', label: l10n.getString('restaurant-payment-reader-tap-to-pay') },
                      ]}
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <label htmlFor="stripe-currency" className="resto-compact-label">
                    {l10n.getString('restaurant-payment-currency-label')}
                  </label>
                  <div className="resto-compact-control">
                    <SettingsSelect
                      id="stripe-currency"
                      data-testid="stripe-currency-select"
                      value={stripeCurrency}
                      onChange={(v: string) => {
                        setStripeCurrency(v);
                        updateRailParams('stripe', { currency: v });
                      }}
                      options={[
                        { value: 'IDR', label: l10n.getString('restaurant-payment-currency-idr') },
                        { value: 'USD', label: l10n.getString('restaurant-payment-currency-usd') },
                        { value: 'SGD', label: l10n.getString('restaurant-payment-currency-sgd') },
                        { value: 'EUR', label: l10n.getString('restaurant-payment-currency-eur') },
                      ]}
                    />
                  </div>
                </div>

                <div className="resto-compact-row">
                  <span className="resto-compact-label">{l10n.getString('restaurant-payment-connection')}</span>
                  <div className="resto-compact-control">
                    <button
                      type="button"
                      className="resto-compact-btn"
                      onClick={() => {
                        const isConfigured = Boolean(stripePublishableKey && stripeSecretKey);
                        addToast({
                          message: isConfigured
                            ? l10n.getString('restaurant-payment-stripe-keys-valid', { mode: stripeMode.toUpperCase() })
                            : l10n.getString('restaurant-payment-stripe-keys-missing'),
                          type: isConfigured ? 'success' : 'warning',
                        });
                      }}
                      data-testid="stripe-verify-keys-btn"
                    >
                      {l10n.getString('restaurant-payment-verify-keys')}
                    </button>
                  </div>
                </div>
              </div>
            </PaymentMethodCard>

    </>
  );
}

interface OtherRailsCardsProps {
  l10n: ReturnType<typeof useLocalization>['l10n'];
  otherRails: DraftRail[];
  drafts: DraftRail[];
  handleToggleRail: (index: number, checked: boolean) => void;
  handleRemoveRail: (index: number) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function OtherRailsCards({ l10n, otherRails, drafts, handleToggleRail, handleRemoveRail }: OtherRailsCardsProps) {
  return (
    <>
            {/* ── Other Configured Rails (e.g. open_bill, credit, or custom rails like gopay) ── */}
            {otherRails.map((rail) => {
              const railIndex = drafts.indexOf(rail);
              const isCore = isCoreRail(rail.rail_code);
              return (
                <PaymentMethodCard
                  key={rail.rail_code}
                  id={rail.rail_code}
                  code={rail.rail_code}
                  title={rail.label}
                  description={l10n.getString('restaurant-payment-configured-desc', { name: rail.label })}
                  badge={isCore ? l10n.getString('restaurant-payment-badge-core') : l10n.getString('restaurant-payment-badge-custom')}
                  badgeVariant={isCore ? 'default' : 'warning'}
                  icon={<GenericRailIcon />}
                  enabled={rail.is_enabled}
                  onToggle={(enabled) => handleToggleRail(railIndex, enabled)}
                  isCore={isCore}
                  onRemove={!isCore ? () => handleRemoveRail(railIndex) : undefined}
                  removeAriaLabel={`Remove ${rail.label}`}
                >
                  <p className="settings-hint">
                    {l10n.getString('restaurant-payment-custom-rail-hint')}
                  </p>
                </PaymentMethodCard>
              );
            })}

    </>
  );
}

interface AddCustomRailCardProps {
  l10n: ReturnType<typeof useLocalization>['l10n'];
  newRailCode: string;
  setNewRailCode: (code: string) => void;
  newRailLabel: string;
  setNewRailLabel: (label: string) => void;
  handleAddCustomRail: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function AddCustomRailCard({ l10n, newRailCode, setNewRailCode, newRailLabel, setNewRailLabel, handleAddCustomRail }: AddCustomRailCardProps) {
  return (
    <>
            {/* ── Add Custom Payment Method ── */}
            <div className="resto-payment-card-wrapper" data-testid="add-custom-rail-card">
              <div className="resto-payment-card resto-payment-card--expanded">
                <div className="restaurant-settings-card-header resto-payment-card-header">
                  <div className="resto-payment-card-title-group">
                    <span className="restaurant-settings-header-icon" aria-hidden="true">
                      <GenericRailIcon />
                    </span>
                    <span className="resto-payment-card-title">
                      <Localized id="settings-localpay-add">Add Custom Payment Method</Localized>
                    </span>
                  </div>
                </div>
                <div className="resto-payment-card-body">
                  <div className="resto-compact-form">
                    <div className="resto-compact-row">
                      <label htmlFor="new-rail-code" className="resto-compact-label">
                        <Localized id="settings-localpay-code-label">Method Code</Localized>
                      </label>
                      <div className="resto-compact-control">
                        <input
                          id="new-rail-code"
                          type="text"
                          className="settings-input"
                          value={newRailCode}
                          onChange={(e) => setNewRailCode(e.target.value)}
                          placeholder={l10n.getString('restaurant-payment-custom-code-example')}
                          data-testid="new-rail-code-input"
                        />
                      </div>
                    </div>
                    <div className="resto-compact-row">
                      <label htmlFor="new-rail-label" className="resto-compact-label">
                        <Localized id="settings-localpay-label-label">Display Name</Localized>
                      </label>
                      <div className="resto-compact-control">
                        <input
                          id="new-rail-label"
                          type="text"
                          className="settings-input"
                          value={newRailLabel}
                          onChange={(e) => setNewRailLabel(e.target.value)}
                          placeholder={l10n.getString('restaurant-payment-custom-label-example')}
                          data-testid="new-rail-label-input"
                        />
                      </div>
                    </div>
                    <div className="resto-compact-row">
                      <span className="resto-compact-label" />
                      <div className="resto-compact-control">
                        <button
                          type="button"
                          className="btn btn--primary btn--md"
                          onClick={() => handleAddCustomRail()}
                          disabled={!newRailCode.trim()}
                          data-testid="add-custom-rail-btn"
                        >
                          <Localized id="settings-localpay-add">Add Method</Localized>
                        </button>
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            </div>
    </>
  );
}

export interface RestaurantPaymentsScreenProps {
  terminalId?: string;
  onSaved?: () => void;
  onBack?: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function RestaurantPaymentsScreen({
  terminalId: propTerminalId,
  onSaved,
  onBack,
}: RestaurantPaymentsScreenProps) {
  const { sessionToken, terminalId: contextTerminalId, resolvedStoreId } = useWorkspace();
  const effectiveTerminalId = propTerminalId || contextTerminalId || '';
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const hw = useTerminalHardware(effectiveTerminalId);

  const [locationId, setLocationId] = useState<string | null>(null);
  const [drafts, setDrafts] = useState<DraftRail[]>(() => {
    const base = mergeCoreRails([]);
    const extras: DraftRail[] = [
      { rail_code: 'midtrans', label: 'Midtrans Gateway', is_enabled: false, parameters: '{}' },
      { rail_code: 'stripe', label: 'Stripe Processing', is_enabled: false, parameters: '{}' },
    ];
    return [...base, ...extras.filter((ex) => !base.some((b) => b.rail_code === ex.rail_code))];
  });
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [showUnsavedDialog, setShowUnsavedDialog] = useState(false);
  const [edcTerminals, setEdcTerminals] = useState<EdcTerminalDto[]>([]);
  const [defaultEdcTerminalId, setDefaultEdcTerminalId] = useState('');
  const [testingEdc, setTestingEdc] = useState(false);

  // Fallback states for core toggles
  const [cashLocalEnabled, setCashLocalEnabled] = useState(true);
  const [qrisLocalEnabled, setQrisLocalEnabled] = useState(true);
  const [cardLocalEnabled, setCardLocalEnabled] = useState(false);

  // ── UI States for Expanded Payment Cards ──────────────────────────
  // Cash
  const [cashDrawerAutoKick, setCashDrawerAutoKick] = useState(true);
  const [cashCustomLabel, setCashCustomLabel] = useState('Cash');
  const [activeCashPresets, setActiveCashPresets] = useState<string[]>([
    'exact',
    '1000',
    '2000',
    '5000',
    '10000',
    '20000',
    '50000',
    '100000',
  ]);

  // QRIS
  const [qrisMode, setQrisMode] = useState<'static' | 'dynamic'>('static');
  // Both of these start EMPTY, not with an example value. They used to be seeded
  // with 'ID1020030040050' and '0.7', so a store that had never configured either
  // one was shown a merchant NMID it does not own and a fee rate it never agreed
  // to — while the stored bag (see the hydration effect) still held neither key.
  // The examples belong in the placeholders, which the FTL already carries.
  const [qrisNmid, setQrisNmid] = useState('');
  const [qrisSurcharge, setQrisSurcharge] = useState('');
  // The MDR rate is recorded for the merchant's records: nothing in this build
  // applies it to a charge (see mdrPercent.ts). What this control must not do is
  // store text the QRIS fee engine would refuse, so an unreadable rate is shown as
  // invalid and kept OUT of the parameters bag until it can be read.
  const mdrInvalid = qrisSurcharge.trim() !== '' && parseMdrPercent(qrisSurcharge) === null;

  // EDC — terminal selection handled by edcDefaultTerminalId
  // Midtrans Gateway
  const [midtransLocalEnabled, setMidtransLocalEnabled] = useState(false);
  const [midtransEnv, setMidtransEnv] = useState<'sandbox' | 'production'>('sandbox');
  const [midtransMerchantId, setMidtransMerchantId] = useState('');
  const [midtransClientKey, setMidtransClientKey] = useState('');
  const [midtransServerKey, setMidtransServerKey] = useState('');
  const [midtransChannels, setMidtransChannels] = useState<Record<string, boolean>>({
    gopay: true,
    shopeepay: true,
    bca_va: true,
    mandiri_va: false,
    bni_va: false,
    bri_va: false,
  });

  // Stripe Processing
  const [stripeLocalEnabled, setStripeLocalEnabled] = useState(false);
  const [stripeMode, setStripeMode] = useState<'test' | 'live'>('test');
  const [stripePublishableKey, setStripePublishableKey] = useState('');
  const [stripeSecretKey, setStripeSecretKey] = useState('');
  const [stripeReader, setStripeReader] = useState('wisepos_e');
  const [stripeCurrency, setStripeCurrency] = useState('IDR');

  // Custom Payment Rail Creation
  const [newRailCode, setNewRailCode] = useState('');
  const [newRailLabel, setNewRailLabel] = useState('');

  // Dirty state tracking
  const originalsRef = useRef<{
    drafts: DraftRail[];
    defaultEdcTerminalId: string;
  }>({ drafts: [], defaultEdcTerminalId: '' });
  const [dirtyVersion, setDirtyVersion] = useState(0);
  // F40: the load effect seeds the dirty BASELINE from the drafts the screen is
  // showing, but it must not DEPEND on them — listing `drafts` would re-run the
  // whole load on every keystroke and toggle. These refs carry the current values
  // into that effect without making it reactive to them.
  const draftsRef = useRef<DraftRail[]>([]);
  const loadedDraftsRef = useRef<DraftRail[] | null>(null);
  // The list the load actually received, published from the success path so the
  // `finally` can seed the baseline from it. `draftsRef` above is mirrored during
  // RENDER, so on the first load it still holds the `useState` initializer — the
  // default rails, not the server's — and seeding that made an untouched screen read
  // dirty. `null` means "no successful load yet".
  const defaultEdcTerminalIdRef = useRef('');
  const hwInitializedRef = useRef(false);

  /**
   * F4: a gateway read failed, so the Midtrans/Stripe fields show EMPTY rather than
   * the stored config. The drafts baseline is seeded on the success path by the
   * `originalsRef.current.drafts = fullDrafts.map(…)` assignment, and for every other
   * outcome in the `finally` by the `draftsRef.current.map(…)` one — both BEFORE the
   * `getPaymentGatewayConfigScoped` reads can be reached. So without this flag the screen
   * looks clean and saving writes the blanks over real credentials.
   *
   * ⚠️ Anchored on those four expressions, not on line numbers. The numbers this note
   * carried were of two different kinds and both failed: one pointed at the seeding
   * STATEMENT, the others at the rationale SENTENCES around the other two sites, so even
   * when the numbers were current they encoded the claim instead of showing where it
   * executes. The retired citation named `listEdcTerminalsScoped`, an unrelated call in
   * the same `Promise.all`, and never seeded anything.
   *
   * Gating Save on a flag is only safe with a way to CLEAR it — round 8 of the F4
   * campaign shipped four Save-gates and no recovery path, disabling Save for the
   * rest of the session. `reloadNonce` and the banner below are that path, in the
   * same change.
   */
  const [loadFailed, setLoadFailed] = useState(false);
  // Retry trigger. Without it `loadFailed` is a ONE-WAY LATCH and Save never returns.
  const [reloadNonce, setReloadNonce] = useState(0);

  // Sync initial EDC terminal preference from hardware profile
  useEffect(() => {
    if (hwInitializedRef.current || !hw.profile) return;
    const currentEdc = hw.profile.localPrefs?.defaultEdcTerminalId ?? '';
    setDefaultEdcTerminalId(currentEdc);
    originalsRef.current.defaultEdcTerminalId = currentEdc;
    hwInitializedRef.current = true;
    setDirtyVersion((v) => v + 1);
  }, [hw.profile]);

  // Load location, payment rails, and EDC terminals
  // F40: publish the current values to the refs the load effect reads. Assigned
  // during render (the same idiom `useTerminalHardware` uses) so the finally block
  // never sees a stale drafts list.
  draftsRef.current = drafts;
  defaultEdcTerminalIdRef.current = defaultEdcTerminalId;

  useEffect(() => {
    let cancelled = false;
  const hydrationSetters: PaymentHydrationSetters = {
    setCashLocalEnabled,
    setCashCustomLabel,
    setCashDrawerAutoKick,
    setActiveCashPresets,
    setQrisLocalEnabled,
    setQrisMode,
    setQrisNmid,
    setQrisSurcharge,
    setCardLocalEnabled,
    setMidtransLocalEnabled,
    setMidtransEnv,
    setMidtransMerchantId,
    setMidtransClientKey,
    setMidtransServerKey,
    setMidtransChannels,
    setStripeLocalEnabled,
    setStripeMode,
    setStripePublishableKey,
    setStripeSecretKey,
    setStripeReader,
    setStripeCurrency,
  };


    const loadAll = async () => {
      if (!sessionToken) return;
      setLoading(true);
      // Retry clears the latch before re-reading, so a recovered gateway returns
      // Save to the operator instead of stranding it for the session.
      if (reloadNonce > 0) setLoadFailed(false);
      try {
        const [primary, edcList] = await Promise.all([
          getPrimaryLocationScoped(sessionToken),
          // Same doctrine as the gateway reads in hydrateGatewayConfigs (:432-439): a swallowed EDC
          // read left the card showing an empty terminal list with no banner, a
          // green "All changes saved" header and an ENABLED Save — so saving
          // wrote a default/no EDC binding over the real one. Flag it instead.
          listEdcTerminalsScoped(sessionToken).catch(() => {
            setLoadFailed(true);
            return [] as EdcTerminalDto[];
          }),
        ]);

        if (cancelled) return;

        if (edcList) {
          setEdcTerminals(edcList.filter((t) => t.isActive));
        }

        const targetLocationId = primary?.id || resolvedStoreId || null;
        if (targetLocationId) {
          setLocationId(targetLocationId);
          const rawRails = await getLocalPaymentMethodsScoped(sessionToken, targetLocationId);
          if (cancelled) return;

          const mergedDrafts = mergeCoreRails(rawRails);
          const fullDrafts = [...mergedDrafts];
          const extras: DraftRail[] = [
            { rail_code: 'midtrans', label: 'Midtrans Gateway', is_enabled: false, parameters: '{}' },
            { rail_code: 'stripe', label: 'Stripe Processing', is_enabled: false, parameters: '{}' },
          ];
          for (const ex of extras) {
            if (!fullDrafts.some((d) => d.rail_code.toLowerCase() === ex.rail_code)) {
              fullDrafts.push(ex);
            }
          }

          setDrafts(fullDrafts);
          loadedDraftsRef.current = fullDrafts;
          originalsRef.current.drafts = fullDrafts.map((d) => ({ ...d }));

          hydrateCashRail(fullDrafts, hydrationSetters);
          hydrateQrisAndCardRails(fullDrafts, hydrationSetters);
          hydrateMidtransRail(fullDrafts, hydrationSetters);
          hydrateStripeRail(fullDrafts, hydrationSetters);

          await hydrateGatewayConfigs(sessionToken, hydrationSetters, setLoadFailed);
        }
      } catch {
        // The whole load failed, so the drafts are defaults too — same F4 exposure.
        setLoadFailed(true);
        addToast({
          message: requiredLocalized(l10n, 'settings-localpay-error-load'),
          type: 'error',
        });
      } finally {
        // F40: the baseline MUST be seeded before `loading` clears.
        //
        // `originalsRef` starts as `{ drafts: [] }` and is filled only inside the
        // `if (targetLocationId)` gate (it read `if (primary)` when this note was
        // written), by the `originalsRef.current.drafts = fullDrafts.map(…)` assignment.
        // When no location resolves, or the `getLocalPaymentMethodsScoped` read throws,
        // the screen still RENDERS rails, because `drafts` comes from the `useState`
        // initializer, but the baseline stays empty. The `dirty` memo then returns false on
        // ⚠️ Anchored by identifier rather than by line: these figures were carried in
        // several places at once (the seeding one three times), so a shift at that line
        // needed three simultaneous edits — and a half-fix is exactly what this file had
        // already recorded once.
        // `length === 0` FOR EVER, so Save is permanently disabled and an
        // operator's rail toggle cannot be persisted at all. That is the state the
        // tablet is in, with an empty `local_payment_methods` table.
        //
        // Seeding from the CURRENT drafts makes the screen start clean and every
        // subsequent edit correctly dirty, which is the behaviour the loaded path
        // already has. It is deliberately `drafts` and not a fresh literal: the
        // rendered values and the baseline must be the same list.
        seedPaymentsDirtyBaseline({
          cancelled,
          originalsRef,
          loadedDraftsRef,
          draftsRef,
          defaultEdcTerminalIdRef,
          setDirtyVersion,
          setLoading,
        });
      }
    };

    void loadAll();
    return () => {
      cancelled = true;
    };
  }, [sessionToken, resolvedStoreId, l10n, addToast, reloadNonce]);

  const dirty = useMemo(() => {
    void dirtyVersion;
    if (loading || !originalsRef.current.drafts || originalsRef.current.drafts.length === 0) {
      return false;
    }
    return computeRailsDirty(
      originalsRef.current.drafts,
      drafts,
      originalsRef.current.defaultEdcTerminalId,
      defaultEdcTerminalId,
    );
  }, [loading, drafts, defaultEdcTerminalId, dirtyVersion]);

  // ── Helper to update rail parameters safely ───────────────────────
  const updateRailParams = useCallback((code: string, newParams: Record<string, unknown>) => {
    const lower = code.toLowerCase();
    setDrafts((prev) => {
      const idx = prev.findIndex((d) => d.rail_code.toLowerCase() === lower);
      if (idx >= 0) {
        return prev.map((d, i) => {
          if (i !== idx) return d;
          let parsed: Record<string, unknown>;
          try {
            parsed = JSON.parse(d.parameters);
          } catch {
            parsed = {};
          }
          const merged = { ...parsed, ...newParams };
          return { ...d, parameters: JSON.stringify(merged) };
        });
      }
      const labelMap: Record<string, string> = {
        cash: 'Cash',
        qris: 'QRIS',
        card: 'Card / EDC Terminal',
        midtrans: 'Midtrans Gateway',
        stripe: 'Stripe Processing',
      };
      return [
        ...prev,
        {
          rail_code: lower,
          label: labelMap[lower] || code,
          is_enabled: false,
          parameters: JSON.stringify(newParams),
        },
      ];
    });
  }, []);

  const updateRailLabel = useCallback((code: string, label: string) => {
    const lower = code.toLowerCase();
    setDrafts((prev) => {
      const idx = prev.findIndex((d) => d.rail_code.toLowerCase() === lower);
      if (idx >= 0) {
        return prev.map((d, i) => (i === idx ? { ...d, label } : d));
      }
      return [
        ...prev,
        {
          rail_code: lower,
          label,
          is_enabled: false,
          parameters: '{}',
        },
      ];
    });
  }, []);

  const handleToggleRail = (index: number, checked: boolean) => {
    setDrafts((prev) => {
      const copy = [...prev];
      const current = copy[index];
      if (!current) return prev;
      copy[index] = { ...current, is_enabled: checked };
      return copy;
    });
  };

  const handleToggleCode = (code: string, checked: boolean) => {
    const lower = code.toLowerCase();
    if (lower === 'cash') setCashLocalEnabled(checked);
    if (lower === 'qris') setQrisLocalEnabled(checked);
    if (lower === 'card') setCardLocalEnabled(checked);
    if (lower === 'midtrans') setMidtransLocalEnabled(checked);
    if (lower === 'stripe') setStripeLocalEnabled(checked);

    setDrafts((prev) => {
      const idx = prev.findIndex((d) => d.rail_code.toLowerCase() === lower);
      if (idx >= 0) {
        const copy = [...prev];
        copy[idx] = { ...copy[idx]!, is_enabled: checked };
        return copy;
      }
      const labelMap: Record<string, string> = {
        cash: 'Cash',
        qris: 'QRIS',
        card: 'Card / EDC Terminal',
        midtrans: 'Midtrans Gateway',
        stripe: 'Stripe Processing',
      };
      return [
        ...prev,
        {
          rail_code: lower,
          label: labelMap[lower] || code,
          is_enabled: checked,
          parameters: '{}',
        },
      ];
    });
  };

  const handleStaticQrChange = (value: string) => {
    setDrafts((prev) =>
      prev.map((d) => {
        if (d.rail_code.toLowerCase() === 'qris') {
          return {
            ...d,
            parameters: writeStaticQrPayload(d.parameters, value),
          };
        }
        return d;
      }),
    );
  };

  const handleRemoveRail = (index: number) => {
    setDrafts((prev) => prev.filter((_, i) => i !== index));
  };

  const handleAddCustomRail = () => {
    const sanitized = sanitizeRailCode(newRailCode);
    if (!sanitized) {
      addToast({
        message: requiredLocalized(l10n, 'settings-localpay-code-required'),
        type: 'warning',
      });
      return;
    }
    const label = newRailLabel.trim() || sanitized.toUpperCase();
    if (drafts.some((d) => d.rail_code.toLowerCase() === sanitized)) {
      addToast({
        message: l10n.getString('restaurant-payment-duplicate-code'),
        type: 'warning',
      });
      return;
    }
    setDrafts((prev) => [
      ...prev,
      {
        rail_code: sanitized,
        label,
        is_enabled: true,
        parameters: '{}',
      },
    ]);
    setNewRailCode('');
    setNewRailLabel('');
  };

  // ── Test EDC Terminal ───────────────────────────────────────
  const handleTestEdc = useCallback(async () => {
    if (!sessionToken) {
      // Reports rather than dropping: the operator presses Test Terminal and
      // nothing happens, with no clue that the session is the reason. Both
      // outcomes below already toast.
      addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    setTestingEdc(true);
    try {
      const res = await edcTerminalStatusScoped(sessionToken, defaultEdcTerminalId || null);
      addToast({
        message: `${l10n.getString('settings-edc-test')}: ${res.status.toUpperCase()}`,
        type: res.status === 'ready' ? 'success' : 'error',
      });
    } catch {
      addToast({
        message: `${l10n.getString('settings-edc-test')}: ERROR`,
        type: 'error',
      });
    } finally {
      setTestingEdc(false);
    }
  }, [sessionToken, defaultEdcTerminalId, l10n, addToast]);

  // ── Save Handler ────────────────────────────────────────────
  const handleSave = useCallback(async () => {
    const effectiveLocationId = locationId || resolvedStoreId || null;
    if (!sessionToken || !effectiveLocationId) return;
    // An unreadable MDR rate is on screen, so saving now would persist every other
    // edit while silently dropping the rate the operator just typed. The button is
    // disabled in that state too; this guard is what makes the two agree.
    if (mdrInvalid) return;
    setSaving(true);
    try {
      const tasks: Promise<unknown>[] = [];

      // 1. Save workspace / location payment rails
      // Sanitize parameters so credentials are never stored in market rails
      // Sanitisation moved into `paymentRailsLogic.sanitizeRailParams` (round 183) so the rule that
      // keeps provider credentials OUT of `local_payment_methods` is tested. The split it defends:
      // this call writes the MARKET surface; `setPaymentGatewayConfigScoped` below writes the
      // credentials, encrypted at rest. An extracted function no component reaches is dead code,
      // so the call site had to change with it.
      const payload: LocalPaymentRailArgs[] = drafts.map((d) => ({
        rail_code: d.rail_code,
        label: d.label,
        is_enabled: d.is_enabled,
        parameters: sanitizeRailParams(d.rail_code, d.parameters),
      }));
      tasks.push(setLocalPaymentMethodsScoped(sessionToken, effectiveLocationId, payload));

      // 2. Save payment gateway credentials (encrypted at rest in payment_gateways)
      tasks.push(
        setPaymentGatewayConfigScoped(sessionToken, {
          gatewayName: 'midtrans',
          isActive: midtransLocalEnabled,
          configJson: JSON.stringify({
            merchantId: midtransMerchantId,
            clientKey: midtransClientKey,
            serverKey: midtransServerKey,
            env: midtransEnv,
          }),
        }),
      );

      tasks.push(
        setPaymentGatewayConfigScoped(sessionToken, {
          gatewayName: 'stripe',
          isActive: stripeLocalEnabled,
          configJson: JSON.stringify({
            publishableKey: stripePublishableKey,
            secretKey: stripeSecretKey,
            mode: stripeMode,
          }),
        }),
      );

      // 3. Save hardware EDC default terminal preference
      if (effectiveTerminalId && hw.profile) {
        hw.updateLocalPrefs({ defaultEdcTerminalId: defaultEdcTerminalId || undefined });
        tasks.push(hw.save());
      }

      await Promise.all(tasks);

      originalsRef.current = {
        drafts: drafts.map((d) => ({ ...d })),
        defaultEdcTerminalId,
      };
      setDirtyVersion((v) => v + 1);

      addToast({
        message: l10n.getString('restaurant-save-success'),
        type: 'success',
      });

      onSaved?.();
    } catch {
      addToast({
        message: l10n.getString('settings-save-error'),
        type: 'error',
      });
    } finally {
      setSaving(false);
    }
  }, [
    sessionToken,
    locationId,
    resolvedStoreId,
    drafts,
    mdrInvalid,
    effectiveTerminalId,
    hw,
    defaultEdcTerminalId,
    midtransLocalEnabled,
    midtransMerchantId,
    midtransClientKey,
    midtransServerKey,
    midtransEnv,
    stripeLocalEnabled,
    stripePublishableKey,
    stripeSecretKey,
    stripeMode,
    onSaved,
    addToast,
    l10n,
  ]);

  // ── Back Navigation Guard with Unsaved Dialog ───────────────
  const handleRequestBack = useCallback(() => {
    if (dirty) {
      setShowUnsavedDialog(true);
    } else {
      onBack?.();
    }
  }, [dirty, onBack]);

  useEffect(() => {
    if (!onBack) return;
    const handler = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      // An Element, not a cast: a keydown dispatched on `document` (or any non-Element
      // target) has no closest(), and the unguarded call threw inside the listener.
      const target = e.target;
      if (target instanceof Element && target.closest('[role="dialog"]')) return;
      e.preventDefault();
      e.stopPropagation();
      handleRequestBack();
    };
    document.addEventListener('keydown', handler);
    return () => document.removeEventListener('keydown', handler);
  }, [onBack, handleRequestBack]);

  // Find drafts for the 5 targeted payment methods
  const cashDraft = drafts.find((d) => d.rail_code.toLowerCase() === 'cash');
  const cardDraft = drafts.find((d) => d.rail_code.toLowerCase() === 'card');
  const qrisDraft = drafts.find((d) => d.rail_code.toLowerCase() === 'qris');
  const midtransDraft = drafts.find((d) => d.rail_code.toLowerCase() === 'midtrans');
  const stripeDraft = drafts.find((d) => d.rail_code.toLowerCase() === 'stripe');

  const staticQrValue = qrisDraft ? readStaticQrPayload(qrisDraft.parameters) ?? '' : '';

  // Non-specialized payment methods (e.g. custom methods like gopay, excluding internal open_bill/credit)
  // Codes with a DEDICATED card above (or a gateway card), so they must not also
  // appear in the Other-Rails list.
  //
  // ⚠️ `open_bill` and `credit` are deliberately ABSENT from both lists, and that is
  // the fix rather than a simplification. `CORE_RAIL_CODES`
  // (`paymentRailsLogic.ts:11`) names five non-removable rails — cash, card, qris,
  // open_bill, credit — but this screen rendered dedicated cards for only three of
  // them, and the `internalHiddenCodes` list below excluded the other two from the
  // Other-Rails list as well. So both rendered NOWHERE: no card, no row, no hint they
  // existed. The operator could not see or switch either one.
  //
  // That is worse than a toggle that does nothing (F16): a dead toggle is at least
  // visible. And it stopped being cosmetic in round 52, when the charge modal began
  // HONOURING the open_bill flag (`coreRailWithheld`) — so the tender appears at
  // checkout with no way to switch it off from the screen that owns it.
  //
  // Two codes have dedicated cards (cash/qris) or gateway cards (midtrans/stripe);
  // everything else belongs in the Other-Rails list, which is already core-aware — it
  // badges a core rail "Core Method" and withholds the remove button via `isCoreRail`.
  const specializedCodes = ['cash', 'card', 'qris', 'midtrans', 'stripe'];
  const otherRails = drafts.filter(
    (d) => !specializedCodes.includes(d.rail_code.toLowerCase()),
  );

  return (
    <div className="restaurant-settings-screen">
      <PaymentsHeader
        loading={loading}
        l10n={l10n}
        onBack={onBack}
        handleRequestBack={handleRequestBack}
        dirty={dirty}
        loadFailed={loadFailed}
        saving={saving}
        mdrInvalid={mdrInvalid}
        handleSave={handleSave}
      />
      <PaymentsLoadFailedBanner
        loadFailed={loadFailed}
        setReloadNonce={setReloadNonce}
      />
      <div className="restaurant-settings-main">
        {loading ? (
          <p className="restaurant-settings-loading">
            <Localized id="settings-section-loading">Loading…</Localized>
          </p>
        ) : (
          <div className="resto-payment-cards-list">

            <CashPaymentCard
              l10n={l10n}
              cashDraft={cashDraft}
              cashLocalEnabled={cashLocalEnabled}
              handleToggleCode={handleToggleCode}
              cashCustomLabel={cashCustomLabel}
              setCashCustomLabel={setCashCustomLabel}
              updateRailLabel={updateRailLabel}
              cashDrawerAutoKick={cashDrawerAutoKick}
              setCashDrawerAutoKick={setCashDrawerAutoKick}
              updateRailParams={updateRailParams}
              activeCashPresets={activeCashPresets}
              setActiveCashPresets={setActiveCashPresets}
            />
            <QrisPaymentCard
              l10n={l10n}
              mdrInvalid={mdrInvalid}
              handleToggleCode={handleToggleCode}
              updateRailParams={updateRailParams}
              qrisDraft={qrisDraft}
              qrisLocalEnabled={qrisLocalEnabled}
              qrisMode={qrisMode}
              setQrisMode={setQrisMode}
              qrisNmid={qrisNmid}
              setQrisNmid={setQrisNmid}
              qrisSurcharge={qrisSurcharge}
              setQrisSurcharge={setQrisSurcharge}
              staticQrValue={staticQrValue}
              handleStaticQrChange={handleStaticQrChange}
            />
            <EdcPaymentCard
              l10n={l10n}
              handleToggleCode={handleToggleCode}
              updateRailParams={updateRailParams}
              cardDraft={cardDraft}
              cardLocalEnabled={cardLocalEnabled}
              edcTerminals={edcTerminals}
              defaultEdcTerminalId={defaultEdcTerminalId}
              setDefaultEdcTerminalId={setDefaultEdcTerminalId}
              testingEdc={testingEdc}
              handleTestEdc={handleTestEdc}
            />
            <MidtransPaymentCard
              addToast={addToast}
              l10n={l10n}
              handleToggleCode={handleToggleCode}
              updateRailParams={updateRailParams}
              midtransDraft={midtransDraft}
              midtransLocalEnabled={midtransLocalEnabled}
              midtransEnv={midtransEnv}
              setMidtransEnv={setMidtransEnv}
              midtransMerchantId={midtransMerchantId}
              setMidtransMerchantId={setMidtransMerchantId}
              midtransClientKey={midtransClientKey}
              setMidtransClientKey={setMidtransClientKey}
              midtransServerKey={midtransServerKey}
              setMidtransServerKey={setMidtransServerKey}
              midtransChannels={midtransChannels}
              setMidtransChannels={setMidtransChannels}
            />
            <StripePaymentCard
              addToast={addToast}
              l10n={l10n}
              handleToggleCode={handleToggleCode}
              updateRailParams={updateRailParams}
              stripeDraft={stripeDraft}
              stripeLocalEnabled={stripeLocalEnabled}
              stripeMode={stripeMode}
              setStripeMode={setStripeMode}
              stripePublishableKey={stripePublishableKey}
              setStripePublishableKey={setStripePublishableKey}
              stripeSecretKey={stripeSecretKey}
              setStripeSecretKey={setStripeSecretKey}
              stripeReader={stripeReader}
              setStripeReader={setStripeReader}
              stripeCurrency={stripeCurrency}
              setStripeCurrency={setStripeCurrency}
            />
            <OtherRailsCards
              l10n={l10n}
              otherRails={otherRails}
              drafts={drafts}
              handleToggleRail={handleToggleRail}
              handleRemoveRail={handleRemoveRail}
            />
            <AddCustomRailCard
              l10n={l10n}
              newRailCode={newRailCode}
              setNewRailCode={setNewRailCode}
              newRailLabel={newRailLabel}
              setNewRailLabel={setNewRailLabel}
              handleAddCustomRail={handleAddCustomRail}
            />
          </div>
        )}
      </div>

      {/* Unsaved Changes Confirmation Dialog */}
      <UnsavedChangesDialog
        open={showUnsavedDialog}
        onCancel={() => setShowUnsavedDialog(false)}
        onDiscard={() => {
          setShowUnsavedDialog(false);
          onBack?.();
        }}
        onSave={async () => {
          await handleSave();
          setShowUnsavedDialog(false);
        }}
        saving={saving}
      />
    </div>
  );
}

export default RestaurantPaymentsScreen;