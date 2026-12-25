import { Suspense, lazy, useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { t, type Labels } from '../i18n/labels';
import type { PricingTier } from '../content/pricing';
import { isPaddleConfigured, isPlaceholderPriceId } from '../lib/checkout-config';
import { type Region, getRegion, getExplicitRegion, setRegion } from '../lib/region';
import { licenseApiUrl } from '../lib/runtime-config';
import { useRuntimeConfigArrival } from '../lib/use-runtime-config';
import { clearSession, getSessionToken } from '../lib/session';
import { authFetch, localizedNetworkError, localizedServerError, AUTH_FLOW_LABELS } from '../lib/auth-flow';
import AccountProfile from './account/AccountProfile';
import type { Device } from './account/AccountDevices';
import type { PasswordMsg } from './account/AccountPassword';
import type { SignInMethod } from './account/AccountSignInMethods';
import { PASSWORD_FIELD_LABELS, PASSWORD_STRENGTH_LABELS } from '../lib/password-labels';

// Below-fold sections split into the account-deferred chunk (manualChunks
// in astro.config.mjs forces the grouping; without it Rollup's shared-chunk
// heuristic kept this code in the initial closure — measured 2026-12-25).
// Loaded when scrolled near; environments without IntersectionObserver
// (tests, very old browsers) load immediately.
const AccountDevices = lazy(() => import('./account/AccountDevices'));
const AccountBilling = lazy(() => import('./account/AccountBilling'));
const AccountPassword = lazy(() => import('./account/AccountPassword'));
const AccountSignInMethods = lazy(() => import('./account/AccountSignInMethods'));
const AccountRegion = lazy(() => import('./account/AccountRegion'));
const AccountLicense = lazy(() => import('./account/AccountLicense'));
const AccountQuickActions = lazy(() => import('./account/AccountQuickActions'));
const AccountSubscription = lazy(() => import('./account/AccountSubscription'));

// Reserve approximates the section's rendered height (measured
// 2026-12-25 at 1280px: license 208, quick 196, devices 204,
// sign-in 166, billing 252, password 384, region 160, subscription
// 247 with the pause button). The old flat min-h-24 placeholder
// expanded 100-280px per section during scroll — account CLS 0.107
// at 1280px; a stale 192 subscription reserve after the pause
// button landed reintroduced 0.0192 via the footer.
function DeferredSection({ children, reserve = 'min-h-24' }: { children: ReactNode; reserve?: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(
    () => typeof IntersectionObserver === 'undefined',
  );
  useEffect(() => {
    if (visible || !ref.current) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisible(true);
          io.disconnect();
        }
      },
      { rootMargin: '400px' },
    );
    io.observe(ref.current);
    return () => io.disconnect();
  }, [visible]);
  return (
    <div ref={ref} className={reserve}>
      {visible ? <Suspense fallback={null}>{children}</Suspense> : null}
    </div>
  );
}

/**
 * Account dashboard (website-plan.md §8/§11). Reads the session token from
 * sessionStorage (set by AuthForm) and fetches /api/v1/web/me from the
 * license server. Shows the license + subscription state; when there is no
 * active subscription yet it renders the subscribe buttons, which open the
 * Paddle checkout prefilled with the account email (register-first flow —
 * the account must exist before payment). Graceful in every failure mode:
 * no token, API unset, server error.
 *
 * The render is composed from the presentational sections in ./account/*
 * (profile, license, quick actions, devices, billing, password, region,
 * subscription). This file owns the state + data flow; the sections are
 * deliberately stateless so they stay easy to test in isolation.
 *
 * ## Register-first custom_data contract (ADR #23 Deviation 2)
 *
 * Both the subscribe section and the bundle upgrade card open the Paddle
 * checkout via `openPaddleCheckout(priceId, email, onClosed, bundle?)`.
 * The checkout embeds `custom_data` so the webhook can attach the
 * subscription to the correct tenant:
 *
 * - `custom_data.email` — the buyer's account email. **Required.** The
 *   webhook upserts the tenant by this value (`resolvePaddleEmail`).
 * - `custom_data.bundle` — optional C3.2 vertical bundle id
 *   (e.g. `"restaurant_starter"`). Cross-checked against the price map;
 *   never trusted alone.
 * - `custom_data.phone` — may ride along when Paddle collects it;
 *   backfilled onto the tenant when non-empty.
 *
 * The signup vertical is **not** carried — trial segmentation is a
 * desktop-activation concern, not a billing one.
 */

// Re-export the pure helpers so the property tests (and any consumer that
// imports them from AccountView) keep working after the split.
import { statusLabel, statusPillClass, fmtDate, daysUntil, renewsLabel, subscriptionHasAccess } from './account/accountShared';
export { statusLabel, statusPillClass, fmtDate, daysUntil, renewsLabel };

interface MeResponse {
  tenant?: {
    email: string;
    emailVerified: boolean;
    status: string;
  };
  license?: {
    key: string;
    tierKey: string;
    status: string;
    expiresAt?: string;
  };
  subscription?: {
    tierKey: string;
    status: string;
    startsAt?: string;
    expiresAt?: string;
    graceUntil?: string;
    /** Pause window (RFC3339) while paused, null/absent otherwise. */
    pausedAt?: string;
    pausedUntil?: string;
    /** Vertical-bundle id (C3.2) this subscription was purchased with. */
    bundleId?: string;
  };
}


/**
 * Boundary validation for the account API payloads. These bodies used to be
 * cast straight to their interfaces, so a server-side shape change rendered
 * `undefined` fields or threw inside a section. The parsers keep only the
 * fields the dashboard reads, with the types it reads them as: a malformed
 * section is dropped (the section simply does not render), malformed rows
 * are filtered, and a non-object /me body is an error, not a dashboard.
 * Unknown extra fields are ignored, so additive server changes stay safe.
 */
function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function stringField(record: Record<string, unknown>, key: string): string | undefined {
  const value = record[key];
  return typeof value === 'string' && value ? value : undefined;
}

function parseMeResponse(body: unknown): MeResponse {
  if (!isRecord(body)) throw new Error('me failed');
  const me: MeResponse = {};
  if (isRecord(body.tenant)) {
    const email = stringField(body.tenant, 'email');
    const status = stringField(body.tenant, 'status');
    if (email && status) {
      me.tenant = { email, emailVerified: body.tenant.emailVerified === true, status };
    }
  }
  if (isRecord(body.license)) {
    const key = stringField(body.license, 'key');
    const tierKey = stringField(body.license, 'tierKey');
    const status = stringField(body.license, 'status');
    if (key && tierKey && status) {
      me.license = { key, tierKey, status, expiresAt: stringField(body.license, 'expiresAt') };
    }
  }
  if (isRecord(body.subscription)) {
    const tierKey = stringField(body.subscription, 'tierKey');
    const status = stringField(body.subscription, 'status');
    if (tierKey && status) {
      me.subscription = {
        tierKey,
        status,
        startsAt: stringField(body.subscription, 'startsAt'),
        expiresAt: stringField(body.subscription, 'expiresAt'),
        graceUntil: stringField(body.subscription, 'graceUntil'),
        pausedAt: stringField(body.subscription, 'pausedAt') ?? stringField(body.subscription, 'paused_at'),
        pausedUntil: stringField(body.subscription, 'pausedUntil') ?? stringField(body.subscription, 'paused_until'),
        bundleId: stringField(body.subscription, 'bundleId'),
      };
    }
  }
  return me;
}

function parseDevices(body: unknown): Device[] {
  if (!isRecord(body) || !Array.isArray(body.devices)) return [];
  return body.devices.flatMap((row): Device[] => {
    if (!isRecord(row)) return [];
    const machineId = stringField(row, 'machine_id');
    if (!machineId) return [];
    return [{
      id: stringField(row, 'id'),
      machine_id: machineId,
      created: stringField(row, 'created'),
      revoked_at: typeof row.revoked_at === 'string' ? row.revoked_at : null,
      status: stringField(row, 'status'),
    }];
  });
}

function parseIdentities(body: unknown): SignInMethod[] {
  if (!isRecord(body) || !Array.isArray(body.identities)) return [];
  return body.identities.flatMap((row): SignInMethod[] => {
    if (!isRecord(row)) return [];
    const id = stringField(row, 'id');
    const provider = stringField(row, 'provider');
    if (!id || !provider) return [];
    return [{ id, provider, email: stringField(row, 'email'), lastLogin: stringField(row, 'lastLogin') }];
  });
}

/**
 * Strings this island reads — itself and every section in `./account/*`.
 * `account.astro` turns the list into the `labels` prop with `labelMap`, so the
 * browser gets these strings in the document instead of both locale dictionaries
 * in the JS bundle; `src/__tests__/island-label-coverage.test.ts` keeps the list
 * honest.
 */
export const ACCOUNT_LABELS = [
  'account.activationGuide',
  'account.billingInvoices',
  'account.billingInvoicesHint',
  'account.bundleUpgrade',
  'account.bundleUpgradeHint',
  'account.checkingSubscription',
  'account.checkoutUnavailable',
  'account.contactSupport',
  'account.copied',
  'account.copyKey',
  'account.deviceRevoked',
  'account.devices',
  'account.devicesHint',
  'account.downloadApp',
  'account.emailVerified',
  'account.error',
  'account.expires',
  'account.grace',
  'account.graceHint',
  'account.graceHintNoDate',
  'account.invoiceNote',
  'account.invoiceSubject',
  'account.license',
  'account.licenseKey',
  'account.methodUnlinked',
  'account.loading',
  'account.logout',
  'account.noLicenseKey',
  'account.noSubscription',
  'account.notConfigured',
  'account.notSignedIn',
  'account.notVerified',
  'account.pastDueHint',
  'account.pausedHint',
  'account.pausedUntilHint',
  'account.resumeNow',
  'account.resuming',
  'account.resumeConfirm',
  'account.resumeDone',
  'account.resumeConfirmYes',
  'account.resumeFailed',
  'account.resumeErrorNoSubscription',
  'account.resumeErrorRevoked',
  'account.resumeErrorExpired',
  'account.resumeErrorNotPaused',
  'account.pauseNow',
  'account.pausing',
  'account.pauseConfirm',
  'account.pauseDuration',
  'account.pauseDuration1',
  'account.pauseDuration2',
  'account.pauseDuration3',
  'account.pauseConfirmYes',
  'account.pauseDone',
  'account.pauseFailed',
  'account.pauseErrorInvalidMonths',
  'account.pauseErrorNoSubscription',
  'account.pauseErrorRevoked',
  'account.pauseErrorExpired',
  'account.pauseErrorNotActive',
  'account.pendingHint',
  'account.password',
  'account.passwordError',
  'account.passwordHelp',
  'account.passwordPlaceholder',
  'account.passwordSave',
  'account.passwordSaved',
  'account.passwordSame',
  'account.providerGoogle',
  'account.quickActions',
  'account.region',
  'account.regionHint',
  'account.regionSaved',
  'account.registerTerminal',
  'account.revokedHint',
  'account.renewHint',
  'account.renewLink',
  'account.renewsInDay',
  'account.renewsInDays',
  'account.revokeDevice',
  'account.revokeConfirm',
  'account.revokeError',
  'account.moreDevices',
  'account.lastLogin',
  'account.unlinkConfirm',
  'account.cancelAction',
  'account.signIn',
  'account.signInMethods',
  'account.signInMethodsAlwaysEmail',
  'account.signInMethodsEmpty',
  'account.signInMethodsHint',
  'account.starts',
  'account.status',
  'account.statusActivated',
  'account.statusActive',
  'account.statusCancelled',
  'account.statusExpired',
  'account.statusGracePeriod',
  'account.statusPastDue',
  'account.statusPaused',
  'account.statusPending',
  'account.statusSuspended',
  'account.statusRevoked',
  'account.statusUnknown',
  'account.statusUnused',
  'account.subscribe',
  'account.subscription',
  'account.subscriptionPending',
  'account.terminalCount',
  'account.terminalCountLive',
  'account.terminalCountLiveOne',
  'account.terminalSlots',
  'account.terminalUnlimited',
  'account.tier',
  'account.unknownStatusHint',
  'account.unbindHint',
  'account.unlink',
  'account.unlinkError',
  'account.unlinking',
  'account.verified',
  'account.viewReceipts',
  'checkout.error',
  'signup.regionGlobal',
  'signup.regionIndonesia',
  // The dashboard's password section renders these two directly.
  ...AUTH_FLOW_LABELS,
  ...PASSWORD_FIELD_LABELS,
  ...PASSWORD_STRENGTH_LABELS,
] as const;

/**
 * The slice of the pricing catalogue this island actually reads. The full
 * catalogue (both locales: descriptions, feature lists, CTAs, product ids)
 * used to ride the island chunk via `pricingFor` — several KB gzip for
 * fields the account page never renders. `account.astro` now slim-extracts
 * both catalogues at build time and passes them as a prop, the same
 * travel-with-the-document pattern as `labels`; the provider/locale money
 * merge below is unchanged.
 */
export interface AccountTierPrice {
  price: string;
  period: string;
  priceId?: string;
}
export interface AccountTier {
  tierKey: string;
  name: string;
  prices: { monthly: AccountTierPrice; yearly: AccountTierPrice };
  bundle?: {
    id: string;
    label: string;
    note: string;
    prices: { monthly: AccountTierPrice; yearly: AccountTierPrice };
  };
}
export interface AccountPricing {
  en: AccountTier[];
  id: AccountTier[];
}

function slimPrice(price: PricingTier['prices']['yearly']): AccountTierPrice {
  return { price: price.price, period: price.period, priceId: price.priceId };
}

/** Build-time extraction used by account.astro (and tests). */
export function slimAccountPricing(en: PricingTier[], id: PricingTier[]): AccountPricing {
  const slim = (tiers: PricingTier[]): AccountTier[] =>
    tiers.map((tier) => ({
      tierKey: tier.tierKey,
      name: tier.name,
      prices: { monthly: slimPrice(tier.prices.monthly), yearly: slimPrice(tier.prices.yearly) },
      bundle: tier.bundle
        ? {
            id: tier.bundle.id,
            label: tier.bundle.label,
            note: tier.bundle.note,
            prices: {
              monthly: slimPrice(tier.bundle.prices.monthly),
              yearly: slimPrice(tier.bundle.prices.yearly),
            },
          }
        : undefined,
    }));
  return { en: slim(en), id: slim(id) };
}

interface Props {
  locale: string;
  /** Strings this island reads; see `ACCOUNT_LABELS`. */
  labels: Labels;
  /** Slim pricing catalogues for both locales; see `AccountPricing`. */
  pricing: AccountPricing;
}

export default function AccountView({ locale, labels, pricing }: Props) {
  // Read API at component level so window.__OZ_CONFIG__ is available after hydration
  const API = licenseApiUrl();
  // ... and re-render if that read happened before the config script finished,
  // so a late URL still loads the dashboard instead of stranding the notice.
  useRuntimeConfigArrival();
  const [state, setState] = useState<'loading' | 'anon' | 'error' | 'ready'>('loading');
  const [me, setMe] = useState<MeResponse | null>(null);
  const [devices, setDevices] = useState<Device[] | null>(null);
  const [subscribing, setSubscribing] = useState<string | null>(null);
  const [subscribeError, setSubscribeError] = useState(false);
  // Post-checkout refresh: 'checking' polls /me after a completed purchase;
  // 'pending' means the webhook hasn't provisioned yet after the poll window.
  const [refreshState, setRefreshState] = useState<'idle' | 'checking' | 'pending'>('idle');
  const [resuming, setResuming] = useState(false);
  const [resumeError, setResumeError] = useState<string | null>(null);
  const [resumeDone, setResumeDone] = useState(false);
  const resumeInFlight = useRef(false);
  const [pausing, setPausing] = useState(false);
  const [pauseError, setPauseError] = useState<string | null>(null);
  const [pauseDone, setPauseDone] = useState(false);
  const pauseInFlight = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    return () => {
      mountedRef.current = false;
    };
  }, []);

  /**
   * Fetch /me once; returns the payload, or null when signed out (token cleared).
   *
   * `api` is threaded in rather than closed over. `API` comes from
   * `licenseApiUrl()`, which returns whatever is known at call time, and the
   * three callers do not all run under the same render: the mount effect and
   * `pollAfterCheckout` run in the render that produced them, while the revoke
   * and unlink handlers run later. Passing the URL makes each caller use the
   * value of the render it is actually running in, rather than one captured at
   * mount.
   */
  const fetchMe = useCallback(async (api: string | undefined): Promise<MeResponse | null> => {
    const token = await getSessionToken();
    if (!token || !api) return null;
    const res = await fetch(`${api}/api/v1/web/me`, {
      headers: { Authorization: `Bearer ${token}` },
    });
    if (res.status === 401) {
      // Expired/revoked session — clear the stored token AND the cached
      // email; caller shows anon.
      clearSession();
      return null;
    }
    if (!res.ok) throw new Error('me failed');
    return parseMeResponse(await res.json());
  }, []);

  /** Fetch the tenant's registered devices (best-effort; null on any error). */
  const fetchDevices = useCallback(async (api: string | undefined): Promise<Device[] | null> => {
    const token = await getSessionToken();
    if (!token || !api) return null;
    try {
      const res = await fetch(`${api}/api/v1/web/devices`, {
        headers: { Authorization: `Bearer ${token}` },
      });
      if (!res.ok) return null;
      return parseDevices(await res.json());
    } catch {
      return null;
    }
  }, []);

  /** Fetch the tenant's linked sign-in methods (best-effort; null on any error). */
  const fetchIdentities = useCallback(async (api: string | undefined): Promise<SignInMethod[] | null> => {
    const token = await getSessionToken();
    if (!token || !api) return null;
    try {
      const res = await fetch(`${api}/api/v1/web/identities`, {
        headers: { Authorization: `Bearer ${token}` },
      });
      if (!res.ok) return null;
      return parseIdentities(await res.json());
    } catch {
      return null;
    }
  }, []);

  // Password state: the optional login credential managed via set-password.
  const [pw, setPw] = useState('');
  const [pwConfirm, setPwConfirm] = useState('');
  const [pwMsg, setPwMsg] = useState<PasswordMsg>('idle');
  const [pwSaving, setPwSaving] = useState(false);
  const [pwError, setPwError] = useState<string | null>(null);
  const pwInFlight = useRef(false);
  // Region state
  const [region, setRegionState] = useState<Region>(() => getRegion());
  // Payment routing follows the saved region (ADR #39 D1) exactly like the
  // pricing-page CheckoutButton: Indonesia → Midtrans Snap, everything else
  // → Paddle. Falls back to the locale only when region is unset.
  const [useMidtrans, setUseMidtrans] = useState<boolean>(() => {
    const r = getExplicitRegion();
    return r === 'id' || (!r && locale === 'id');
  });
  useEffect(() => {
    const r = getExplicitRegion();
    setUseMidtrans(r === 'id' || (!r && locale === 'id'));
  }, [region, locale]);
  // Device revoke state: record id currently being revoked, plus the last
  // failure message (shown inline on the device row) and the machine id of the
  // last successful revoke, which is what the row's success line reports.
  const [revokingId, setRevokingId] = useState<string | null>(null);
  const [revokeError, setRevokeError] = useState<string | null>(null);
  const [revokedMachine, setRevokedMachine] = useState<string | null>(null);

  // Linked sign-in methods (ADR #54). null means "not loaded yet", which is why the
  // section renders nothing rather than an empty state while the fetch is in flight.
  const [identities, setIdentities] = useState<SignInMethod[] | null>(null);
  const [unlinkingId, setUnlinkingId] = useState<string | null>(null);
  const [unlinkError, setUnlinkError] = useState<string | null>(null);
  // The unlinked method, kept as the pair the success line needs: the row is
  // gone from `identities` after a successful unlink, so the provider id has to
  // survive here for the section to name it (and localise "google" → "Google").
  const [unlinkedMethod, setUnlinkedMethod] = useState<{ id: string; provider: string } | null>(null);

  useEffect(() => {
    // The URL comes from the render scope (`API`, a dependency below) rather
    // than a close over one captured at mount, so both paths land here: the
    // ordinary one (the deferred config script has already run) and the late
    // one, where useRuntimeConfigArrival() re-renders the island with the URL
    // and this effect re-runs against it. The revoke/unlink handlers below,
    // which run long after mount, pass the latest render's URL for the same
    // reason.
    const api = licenseApiUrl();
    if (!api) {
      setState('error');
      return;
    }
    // P2: no synchronous sessionStorage gate here. fetchMe resolves the
    // token cookie-first via getSessionToken (the Worker's /__oz/session
    // httpOnly cookie, sessionStorage only as fallback) and returns null
    // when neither exists — so a session that lives ONLY in the httpOnly
    // cookie (sessionStorage cleared, another tab, or an R1-only login)
    // still loads the dashboard instead of falsely showing "anon".
    fetchMe(api)
      .then((data) => {
        if (!mountedRef.current) return;
        if (data) {
          setMe(data);
          setState('ready');
        } else {
          setState('anon');
        }
      })
      .catch(() => {
        if (mountedRef.current) setState('error');
      });
    // Best-effort device list — a failure here must not fail the dashboard.
    void fetchDevices(api)
      .then((list) => {
        if (mountedRef.current) setDevices(list);
      })
      .catch(() => {
        if (mountedRef.current) setDevices(null);
      });
    // Same contract for the linked sign-in methods.
    void fetchIdentities(api)
      .then((list) => {
        if (mountedRef.current) setIdentities(list);
      })
      .catch(() => {
        if (mountedRef.current) setIdentities(null);
      });
    // Deliberately keyed on the URL, not on the fetchers: a runtime-config
    // change must re-run the auth fetches once the real backend is known.
  }, [API, fetchMe, fetchDevices, fetchIdentities]);

  const savePassword = async (password: string) => {
    if (pwInFlight.current) return;
    pwInFlight.current = true;
    setPwMsg('idle');
    setPwError(null);
    setPwSaving(true);
    try {
      const token = await getSessionToken();
      if (!token) { clearSession(); if (mountedRef.current) setState('anon'); return; }
      const res = await authFetch(`${API}/api/v1/web/set-password`, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Authorization: `Bearer ${token}`,
        },
        body: JSON.stringify({ password, password_confirm: pwConfirm }),
      });
      if (res.status === 401) { clearSession(); if (mountedRef.current) setState('anon'); return; }
      if (!res.ok) {
        const body = (await res.json().catch(() => ({}))) as { error?: string };
        if (mountedRef.current) {
          setPwError(body.error === 'new password must be different from the current password'
            ? t(labels, 'account.passwordSame')
            : localizedServerError(labels, res.status, body.error, 'account.passwordError'));
          setPwMsg('error');
        }
        return;
      }
      if (mountedRef.current) { setPw(''); setPwConfirm(''); setPwMsg('saved'); }
    } catch {
      if (mountedRef.current) { setPwError(localizedNetworkError(labels)); setPwMsg('error'); }
    } finally {
      pwInFlight.current = false;
      if (mountedRef.current) setPwSaving(false);
    }
  };

  /**
   * Open the checkout overlay for the given tier/bundle.
   *
   * Register-first custom_data contract (ADR #23 Deviation 2):
   * - `custom_data.email` — buyer's account email (required; webhook upserts
   *   the tenant by it)
   * - `custom_data.bundle` — optional C3.2 bundle id (cross-checked against
   *   the price map; never trusted alone)
   * - `custom_data.phone` — may ride along; backfilled onto tenant
   *
   * For Midtrans (id-locale), the equivalent fields are custom_field1–4
   * in the Snap request (see midtrans.ts).
   */
  const subscribe = async (priceId: string, tierKey: string, bundle?: string) => {
    setSubscribing(tierKey);
    setSubscribeError(false);
    // Indonesian market bills through Midtrans Snap (ADR #39 D1); every
    // other region through Paddle. useMidtrans follows the saved region
    // preference (see state init), same as the pricing-page CheckoutButton.
    try {
      // Checkout wrappers are dynamic-imported on click: statically importing
      // paddle/midtrans put the whole checkout-lib chunk in this island's
      // initial closure for an overlay most visits never open.
      if (useMidtrans) {
        const { openMidtransCheckout } = await import('./midtrans');
        // The bundle (C3.2) rides the snap request (custom_field4) so the
        // webhook mints the bundle-widened quota block.
        await openMidtransCheckout(tierKey, 'yearly', (completed) => pollAfterCheckout(completed), bundle);
        return;
      }
      // P5: reuse the email already loaded on mount (me.tenant.email) instead
      // of triggering a second /me fetch via getSessionEmail. The subscribe
      // button only renders after state === 'ready', so me is live here.
      const [{ openPaddleCheckout }, { getSessionEmail }] = await Promise.all([
        import('./paddle'),
        import('../lib/session'),
      ]);
      const email = me?.tenant?.email ?? (await getSessionEmail());
      if (!email) throw new Error('no session email');
      // After the overlay closes, refresh /me so a completed purchase shows
      // the subscription without a manual reload. The webhook provisions
      // asynchronously, so poll for it (up to ~20s) instead of a single fetch.
      await openPaddleCheckout(priceId, email, (completed) => pollAfterCheckout(completed), bundle);
    } catch (err) {
      console.error('checkout open failed', err);
      setSubscribeError(true);
    } finally {
      setSubscribing(null);
    }
  };

  /** Poll /me after a completed checkout until the webhook provisions. */
  const pollAfterCheckout = (completed: boolean) => {
    if (!completed) return;
    if (!mountedRef.current) return;
    setRefreshState('checking');
    void (async () => {
      let found = false;
      for (let i = 0; i < 8 && !found; i++) {
        await new Promise((r) => setTimeout(r, 2500));
        if (!mountedRef.current) return;
        try {
          const data = await fetchMe(API);
          if (data) {
            setMe(data);
            setState('ready');
            found = Boolean(data.subscription);
          }
        } catch {
          // Transient network error — keep polling.
        }
      }
      if (mountedRef.current) setRefreshState(found ? 'idle' : 'pending');
    })();
  };


  /**
   * Resume a paused subscription early via the web-session endpoint
   * (POST /api/v1/web/subscription/resume; tenant session-derived, body
   * ignored server-side). Single-flight: a double-click joins the same
   * intent. Success refetches /me so the rendered state is server truth;
   * 409 codes localize, 429/5xx/network reuse the auth-flow sentences.
   */
  const resumeSubscription = async () => {
    if (!API || resumeInFlight.current) return;
    resumeInFlight.current = true;
    setResuming(true);
    setResumeError(null);
    setResumeDone(false);
    setPauseDone(false);
    try {
      const token = await getSessionToken();
      if (!token) { if (mountedRef.current) setState('anon'); return; }
      const res = await authFetch(`${API}/api/v1/web/subscription/resume`, {
        method: 'POST',
        headers: { Authorization: `Bearer ${token}` },
      });
      if (res.status === 401) { clearSession(); if (mountedRef.current) setState('anon'); return; }
      if (!res.ok) {
        const body = (await res.json().catch(() => ({}))) as { error?: string };
        const codeKeys: Record<string, string> = {
          no_subscription: 'account.resumeErrorNoSubscription',
          subscription_revoked: 'account.resumeErrorRevoked',
          subscription_expired: 'account.resumeErrorExpired',
          subscription_not_paused: 'account.resumeErrorNotPaused',
        };
        const key = body.error ? codeKeys[body.error] : undefined;
        if (mountedRef.current) {
          setResumeError(key ? t(labels, key) : localizedServerError(labels, res.status, body.error, 'account.resumeFailed'));
        }
        return;
      }
      const fresh = await fetchMe(API).catch(() => null);
      if (mountedRef.current) { setResumeDone(true); if (fresh) { setMe(fresh); setState('ready'); } }
    } catch {
      if (mountedRef.current) setResumeError(localizedNetworkError(labels));
    } finally {
      resumeInFlight.current = false;
      if (mountedRef.current) setResuming(false);
    }
  };

  /**
   * Pause an active subscription via the web-session endpoint
   * (POST /api/v1/web/subscription/pause, body {pause_months: 1|2|3};
   * tenant session-derived). Already-paused is an idempotent no-op
   * server-side and never extends. Single-flight like resume; success
   * refetches /me so the paused state + resume surface are server truth;
   * 400/409 codes localize, 429/5xx/network reuse auth-flow sentences.
   * Pausing longer than the remaining paid period is allowed — elapsed
   * pause is credited back on resume.
   */
  const pauseSubscription = async (months: number) => {
    if (!API || pauseInFlight.current) return;
    pauseInFlight.current = true;
    setPausing(true);
    setPauseError(null);
    setPauseDone(false);
    setResumeDone(false);
    try {
      const token = await getSessionToken();
      if (!token) { if (mountedRef.current) setState('anon'); return; }
      const res = await authFetch(`${API}/api/v1/web/subscription/pause`, {
        method: 'POST',
        headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
        body: JSON.stringify({ pause_months: months }),
      });
      if (res.status === 401) { clearSession(); if (mountedRef.current) setState('anon'); return; }
      if (!res.ok) {
        const body = (await res.json().catch(() => ({}))) as { error?: string };
        const codeKeys: Record<string, string> = {
          invalid_pause_months: 'account.pauseErrorInvalidMonths',
          no_subscription: 'account.pauseErrorNoSubscription',
          subscription_revoked: 'account.pauseErrorRevoked',
          subscription_expired: 'account.pauseErrorExpired',
          subscription_not_active: 'account.pauseErrorNotActive',
        };
        const key = body.error ? codeKeys[body.error] : undefined;
        if (mountedRef.current) {
          setPauseError(key ? t(labels, key) : localizedServerError(labels, res.status, body.error, 'account.pauseFailed'));
        }
        return;
      }
      const fresh = await fetchMe(API).catch(() => null);
      if (mountedRef.current) { setPauseDone(true); if (fresh) { setMe(fresh); setState('ready'); } }
    } catch {
      if (mountedRef.current) setPauseError(localizedNetworkError(labels));
    } finally {
      pauseInFlight.current = false;
      if (mountedRef.current) setPausing(false);
    }
  };

  /** Revoke a device via POST /web/devices/{id}/revoke, then refresh the list. */
  const revokeDevice = async (device: Device) => {
    if (!device.id || !API) return;
    const token = await getSessionToken();
    if (!token) return;
    setRevokingId(device.id);
    setRevokeError(null);
    setRevokedMachine(null);
    try {
      const res = await fetch(`${API}/api/v1/web/devices/${encodeURIComponent(device.id)}/revoke`, {
        method: 'POST',
        headers: { Authorization: `Bearer ${token}` },
      });
      if (res.status === 401) { clearSession(); if (mountedRef.current) setState('anon'); return; }
      if (!res.ok) throw new Error(t(labels, 'account.revokeError'));
      // The revoke is a destructive action with no navigation and no dialog to
      // dismiss, so without this the only feedback was a badge flipping in a
      // list the user may not be looking at. Measured 2026-09-23: the response
      // refetched the list and rendered no status text at all.
      if (mountedRef.current) setRevokedMachine(device.machine_id);
      // Mark this device revoked in local state immediately; refresh the
      // full list so any server-side ordering is preserved. If the refresh
      // fails (null), keep the existing list and just stamp the revoked
      // device — the list must not collapse to the fallback hint.
      const fresh = await fetchDevices(API);
      if (mountedRef.current) {
        setDevices((prev) => {
          const list = fresh ?? prev ?? [];
          return list.map((d) => (d.id === device.id ? { ...d, revoked_at: d.revoked_at ?? new Date().toISOString() } : d));
        });
      }
    } catch {
      if (mountedRef.current) setRevokeError(t(labels, 'account.revokeError'));
    } finally {
      if (mountedRef.current) setRevokingId(null);
    }
  };

  /** Unlink a sign-in method via DELETE /web/identities/{id}, then refresh. */
  const unlinkIdentity = async (method: SignInMethod) => {
    if (!method.id || !API) return;
    const token = await getSessionToken();
    if (!token) return;
    setUnlinkingId(method.id);
    setUnlinkError(null);
    setUnlinkedMethod(null);
    try {
      const res = await fetch(`${API}/api/v1/web/identities/${encodeURIComponent(method.id)}`, {
        method: 'DELETE',
        headers: { Authorization: `Bearer ${token}` },
      });
      if (res.status === 401) { clearSession(); if (mountedRef.current) setState('anon'); return; }
      if (!res.ok) throw new Error(String(res.status));
      // Same reason as the revoke line above: the row disappearing IS the only
      // feedback otherwise, and it is silent to a screen reader.
      if (mountedRef.current) setUnlinkedMethod({ id: method.id, provider: method.provider });
      // Drop the row locally, then reconcile with the server list. If the
      // refresh fails (null) the removal still stands — the DELETE succeeded.
      const fresh = await fetchIdentities(API);
      if (mountedRef.current) {
        setIdentities((prev) => (fresh ?? (prev ?? []).filter((m) => m.id !== method.id)));
      }
    } catch {
      if (mountedRef.current) setUnlinkError(t(labels, 'account.unlinkError'));
    } finally {
      if (mountedRef.current) setUnlinkingId(null);
    }
  };

  /** Sign out: best-effort server logout, clear cookie + local session, redirect. */
  const handleLogout = async () => {
    const token = await getSessionToken();
    if (API && token) {
      try {
        await fetch(`${API}/api/v1/web/logout`, {
          method: 'POST',
          headers: { Authorization: `Bearer ${token}` },
        });
      } catch {
        // Ignore network errors — logout is idempotent server-side.
      }
    }
    // R1: clear the httpOnly cookie via the Worker (redirect: manual so we
    // don't follow its 302 to the login page — we redirect ourselves to the
    // same-origin home). No-op when the Worker is absent (local dev).
    try {
      await fetch('/__oz/logout', { method: 'GET', redirect: 'manual' });
    } catch {
      // No Worker / network error — sessionStorage clear below still signs out.
    }
    clearSession();
    window.location.href = `/${locale}`;
  };

  // min-h reserve: skeleton must push the footer below the fold, else
  // ready content expanding to full height shifts it (CLS 0.26 measured).
  if (state === 'loading') {
    return (
      <div className="mx-auto min-h-[75svh] max-w-2xl space-y-4 animate-pulse" role="status" aria-label={t(labels, 'account.loading')}>
        <p className="sr-only">{t(labels, 'account.loading')}</p>
        <div className="rounded-xl border border-ink/10 bg-surface/40 p-6">
          <div className="flex items-center gap-3.5">
            <div className="w-11 h-11 rounded-full bg-ink/10" />
            <div className="space-y-2 flex-1">
              <div className="h-4 w-48 rounded bg-ink/10" />
              <div className="h-3 w-32 rounded bg-ink/10" />
            </div>
          </div>
        </div>
        <div className="rounded-xl border border-ink/10 bg-surface/40 p-6">
          <div className="h-4 w-24 rounded bg-ink/10 mb-4" />
          <div className="grid gap-3.5 sm:grid-cols-2">
            <div className="h-3 w-full rounded bg-ink/10" />
            <div className="h-3 w-full rounded bg-ink/10" />
            <div className="h-3 w-full rounded bg-ink/10" />
            <div className="h-3 w-full rounded bg-ink/10" />
          </div>
        </div>
        <div className="rounded-xl border border-ink/10 bg-surface/40 p-6">
          <div className="h-4 w-28 rounded bg-ink/10 mb-4" />
          <div className="grid grid-cols-3 gap-3">
            <div className="h-20 rounded-lg bg-ink/10" />
            <div className="h-20 rounded-lg bg-ink/10" />
            <div className="h-20 rounded-lg bg-ink/10" />
          </div>
        </div>
      </div>
    );
  }

  if (state === 'anon') {
    return (
      <div className="mx-auto max-w-2xl rounded-xl border border-ink/10 bg-surface/40 p-6 text-center">
        <p className="text-muted">{t(labels, 'account.notSignedIn')}</p>
        <a
          href={`/${locale}/login`}
          className="mt-4 inline-block rounded-md bg-accent px-5 py-2.5 text-sm font-semibold text-on-primary transition hover:opacity-90"
        >
          {t(labels, 'account.signIn')}
        </a>
      </div>
    );
  }

  if (state === 'error') {
    return (
      <p className="rounded-md border border-ink/10 p-4 text-sm text-muted">
        {API ? t(labels, 'account.error') : t(labels, 'account.notConfigured')}
      </p>
    );
  }

  const { tenant, license, subscription } = me ?? {};
  // Subscribe options from the locale's pricing content: the three paid tiers
  // (plus/pro/premium), billed at the yearly (default) rate. Tiers whose
  // Paddle price id is still a placeholder (subscription-tiers.md — six real
  // prices not yet catalogued) are excluded so the button never opens a
  // dead checkout; free/enterprise have no price id at all.
  // Paddle is not enabled yet (design phase): all Paddle price ids are
  // pri_placeholder_* (see pricing/en.ts), with the catalogued pro_…
  // product ids kept in productId. For the id locale (Midtrans) the filter
  // is bypassed,
  // so subscribe buttons render. For other locales all plans are filtered
  // out and the section shows "checkout unavailable".
  // The id market bills through Midtrans (fixed Rp from the server's
  // MIDTRANS_PRICE_TIERS map), so Paddle price ids don't gate it; other
  // markets need a real, non-placeholder Paddle price. useMidtrans is the
  // region-derived state (see state init) — do not redeclare it here.
  // Money follows the payment provider, copy follows the page locale
  // (same merge as PricingGrid): Midtrans charges IDR, Paddle USD, so the
  // price + priceId merge in from the provider catalogue by tierKey while
  // name and period suffix stay in the locale. Keying the whole catalogue
  // on locale showed Rp on /id/account for a stored-global buyer Paddle
  // would charge in USD once real pri_ ids land.
  const providerTiers = pricing[useMidtrans ? 'id' : 'en'];
  const subscribable = pricing[locale === 'id' ? 'id' : 'en']
    .filter((tier) => tier.tierKey === 'plus' || tier.tierKey === 'pro' || tier.tierKey === 'premium')
    .map((tier) => {
      const yearly = tier.prices.yearly;
      const providerYearly = providerTiers.find((t) => t.tierKey === tier.tierKey)?.prices.yearly;
      return {
        tierKey: tier.tierKey,
        name: tier.name,
        price: providerYearly?.price ?? yearly.price,
        period: yearly.period,
        priceId: providerYearly?.priceId ?? '',
      };
    })
    .filter((plan) => (useMidtrans ? true : plan.priceId && !isPlaceholderPriceId(plan.priceId)));

  // Restaurant Starter bundle (C3.2, subscription-tiers.md §5): the Plus
  // add-on, offered as an in-app upgrade to existing Plus subscribers who
  // don't own it yet. Gated on the same checkout availability as the
  // subscribe section — Midtrans needs the license API (the server's
  // MIDTRANS_PRICE_TIERS carries the bundle amount); Paddle needs a real,
  // non-placeholder bundle price id plus the client token. Until the real
  // catalog lands the placeholder ids keep the card hidden, exactly like
  // the subscribe section hides placeholder plans.
  // WIP: bundle checkout needs a real Paddle bundle price id (currently
  // pri_placeholder_plus_bundle_*) — the card stays hidden until then.
  // Bundle money follows the provider too; label/note stay locale copy.
  const localeBundle = pricing[locale === 'id' ? 'id' : 'en'].find((tier) => tier.tierKey === 'plus')?.bundle;
  const providerBundle = providerTiers.find((tier) => tier.tierKey === 'plus')?.bundle;
  const plusBundle =
    localeBundle && providerBundle
      ? {
          ...localeBundle,
          prices: {
            monthly: { ...localeBundle.prices.monthly, price: providerBundle.prices.monthly.price, priceId: providerBundle.prices.monthly.priceId },
            yearly: { ...localeBundle.prices.yearly, price: providerBundle.prices.yearly.price, priceId: providerBundle.prices.yearly.priceId },
          },
        }
      : localeBundle;
  const bundleYearly = plusBundle?.prices.yearly;
  const bundleCheckoutAvailable =
    Boolean(plusBundle) &&
    (useMidtrans
      ? Boolean(licenseApiUrl())
      : Boolean(bundleYearly?.priceId) && !isPlaceholderPriceId(bundleYearly?.priceId) && isPaddleConfigured());

  // The effective tier, and it is never blank. Only a subscription that
  // currently carries access (active, or grace/cancelled-but-not-ended)
  // counts — an expired/paused/revoked/unknown row must not keep claiming
  // its paid tier. Then a usable licence key (activated, or minted and
  // awaiting activation, not past its expiry), then `free`.
  const licenseUsable =
    license &&
    (license.status === 'activated' || license.status === 'unused' || license.status === 'active') &&
    (daysUntil(license.expiresAt) ?? 0) >= 0;
  const effectiveTier =
    (subscriptionHasAccess(subscription) ? subscription?.tierKey : undefined) ||
    (licenseUsable ? license?.tierKey : undefined) ||
    'free';

  return (
    <div className="mx-auto max-w-2xl space-y-4">
      {tenant && (
        <AccountProfile labels={labels} tenant={tenant} onLogout={() => void handleLogout()} />
      )}

      {tenant && (
        <DeferredSection reserve="min-h-24 sm:min-h-52"><AccountLicense locale={locale} labels={labels} tenantStatus={tenant.status} tierKey={effectiveTier} license={license} /></DeferredSection>
      )}

      {/* Quick Action Navigation Grid */}
      {tenant && <DeferredSection reserve="min-h-24 sm:min-h-48"><AccountQuickActions locale={locale} labels={labels} /></DeferredSection>}

      {/* Device / Terminal Management */}
      {tenant && (
        <DeferredSection reserve="min-h-24 sm:min-h-[13rem]"><AccountDevices
          locale={locale}
          labels={labels}
          devices={devices}
          licenseTierKey={effectiveTier}
          revokingId={revokingId}
          revokeError={revokeError}
          revokedMachine={revokedMachine}
          onRevoke={(d) => void revokeDevice(d)}
        /></DeferredSection>
      )}

      {/* Linked sign-in methods (ADR #54) */}
      {tenant && (
        <DeferredSection reserve="min-h-24 sm:min-h-40"><AccountSignInMethods
          locale={locale}
          labels={labels}
          identities={identities}
          unlinkingId={unlinkingId}
          unlinkError={unlinkError}
          unlinkedMethod={unlinkedMethod}
          onUnlink={(m) => void unlinkIdentity(m)}
        /></DeferredSection>
      )}

      {/* Billing & Tax Invoices */}
      {tenant && <DeferredSection reserve="min-h-24 sm:min-h-64"><AccountBilling labels={labels} tenantEmail={tenant.email} /></DeferredSection>}

      {tenant && (
        <DeferredSection reserve="min-h-24 sm:min-h-96"><AccountPassword
          labels={labels}
          email={tenant.email}
          pw={pw}
          pwConfirm={pwConfirm}
          msg={pwMsg}
          errorText={pwError}
          saving={pwSaving}
          onPwChange={(v) => {
            setPw(v);
            if (pwMsg !== 'idle') setPwMsg('idle');
          }}
          onPwConfirmChange={(v) => {
            setPwConfirm(v);
            if (pwMsg !== 'idle') setPwMsg('idle');
          }}
          onSave={(password) => void savePassword(password)}
        /></DeferredSection>
      )}

      {/* Region selector */}
      {tenant && (
        <DeferredSection reserve="min-h-24 sm:min-h-40"><AccountRegion
          labels={labels}
          region={region}
          onRegionChange={(next) => {
            setRegionState(next);
            setRegion(next);
          }}
        /></DeferredSection>
      )}

      <DeferredSection reserve="min-h-24 sm:min-h-[15.5rem]"><AccountSubscription
        locale={locale}
        labels={labels}
        subscription={subscription ?? null}
        subscribable={subscribable}
        plusBundle={plusBundle}
        bundleYearly={bundleYearly}
        bundleCheckoutAvailable={bundleCheckoutAvailable}
        useMidtrans={useMidtrans}
        subscribing={subscribing}
        subscribeError={subscribeError}
        refreshState={refreshState}
        onSubscribe={(priceId, tierKey, bundle) => void subscribe(priceId, tierKey, bundle)}
        resuming={resuming}
        resumeError={resumeError}
        resumeDone={resumeDone}
        onResume={() => void resumeSubscription()}
        pausing={pausing}
        pauseError={pauseError}
        pauseDone={pauseDone}
        onPause={(months) => void pauseSubscription(months)}
      /></DeferredSection>
    </div>
  );
}
