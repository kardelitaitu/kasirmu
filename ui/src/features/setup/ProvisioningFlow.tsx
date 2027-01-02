import { useCallback, useState, useEffect, type Dispatch, type SetStateAction } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { getPresetFeatures, provisionDevice, type LocationKind, type Preset, type ProvisioningMode } from '@/api/settings';
import { getDeviceId } from '@/api/system';
import {
  consumeDeviceLinkCode,
  linkDeviceGoogle,
  requestDeviceLinkCode,
  startDevicePairing,
  pollDevicePairing,
  type LinkedAccountDto,
  type PairingSessionStart,
} from '@/api/license';
import { isTabletShell } from '@/utils/shellKind';
import { useToast } from '@/components/Toast';
import { useVersionStatus } from '@/hooks/useVersionStatus';
import { formatDisplayVersion } from '@/build-id';
import { Button } from '@/components/Button';
import { l10nErrorMessage } from '@/utils/app-error';
import { linkFailedMessageKey } from '@/utils/link-error';
import { useSubscription } from '@/contexts/SubscriptionContext';
import { QRCodeSVG } from 'qrcode.react';

import './ProvisioningFlow.css';

// skipcq: JS-0067 -- ES module scope, not the global scope
/** Formats an 8-character Crockford code with a middle separator for legibility. */
function formatCrockford(code: string): string {
  const clean = code.replace(/[^A-Za-z0-9]/g, '').toUpperCase();
  if (clean.length === 8) {
    return `${clean.slice(0, 4)} - ${clean.slice(4)}`;
  }
  return code;
}

/**
 * First-run provisioning (ADR #56 §2.3 / User Decision Mode 2: linked + Free subscription).
 *
 * Requirements:
 * 1. Requires connecting to an account (Google on desktop, Email OTP on tablet)
 *    to obtain a tenant_id and link the device. The account is what the free
 *    plan attaches to, so `mode` starts at 'linked' — see `provisionMode`.
 * 2. Blocks ACCOUNT LINKING while offline, with a clear connection message.
 *    Corrected 2026-09-23: this used to claim it "hard blocks first run if
 *    offline", which overstated it. `provision_device` takes a DB lock and
 *    writes local SQLite rows — no network call exists in its body — so a
 *    provision itself cannot fail for want of a connection, and the offline-only
 *    mode must stay open to a merchant with no signal. What offline actually
 *    blocks is the LINK (the Google control and both tablet routes), and that is
 *    what `isOffline` gates. The submit button is deliberately NOT gated on it.
 * 3. Sends mode: 'linked' with tenant_id to provisionDevice.
 */
export interface ProvisioningFlowProps {
  /** Called once the terminal is provisioned, so the shell can route on. */
  onProvisioned: () => void;
}

/** The Google control's state. */
type LinkState =
  | { kind: 'idle' }
  | { kind: 'linking' }
  | { kind: 'linked'; account: LinkedAccountDto }
  | { kind: 'failed'; messageKey: string };

/**
 * The emailed-code path's state for tablet.
 *
 * `sendFailed` and `verifyFailed` are separate members on purpose. They used to
 * be one `failed`, which is why a rejected code and an unreachable mail server
 * offered the merchant the same sentence. They are different problems with
 * different fixes, and the copy has to name the right one.
 */
type EmailState =
  | 'idle'
  | 'sending'
  | 'sent'
  | 'verifying'
  | 'verified'
  | 'sendFailed'
  | 'verifyFailed';

/**
 * The store types offered, with the preset each maps to.
 *
 * \`labelId\`/\`blurbId\` are Fluent ids, not strings: the labels are user-visible
 * copy on the very first screen a merchant sees, so they must translate. They
 * used to be TSX literals rendered raw, which no FTL key could ever reach — an
 * Indonesian merchant read English here while every sibling string on the same
 * screen was localized. Each is now rendered through <Localized>, matching the
 * fallback text to the en bundle exactly.
 */
const STORE_TYPES: { value: Preset; kind: LocationKind; emoji: string; labelId: string; blurbId: string }[] = [
  {
    value: 'simple-retail',
    kind: 'retail',
    emoji: '🛒',
    labelId: 'setup-store-type-simple-retail',
    blurbId: 'setup-store-type-simple-retail-blurb',
  },
  {
    value: 'restaurant',
    kind: 'restaurant',
    emoji: '🍽️',
    labelId: 'setup-store-type-restaurant',
    blurbId: 'setup-store-type-restaurant-blurb',
  },
];

export type TaxPreset = 'ppn11' | 'ppn11_service5' | 'tax_free';

const TAX_PRESETS: { value: TaxPreset; labelId: string; fallbackLabel: string; descId: string; fallbackDesc: string }[] = [
  {
    value: 'ppn11',
    labelId: 'setup-tax-preset-ppn11',
    fallbackLabel: 'PPN 11%',
    descId: 'setup-tax-preset-ppn11-desc',
    fallbackDesc: 'Indonesian VAT standard (11%)',
  },
  {
    value: 'ppn11_service5',
    labelId: 'setup-tax-preset-ppn11-service5',
    fallbackLabel: 'PPN 11% + Service 5%',
    descId: 'setup-tax-preset-ppn11-service5-desc',
    fallbackDesc: 'Restaurant & cafe with service charge',
  },
  {
    value: 'tax_free',
    labelId: 'setup-tax-preset-tax-free',
    fallbackLabel: 'Tax-free (0%)',
    descId: 'setup-tax-preset-tax-free-desc',
    fallbackDesc: 'Non-taxable enterprise',
  },
];

/**
 * The currency and timezone this terminal is provisioned with.
 *
 * These were hardcoded literals inside `provisionDevice({...})` — `'IDR'` and
 * `'Asia/Jakarta'` — so a merchant in any other country had them silently
 * chosen for them with nothing on screen saying so, and no way to see what
 * their register was set to before they opened it. They are NOT editable here
 * (that is a settings concern, not a first-run one), but they must be visible:
 * a value the terminal will use should be disclosed, not merely sent.
 *
 * One constant, read by both the payload and the disclosure below, because a
 * disclosure that quotes a DIFFERENT constant than the submit sends is worse
 * than no disclosure at all.
 */
const PROVISION_CURRENCY = 'IDR';
const PROVISION_TIMEZONE = 'Asia/Jakarta';

/**
 * One unmet requirement of the submit gate, and the control to focus for it.
 *
 * `labelId` is a Fluent id rather than a string: the explainer sits directly
 * above the submit button on the first screen a merchant ever sees, so it has to
 * translate like every other string on this card. `focusId` is the DOM id of the
 * control that must change — the card runs well past the viewport on the terminal
 * this ships to, so naming the problem is not enough unless the merchant is also
 * moved to it.
 */
interface SubmitBlocker {
  /** Stable key, also used as the rendered list item key. */
  id: string;
  labelId: string;
  /** What a missing bundle key would leave on screen — readable copy, never an id. */
  fallback: string;
  focusId: string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
/** Whether a preset trades as a restaurant (so the kitchen display is created). */
function kindForPreset(preset: Preset): LocationKind {
  return STORE_TYPES.find((t) => t.value === preset)?.kind ?? 'retail';
}
/**
 * Fallback text for each store type, matching the en bundle word for word.
 *
 * <Localized> replaces its children with the bundle's string when the id
 * resolves, so these are what a missing key would leave on screen — readable
 * copy rather than the raw id. They are the same words the literal version
 * rendered before these labels became translatable.
 */
const STORE_TYPE_FALLBACK: Record<string, { label: string; blurb: string }> = {
  'simple-retail': {
    label: 'Shop',
    blurb: 'Barcode, cash, receipt, inventory, tax',
  },
  restaurant: {
    label: 'Restaurant or cafe',
    blurb: 'Tables, kitchen display, staff login',
  },
};

/**
 * The three steps the progress rail names, in the order the form presents them.
 *
 * `fallback` matches the en bundle word for word: <Localized> swaps in the
 * bundle's string when the id resolves, so this is only what a missing key would
 * leave on screen — readable copy, never a raw id.
 */
const STEPS: { id: string; labelId: string; fallback: string }[] = [
  { id: 'account', labelId: 'setup-provision-step-account', fallback: 'Account' },
  { id: 'store', labelId: 'setup-provision-step-store', fallback: 'Shop' },
  { id: 'owner', labelId: 'setup-provision-step-owner', fallback: 'Owner' },
];


type L10n = ReturnType<typeof useLocalization>['l10n'];
type TabletTab = 'pair' | 'google' | 'email';

interface ProvisioningGateInput {
  provisionMode: ProvisioningMode;
  isLinked: boolean;
  storeType: Preset | null;
  locationName: string;
  ownerName: string;
  ownerUsername: string;
  pin: string;
  confirmPin: string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function pinErrorKey(pin: string, confirmPin: string): string | null {
  const pinTooShort = pin.length > 0 && pin.length < 4;
  const pinMismatch = confirmPin.length > 0 && pin !== confirmPin;
  if (pinMismatch) return 'setup-provision-pin-mismatch';
  if (pinTooShort) return 'setup-provision-pin-too-short';
  return null;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function canSubmitProvisioning(gate: ProvisioningGateInput): boolean {
  return (gate.provisionMode === 'local' || gate.isLinked)
    && gate.storeType !== null
    && gate.locationName.trim() !== ''
    && gate.ownerName.trim() !== ''
    && gate.ownerUsername.trim() !== ''
    && gate.pin.length >= 4
    && gate.pin === gate.confirmPin;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ownerSubmitBlockers(gate: ProvisioningGateInput): SubmitBlocker[] {
  return [
    ...(gate.locationName.trim() === ''
      ? [{ id: 'location', labelId: 'setup-provision-gate-location', fallback: 'Shop name', focusId: 'provision-location-name' }]
      : []),
    ...(gate.ownerName.trim() === ''
      ? [{ id: 'owner-name', labelId: 'setup-provision-gate-owner-name', fallback: 'Your name', focusId: 'provision-owner-name' }]
      : []),
    ...(gate.ownerUsername.trim() === ''
      ? [{ id: 'username', labelId: 'setup-provision-gate-username', fallback: 'Login name', focusId: 'provision-owner-username' }]
      : []),
    ...(gate.pin.length < 4
      ? [{ id: 'pin', labelId: 'setup-provision-gate-pin', fallback: 'A PIN of at least 4 digits', focusId: 'provision-pin' }]
      : []),
    ...(gate.pin.length >= 4 && gate.pin !== gate.confirmPin
      ? [{ id: 'pin-match', labelId: 'setup-provision-gate-pin-match', fallback: 'Both PINs the same', focusId: 'provision-pin-confirm' }]
      : []),
  ];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function submitBlockersFor(gate: ProvisioningGateInput): SubmitBlocker[] {
  return [
    ...(gate.provisionMode === 'linked' && !gate.isLinked
      ? [{ id: 'account', labelId: 'setup-provision-gate-account', fallback: 'Link an account, or pick "Offline only"', focusId: 'provision-account-box' }]
      : []),
    ...(gate.storeType === null
      ? [{ id: 'store-type', labelId: 'setup-provision-gate-store-type', fallback: 'Choose the kind of shop', focusId: STORE_TYPES[0] ? `provision-store-type-${STORE_TYPES[0].value}` : '' }]
      : []),
    ...ownerSubmitBlockers(gate),
  ];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function stepDoneFor(gate: ProvisioningGateInput): boolean[] {
  const stepAccountDone = gate.provisionMode === 'local' || gate.isLinked;
  const stepStoreDone = gate.storeType !== null;
  const stepOwnerDone = gate.locationName.trim() !== ''
    && gate.ownerName.trim() !== ''
    && gate.ownerUsername.trim() !== ''
    && gate.pin.length >= 4
    && gate.pin === gate.confirmPin;
  return [stepAccountDone, stepStoreDone, stepOwnerDone];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function isPairingSessionExpired(session: PairingSessionStart): boolean {
  if (!session.expires_at) return false;
  return Date.now() >= new Date(session.expires_at).getTime();
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function linkedAccountFromPairing(resp: Awaited<ReturnType<typeof pollDevicePairing>>): LinkedAccountDto {
  return {
    tenantId: resp.tenant_id ?? '',
    provider: 'pairing',
    email: resp.email ?? 'Device Paired',
    terminal: resp.terminal,
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function rememberRecentCashier(ownerUsername: string, ownerName: string): void {
  try {
    const u = ownerUsername.trim();
    if (u) {
      const entry = { username: u, displayName: ownerName.trim() || u };
      localStorage.setItem('kasirmu-recent-cashiers', JSON.stringify([entry]));
    }
  } catch { /* ignore */ }
}

interface ProvisionArgsInput {
  terminalId: string;
  locationName: string;
  ownerUsername: string;
  ownerName: string;
  pin: string;
  storeType: Preset;
  features: string[];
  provisionMode: ProvisioningMode;
  linkedAccount: LinkedAccountDto | null;
  taxPreset: TaxPreset;
  seedSampleProducts: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function provisionDeviceArgs(input: ProvisionArgsInput): Parameters<typeof provisionDevice>[0] {
  return {
    terminal_id: input.terminalId,
    location_name: input.locationName.trim(),
    currency: PROVISION_CURRENCY,
    timezone: PROVISION_TIMEZONE,
    owner_username: input.ownerUsername.trim(),
    owner_display_name: input.ownerName.trim(),
    owner_pin: input.pin,
    preset: input.storeType,
    features: input.features,
    location_kind: kindForPreset(input.storeType),
    mode: input.provisionMode,
    tenant_id: input.provisionMode === 'linked' ? (input.linkedAccount?.tenantId ?? null) : null,
    device_credential_id: input.provisionMode === 'linked' ? (input.linkedAccount?.terminal?.terminalId ?? input.terminalId) : null,
    tax_preset: input.taxPreset,
    seed_sample_products: input.seedSampleProducts,
  };
}

interface AccountLinkingProps {
  l10n: L10n;
  activeStep: number;
  provisionMode: ProvisioningMode;
  setProvisionMode: Dispatch<SetStateAction<ProvisioningMode>>;
  isOffline: boolean;
  isLinked: boolean;
  linkedAccount: LinkedAccountDto | null;
  tabletTab: TabletTab;
  setTabletTab: Dispatch<SetStateAction<TabletTab>>;
  pairingSession: PairingSessionStart | null;
  pairingLoading: boolean;
  pairingExpired: boolean;
  pairingError: string | null;
  loadPairingSession: () => Promise<void>;
  link: LinkState;
  linkWithGoogle: () => Promise<void>;
  email: string;
  setEmail: Dispatch<SetStateAction<string>>;
  code: string;
  setCode: Dispatch<SetStateAction<string>>;
  emailState: EmailState;
  setEmailState: Dispatch<SetStateAction<EmailState>>;
  codeSent: boolean;
  sendCode: () => Promise<void>;
  verifyCode: () => Promise<void>;
  linkingBusy: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ProvisioningHeader({ l10n, stepDone, activeStep, setActiveStep, canJumpTo }: { l10n: L10n; stepDone: boolean[]; activeStep: number; setActiveStep: Dispatch<SetStateAction<number>>; canJumpTo: (i: number) => boolean }) {
  return (
    <>
  <header className="provisioning-header">
    {/* Progress rail. `aria-current="step"` on the active one is what makes
        it a position rather than a decoration for a screen reader; the
        "Step N of 3" text is the same fact without relying on colour,
        which the three dots alone would. Completed steps carry a check,
        so the state is not conveyed by fill colour only. */}
    <nav className="provisioning-steps" aria-label={l10n.getString('setup-provision-step-progress', { current: '1', total: String(stepDone.length) })}>
      <ol className="provisioning-step-list" data-testid="provisioning-step-rail">
        {STEPS.map((step, i) => {
          const done = stepDone[i];
          const isCurrent = activeStep === i;
          return (
            <li
              key={step.id}
              className={`provisioning-step${done ? ' is-done' : ''}${isCurrent ? ' is-current' : ''}`}
              aria-current={isCurrent ? 'step' : undefined}
            >
              {/* The dot is a control now, not a decoration: a completed
                  step can be reopened to review or correct an answer. It is
                  disabled while an earlier step is unfinished, so the rail
                  cannot be used to skip the Next gate. */}
              <button
                type="button"
                className="provisioning-step-jump"
                onClick={() => setActiveStep(i)}
                disabled={!canJumpTo(i)}
                data-testid={`provision-step-jump-${step.id}`}
              >
                <span className="provisioning-step-marker" aria-hidden="true">
                  {done ? '✓' : i + 1}
                </span>
                <Localized id={step.labelId}>
                  <span className="provisioning-step-label">{step.fallback}</span>
                </Localized>
              </button>
            </li>
          );
        })}
        {/* Connectors ride between the items, not inside them: an <li> may
            not hold sibling content that belongs to no list item, and the
            line's state is derived from the PREVIOUS step being done.
            aria-hidden because "a line" is not a fact worth announcing —
            the "Step N of M" paragraph below already says it in words. */}
        {STEPS.slice(0, -1).map((step, i) => (
          <li key={`${step.id}-connector`} aria-hidden="true" className="provisioning-step-connector-item">
            <span className={`provisioning-step-connector${stepDone[i] ? ' is-complete' : ''}`} />
          </li>
        ))}
      </ol>
      <p className="provisioning-step-progress">
        <Localized
          id="setup-provision-step-progress"
          vars={{ current: String(activeStep + 1), total: String(stepDone.length) }}
        >
          {'Step { $current } of { $total }'}
        </Localized>
      </p>
    </nav>
    <Localized id="setup-provision-title">
      <h1>Set up this terminal</h1>
    </Localized>
    {/* No subtitle. It used to restate whichever mode was selected — while
        the card directly below was headed "Link your kasir.mu account",
        and the offline one said "No account needed" above a card reading
        "Keep this terminal completely offline". The card carries the copy
        with more specificity in both modes, so the subtitle was a repeat of
        one idea on a card measuring 1478px against a 1366px viewport. */}
  </header>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ModeSelectionStep({ activeStep, provisionMode, setProvisionMode }: { activeStep: number; provisionMode: ProvisioningMode; setProvisionMode: Dispatch<SetStateAction<ProvisioningMode>> }) {
  return (
    <>
    {/* Step 1: Mode Selection (ADR #56 §2.3) */}
    {activeStep === 0 && (
    <div className="provisioning-step-enter" key="step-0">
    <section className="provisioning-mode-box" aria-labelledby="provision-mode-heading">
      <h2 id="provision-mode-heading" style={{ fontSize: 'var(--text-base)', fontWeight: 'var(--font-weight-medium)', margin: 0 }}>
        <Localized id="setup-provision-mode-section">Setup Mode</Localized>
      </h2>
      <div className="provisioning-mode-options">
        {/* The linked card is FIRST because it is the default: the free plan
            attaches to an account, and the recommended path should not sit
            second behind the exception. */}
        <button
          type="button"
          className={`provisioning-mode-card ${provisionMode === 'linked' ? 'is-selected' : ''}`}
          onClick={() => setProvisionMode('linked')}
          aria-pressed={provisionMode === 'linked'}
          data-testid="provision-mode-linked"
        >
          <div className="provisioning-mode-card-header">
            <span className="provisioning-mode-icon" aria-hidden="true">☁️</span>
            <strong><Localized id="setup-mode-linked-title">Link your kasir.mu account</Localized></strong>
          </div>
          <p><Localized id="setup-mode-linked-desc">Sign up or sign in to attach this terminal to your account, for multi-device sync, cloud backup, and your plan.</Localized></p>
        </button>

        <button
          type="button"
          className={`provisioning-mode-card ${provisionMode === 'local' ? 'is-selected' : ''}`}
          onClick={() => setProvisionMode('local')}
          aria-pressed={provisionMode === 'local'}
          data-testid="provision-mode-local"
        >
          <div className="provisioning-mode-card-header">
            <span className="provisioning-mode-icon" aria-hidden="true">⚡</span>
            <strong><Localized id="setup-mode-local-title">Offline only</Localized></strong>
          </div>
          <p><Localized id="setup-mode-local-desc">Keep this terminal completely offline. No account, no cloud sync — a free starter workspace is created on the device.</Localized></p>
        </button>
      </div>
    </section>
    </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function OfflineLinkWarning({ isOffline, provisionMode, setProvisionMode }: Pick<AccountLinkingProps, 'isOffline' | 'provisionMode' | 'setProvisionMode'>) {
  return (
    <>
  {isOffline && (
    <div className="provisioning-status-warn" role="alert" data-testid="provision-offline-switch">
      <p className="provisioning-status-warn-text">
        <Localized id="setup-provision-offline-warn">
          Internet connection is required to create or link your account.
        </Localized>
      </p>
      {provisionMode === 'linked' && (
        <Button
          variant="secondary"
          type="button"
          onClick={() => setProvisionMode('local')}
          data-testid="provision-offline-use-local"
        >
          <Localized id="setup-provision-offline-switch-local">
            Set up without an account instead
          </Localized>
        </Button>
      )}
    </div>
  )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function PairingView({ pairingError, pairingLoading, pairingExpired, pairingSession, loadPairingSession }: Pick<AccountLinkingProps, 'pairingError' | 'pairingLoading' | 'pairingExpired' | 'pairingSession' | 'loadPairingSession'>) {
  return (
    <div className="provisioning-pairing-view">
      {pairingError && (
        <div className="provisioning-error" role="alert">
          <p style={{ margin: 0 }}>{pairingError}</p>
          {/* Without this the tab DEAD-ENDS: the auto-start effect
              above is gated on `!pairingError`, so a single transient
              failure never retries, and the only way back was
              re-clicking the QR Pairing tab that already looks
              selected. The expired branch already offers Refresh;
              a failure deserves the same escape. */}
          <Button variant="secondary" type="button" onClick={() => void loadPairingSession()}>
            <Localized id="auth-pair-refresh">Refresh Code</Localized>
          </Button>
        </div>
      )}
      {pairingLoading ? (
        <div className="provisioning-note" role="status">
          <Localized id="auth-activating">Loading...</Localized>
        </div>
      ) : pairingExpired ? (
        <div className="provisioning-note" role="alert">
          <p><Localized id="auth-pair-expired">Pairing code expired.</Localized></p>
          <Button variant="secondary" type="button" onClick={() => void loadPairingSession()}>
            <Localized id="auth-pair-refresh">Refresh Code</Localized>
          </Button>
        </div>
      ) : pairingSession ? (
        <div className="provisioning-pairing-box">
          <p className="provisioning-note">
            <Localized id="auth-pair-scan-qr" vars={{ url: pairingSession.qr_url }}>
              <span>Scan this QR code with your phone or visit {pairingSession.qr_url}</span>
            </Localized>
          </p>
          <div className="provisioning-qr-wrapper" data-testid="pairing-qr-wrapper">
            <QRCodeSVG
              value={pairingSession.qr_url}
              size={160}
              level="M"
              bgColor="#ffffff"
              fgColor="#111827"
            />
          </div>
          <div className="provisioning-code-badge" data-testid="pairing-code-badge">
            {formatCrockford(pairingSession.code)}
          </div>
          <p className="provisioning-pulse-status" role="status">
            <span className="provisioning-pulse-dot" aria-hidden="true" />
            <Localized id="auth-pair-waiting">Waiting for you to claim on your phone…</Localized>
          </p>
        </div>
      ) : null}
    </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TabletGooglePanel({ link, isOffline, linkWithGoogle }: Pick<AccountLinkingProps, 'link' | 'isOffline' | 'linkWithGoogle'>) {
  return (
    <div className="provisioning-account-input-group">
      <p className="provisioning-note">
        <Localized id="auth-setup-google-desc">
          <span>Sign in, or create an account automatically if you are new.</span>
        </Localized>
      </p>
      <Button
        variant="primary"
        type="button"
        data-testid="provision-google-button"
        onClick={() => void linkWithGoogle()}
        disabled={link.kind === 'linking' || isOffline}
      >
        <Localized id="setup-account-google">Continue with Google</Localized>
      </Button>
      {link.kind === 'linking' && (
        <p className="provisioning-note" role="status">
          <Localized id="setup-account-waiting">Waiting for your browser…</Localized>
        </p>
      )}
      {link.kind === 'failed' && (
        <p className="provisioning-field-error" role="alert" data-testid="provision-google-error">
          <Localized id={link.messageKey}>
            <span>Could not sign in with Google. Please try again.</span>
          </Localized>
        </p>
      )}
    </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EmailSendRow(props: Pick<AccountLinkingProps, 'l10n' | 'email' | 'setEmail' | 'code' | 'setCode' | 'emailState' | 'setEmailState' | 'codeSent' | 'sendCode' | 'verifyCode' | 'linkingBusy' | 'isOffline'>) {
  const { l10n, email, setEmail, emailState, setEmailState, sendCode, linkingBusy, isOffline } = props;
  return (
    <>
      {/* Both fields here are labelled by a real <label>, not by a
          bare `placeholder`. A placeholder is not an accessible name — a
          screen reader announced two unlabelled text boxes — and it
          is a false one besides: the browser clears it the moment the
          user types, leaving nothing to say what the field was for. */}
      <div className="provisioning-account-input-row">
        {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- text via Localized span */}
        <label htmlFor="provision-account-email" className="sr-only">
          <Localized id="setup-account-email-label">
            <span>Account email</span>
          </Localized>
        </label>
        <input
          id="provision-account-email"
          type="email"
          placeholder={l10n.getString('setup-account-email')}
          value={email}
          disabled={linkingBusy || emailState === 'verified' || isOffline}
          onChange={(e) => {
            setEmail(e.target.value);
            if (emailState === 'sendFailed' || emailState === 'verifyFailed' || emailState === 'sent') setEmailState('idle');
          }}
          autoComplete="email"
        />
        <Button
          variant="primary"
          type="button"
          onClick={() => void sendCode()}
          disabled={linkingBusy || email.trim() === '' || emailState === 'verified' || isOffline}
        >
          <Localized id="setup-account-send">Email me a code</Localized>
        </Button>
      </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EmailVerifyRow(props: Pick<AccountLinkingProps, 'l10n' | 'email' | 'setEmail' | 'code' | 'setCode' | 'emailState' | 'setEmailState' | 'codeSent' | 'sendCode' | 'verifyCode' | 'linkingBusy' | 'isOffline'>) {
  const { l10n, code, setCode, emailState, setEmailState, codeSent, verifyCode, linkingBusy, isOffline } = props;
  return (
    <>
      {(emailState === 'sent' || ((emailState === 'verifyFailed') && codeSent)) && (
        <div className="provisioning-account-input-row" style={{ marginTop: 'var(--space-2)' }}>
          {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- text via Localized span */}
          <label htmlFor="provision-account-code" className="sr-only">
            <Localized id="setup-account-code-label">
              <span>Verification code</span>
            </Localized>
          </label>
          <input
            id="provision-account-code"
            inputMode="numeric"
            placeholder={l10n.getString('setup-account-code')}
            value={code}
            disabled={linkingBusy || isOffline}
            onChange={(e) => {
              setCode(e.target.value);
              if (emailState === 'verifyFailed') setEmailState('sent');
            }}
            autoComplete="one-time-code"
          />
          <Button
            variant="primary"
            type="button"
            onClick={() => void verifyCode()}
            disabled={linkingBusy || code.trim() === '' || isOffline}
          >
            <Localized id="setup-account-verify">Verify</Localized>
          </Button>
        </div>
      )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EmailCodeStatus(props: Pick<AccountLinkingProps, 'l10n' | 'email' | 'setEmail' | 'code' | 'setCode' | 'emailState' | 'setEmailState' | 'codeSent' | 'sendCode' | 'verifyCode' | 'linkingBusy' | 'isOffline'>) {
  const { emailState } = props;
  return (
    <>
      {emailState === 'sending' && (
        <p className="provisioning-note" role="status">
          <Localized id="setup-account-sending">Sending the code…</Localized>
        </p>
      )}
      {emailState === 'verifying' && (
        <p className="provisioning-note" role="status">
          <Localized id="setup-account-verifying">Checking the code…</Localized>
        </p>
      )}
      {/* The failures render HERE, under the fields they belong to.
          They used to set the form-wide banner at the top of the
          card, two sections away from the input that failed, and
          both cases shared one sentence — so a rejected code and an
          unreachable mail server read identically. role="alert"
          because these follow a submit the user is waiting on, not
          live keystrokes. */}
      {emailState === 'sendFailed' && (
        <p className="provisioning-field-error" role="alert">
          <Localized id="setup-account-send-failed">
            Could not send the code. Check the address and try again.
          </Localized>
        </p>
      )}
      {emailState === 'verifyFailed' && (
        <p className="provisioning-field-error" role="alert">
          <Localized id="setup-account-verify-failed">
            That code did not work. Check it and try again, or resend.
          </Localized>
        </p>
      )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function EmailCodePanel(props: Pick<AccountLinkingProps, 'l10n' | 'email' | 'setEmail' | 'code' | 'setCode' | 'emailState' | 'setEmailState' | 'codeSent' | 'sendCode' | 'verifyCode' | 'linkingBusy' | 'isOffline'>) {
  return (
    <div className="provisioning-account-input-group">
      <p className="provisioning-note">
        <Localized id="setup-account-tablet">
          Use the code sent to your account email to link this device.
        </Localized>
      </p>
      <EmailSendRow {...props} />
      <EmailVerifyRow {...props} />
      <EmailCodeStatus {...props} />
    </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function DesktopGooglePanel({ link, isOffline, linkWithGoogle }: Pick<AccountLinkingProps, 'link' | 'isOffline' | 'linkWithGoogle'>) {
  return (
  <div className="provisioning-account-input-group">
    <Button
      variant="primary"
      type="button"
      onClick={() => void linkWithGoogle()}
      disabled={link.kind === 'linking' || isOffline}
    >
      <Localized id="setup-account-google">Continue with Google</Localized>
    </Button>
    {link.kind === 'linking' && (
      <p className="provisioning-note" role="status">
        <Localized id="setup-account-waiting">Waiting for your browser…</Localized>
      </p>
    )}
    {/* `link.kind === 'failed'` was written by linkWithGoogle and read
        nowhere: the union member existed, the catch set it, and the
        screen drew the same idle control as the first paint. The only
        signal was the generic banner at the top of the form, so a
        merchant whose Google window was closed early saw a button that
        looked untouched and no reason it had not worked. Same escape as
        the pairing branch above: say what happened, next to the control
        that did it, and offer the retry. */}
    {link.kind === 'failed' && (
      <div className="provisioning-error" role="alert" data-testid="provision-google-error">
        <p style={{ margin: 0 }}>
          {/* Same reason sentence as the tab above: one failure, one explanation. */}
          <Localized id={link.messageKey}>
            Could not link this device. You can try again, or continue without linking.
          </Localized>
        </p>
        <Button variant="secondary" type="button" onClick={() => void linkWithGoogle()}>
          <Localized id="setup-account-retry">Try again</Localized>
        </Button>
      </div>
    )}
  </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TabletLinkContainer(props: AccountLinkingProps) {
  const { l10n, tabletTab, setTabletTab, pairingSession, pairingLoading, pairingExpired, pairingError, loadPairingSession, link, linkWithGoogle, email, setEmail, code, setCode, emailState, setEmailState, codeSent, sendCode, verifyCode, linkingBusy, isOffline } = props;
  return (
  <div className="provisioning-tablet-link-container">
    <div className="provisioning-subtabs" role="tablist">
      <button
        type="button"
        role="tab"
        aria-selected={tabletTab === 'pair'}
        className={`provisioning-subtab ${tabletTab === 'pair' ? 'active' : ''}`}
        onClick={() => {
          setTabletTab('pair');
          if (!pairingSession) void loadPairingSession();
        }}
      >
        <Localized id="setup-tab-pair">QR Pairing</Localized>
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={tabletTab === 'google'}
        className={`provisioning-subtab ${tabletTab === 'google' ? 'active' : ''}`}
        onClick={() => setTabletTab('google')}
      >
        <Localized id="setup-tab-google">Google Sign-in</Localized>
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={tabletTab === 'email'}
        className={`provisioning-subtab ${tabletTab === 'email' ? 'active' : ''}`}
        onClick={() => setTabletTab('email')}
      >
        <Localized id="setup-tab-email">Email Code</Localized>
      </button>
      {/* The third tab here was "Setup Wizard", which set
          #/mobile-setup and handed the merchant to a second wizard
          (MobileWelcomeFlow -> MobileSetupHub). That one made no
          backend calls at all: it called onProvisioned the moment a
          Google account was "selected" or an email "submitted", so
          on a real tablet the shell marked hasCompletedSetup with no
          store, no owner and no PIN. It was retired with the rest of
          features/setup/mobile -- this flow IS the setup wizard, on
          every surface. */}
    </div>
        {tabletTab === 'pair' ? (
          <PairingView pairingError={pairingError} pairingLoading={pairingLoading} pairingExpired={pairingExpired} pairingSession={pairingSession} loadPairingSession={loadPairingSession} />
        ) : tabletTab === 'google' ? (
          <TabletGooglePanel link={link} isOffline={isOffline} linkWithGoogle={linkWithGoogle} />
        ) : (
          <EmailCodePanel l10n={l10n} email={email} setEmail={setEmail} code={code} setCode={setCode} emailState={emailState} setEmailState={setEmailState} codeSent={codeSent} sendCode={sendCode} verifyCode={verifyCode} linkingBusy={linkingBusy} isOffline={isOffline} />
        )}
      </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function AccountLinkingStep(props: AccountLinkingProps) {
  const { activeStep, provisionMode, setProvisionMode, isOffline, isLinked, linkedAccount, link, linkWithGoogle } = props;
  return (
    <>
    {/* Step 2: Account Linking (Shown only for Mode 2: Linked) */}
    {activeStep === 0 && provisionMode === 'linked' && (
      <section className="provisioning-account-box" aria-labelledby="provision-account-heading" id="provision-account-box">
        <h2 id="provision-account-heading" style={{ fontSize: 'var(--text-base)', fontWeight: 'var(--font-weight-medium)', margin: 0 }}>
          <Localized id="setup-provision-account-section">kasir.mu Account</Localized>
        </h2>
        <p className="provisioning-account-hint">
          <Localized id="setup-provision-account-hint">
            Connect your device to your free account to enable automatic sync and license protection.
          </Localized>
        </p>
        {/* The QR route's precondition, stated before the merchant hits
            it. "Scan this QR code with your phone" reads as universal;
            it is not — it needs a phone already signed in to the account,
            which a merchant setting up one terminal alone does not have.
            QR stays available; this says what it costs before the tap.

            Its OWN paragraph rather than a second sentence in the one above,
            because the message has to be plain FTL text: a value that is
            only a placeable is dropped by the parser, so the id resolves to
            nothing at runtime and the merchant reads the component's English
            fallback on every device. Caught on hardware 2026-10-01 — the key
            was in both bundles and in the built asset, and the only symptom
            was one console warning. */}
        <p className="provisioning-account-hint">
          <Localized id="setup-account-pair-requirement">
            <span>QR pairing needs a second phone signed in to your account.</span>
          </Localized>
        </p>

        {/* Offline, on the linked path. The warning alone was a DEAD END
            in effect: it said the account cannot be created or linked right
            now, and every control that could change that was disabled —
            Google, both tablet routes, the send and verify buttons. What
            offline cannot do is block SETUP (`provision_device` is local
            SQLite; see the module doc above), and the local mode below is a
            one-click route to it. So the warning carries the way out, rather
            than only the reason the way in is shut. */}
            <OfflineLinkWarning isOffline={isOffline} provisionMode={provisionMode} setProvisionMode={setProvisionMode} />

            {isLinked ? (
              <div className="provisioning-account-linked" role="status">
                <span aria-hidden="true">✓</span>
                <span>
                  <Localized id="setup-account-linked" vars={{ email: linkedAccount?.email ?? '' }}>
                    {'Linked to { $email }.'}
                  </Localized>
                </span>
              </div>
            ) : isTabletShell() ? (
              <TabletLinkContainer {...props} />
            ) : (
              <DesktopGooglePanel link={link} isOffline={isOffline} linkWithGoogle={linkWithGoogle} />
            )}
          </section>
        )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function StoreStep({ activeStep, storeType, setStoreType, taxPreset, setTaxPreset, seedSampleProducts, setSeedSampleProducts }: { activeStep: number; storeType: Preset | null; setStoreType: Dispatch<SetStateAction<Preset | null>>; taxPreset: TaxPreset; setTaxPreset: Dispatch<SetStateAction<TaxPreset>>; seedSampleProducts: boolean; setSeedSampleProducts: Dispatch<SetStateAction<boolean>> }) {
  return (
    <>
    {activeStep === 1 && (
    <div className="provisioning-step-enter" key="step-1">
    <fieldset className="provisioning-fieldset">
      <legend>
        <Localized id="setup-provision-store-type">
          <span>What kind of shop is this?</span>
        </Localized>
      </legend>
      <div className="provisioning-store-types">
        {STORE_TYPES.map((t) => (
          <button
            key={t.value}
            type="button"
            className={`provisioning-store-type${storeType === t.value ? ' is-selected' : ''}`}
            aria-pressed={storeType === t.value}
            id={`provision-store-type-${t.value}`}
            data-testid={"store-type-" + t.value}
            onClick={() => setStoreType(t.value)}
          >
            <span aria-hidden="true">{t.emoji}</span>
            <Localized id={t.labelId}>
              <strong>{STORE_TYPE_FALLBACK[t.value]!.label}</strong>
            </Localized>
            <Localized id={t.blurbId}>
              <small>{STORE_TYPE_FALLBACK[t.value]!.blurb}</small>
            </Localized>
          </button>
        ))}
      </div>
    </fieldset>

    <fieldset className="provisioning-fieldset" style={{ marginTop: 'var(--space-4)' }}>
      <legend>
        <Localized id="setup-provision-tax-preset">
          <span>Tax Preset</span>
        </Localized>
      </legend>
      <div className="provisioning-tax-presets" role="radiogroup">
        {TAX_PRESETS.map((p) => (
          <button
            key={p.value}
            type="button"
            className={`provisioning-tax-preset${taxPreset === p.value ? ' is-selected' : ''}`}
            aria-pressed={taxPreset === p.value}
            id={`provision-tax-preset-${p.value}`}
            data-testid={`tax-preset-${p.value}`}
            onClick={() => setTaxPreset(p.value)}
          >
            <Localized id={p.labelId}>
              <strong>{p.fallbackLabel}</strong>
            </Localized>
            <Localized id={p.descId}>
              <small>{p.fallbackDesc}</small>
            </Localized>
          </button>
        ))}
      </div>
    </fieldset>

    <div className="provisioning-seed-toggle" style={{ marginTop: 'var(--space-4)' }}>
      {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- text via Localized span */}
      <label className="provisioning-checkbox-label" htmlFor="provision-seed-sample-products">
        <input
          id="provision-seed-sample-products"
          type="checkbox"
          checked={seedSampleProducts}
          onChange={(e) => setSeedSampleProducts(e.target.checked)}
          data-testid="provision-seed-sample-products"
        />
        <Localized id="setup-provision-seed-catalog">
          <span>Seed 5 sample products to get started</span>
        </Localized>
      </label>
    </div>
    </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function OwnerStep({ activeStep, locationName, setLocationName, ownerName, setOwnerName, ownerUsername, setOwnerUsername, pin, setPin, confirmPin, setConfirmPin, pinError }: { activeStep: number; locationName: string; setLocationName: Dispatch<SetStateAction<string>>; ownerName: string; setOwnerName: Dispatch<SetStateAction<string>>; ownerUsername: string; setOwnerUsername: Dispatch<SetStateAction<string>>; pin: string; setPin: Dispatch<SetStateAction<string>>; confirmPin: string; setConfirmPin: Dispatch<SetStateAction<string>>; pinError: string | null }) {
  return (
    <>
    {activeStep === 2 && (
    <div className="provisioning-step-enter" key="step-2">
    <div className="provisioning-field">
      {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- text via Localized span */}
      <label htmlFor="provision-location-name">
        <Localized id="setup-provision-location-label">
          <span>Shop name</span>
        </Localized>
      </label>
      <input
        id="provision-location-name"
        value={locationName}
        onChange={(e) => setLocationName(e.target.value)}
        autoComplete="organization"
      />
    </div>

    <div className="provisioning-field">
      {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- text via Localized span */}
      <label htmlFor="provision-owner-name">
        <Localized id="setup-provision-owner-name-label">
          <span>Your name</span>
        </Localized>
      </label>
      <input
        id="provision-owner-name"
        value={ownerName}
        onChange={(e) => setOwnerName(e.target.value)}
        autoComplete="name"
      />
    </div>

    <div className="provisioning-field">
      {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- text via Localized span */}
      <label htmlFor="provision-owner-username">
        <Localized id="setup-provision-owner-username-label">
          <span>Login name</span>
        </Localized>
      </label>
      <input
        id="provision-owner-username"
        value={ownerUsername}
        onChange={(e) => setOwnerUsername(e.target.value)}
        autoComplete="username"
      />
    </div>

    <div className="provisioning-field">
      {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- text via Localized span */}
      <label htmlFor="provision-pin">
        <Localized id="setup-provision-pin-label">
          <span>PIN (at least 4 digits)</span>
        </Localized>
      </label>
      <input
        id="provision-pin"
        type="password"
        inputMode="numeric"
        value={pin}
        onChange={(e) => setPin(e.target.value.replace(/\D/g, '').slice(0, 8))}
        autoComplete="new-password"
      />
    </div>

    <div className="provisioning-field">
      {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- text via Localized span */}
      <label htmlFor="provision-pin-confirm">
        <Localized id="setup-provision-pin-confirm-label">
          <span>Confirm PIN</span>
        </Localized>
      </label>
      <input
        id="provision-pin-confirm"
        type="password"
        inputMode="numeric"
        value={confirmPin}
        onChange={(e) => setConfirmPin(e.target.value.replace(/\D/g, '').slice(0, 8))}
        autoComplete="new-password"
        aria-invalid={pinError ? true : undefined}
        aria-describedby={pinError ? 'provision-pin-error' : undefined}
      />
      {pinError && (
        /* role="status" rather than "alert": the message follows the user's
           own keystrokes, so it is announced politely rather than
           interrupting what they are still typing. */
        <p className="provisioning-field-error" id="provision-pin-error" role="status">
          {pinError}
        </p>
      )}
    </div>
    </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SubmitGateMessages({ submitError, activeStep, lastStep, submitBlockers, focusField }: { submitError: string | null; activeStep: number; lastStep: number; submitBlockers: SubmitBlocker[]; focusField: (id: string) => void }) {
  return (
    <>
    {/* Above the button, in the same gap the user is already looking at.
        `role="alert"` because this follows a submit they are waiting on. */}
    {submitError && (
      <div className="provisioning-error" role="alert" data-testid="provision-submit-error">
        {submitError}
      </div>
    )}

    {/* The submit gate, named. `role="status"` rather than "alert": this
        REFLECTS the merchant's own progress and updates on every keystroke,
        so it must be announced politely — an interrupting alert on each
        character would talk over what they are typing. It sits beside the
        button it explains, which is the one control on this card they are
        guaranteed to be looking at. */}
    {activeStep === lastStep && submitBlockers.length > 0 && (
      <div className="provisioning-submit-blockers" role="status" data-testid="provision-submit-blockers">
        <Localized id="setup-provision-gate-heading">
          <p className="provisioning-submit-blockers-heading">
            Still needed before you can finish setup:
          </p>
        </Localized>
        <ul className="provisioning-submit-blockers-list">
          {submitBlockers.map((b) => (
            <li key={b.id}>
              <button
                type="button"
                className="provisioning-submit-blocker-link"
                onClick={() => focusField(b.focusId)}
              >
                <Localized id={b.labelId}>
                  <span>{b.fallback}</span>
                </Localized>
              </button>
            </li>
          ))}
        </ul>
      </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ProvisioningNav({ activeStep, lastStep, busy, goBack, goNext, stepDone, canSubmit }: { activeStep: number; lastStep: number; busy: boolean; goBack: () => void; goNext: () => void; stepDone: boolean[]; canSubmit: boolean }) {
  return (
    <>
    {/* Navigation. Next is disabled until the step it would leave is
        complete, so the merchant cannot advance past a gap and then hunt for
        it; Back is disabled on the first step, which is the only place there
        is nothing to go back to. The submit only exists on the last step —
        on the earlier ones the primary action is Next, and a "Finish setup"
        button that cannot be pressed yet is a promise the screen cannot keep. */}
    <div className="provisioning-nav" data-testid="provisioning-nav">
      <Button
        variant="secondary"
        type="button"
        onClick={goBack}
        disabled={activeStep === 0 || busy}
        data-testid="provision-step-back"
      >
        <Localized id="setup-provision-step-back">
          <span>Back</span>
        </Localized>
      </Button>
      {activeStep < lastStep ? (
        <Button
          type="button"
          onClick={goNext}
          disabled={!stepDone[activeStep]}
          data-testid="provision-step-next"
        >
          <Localized id="setup-provision-step-next">
            <span>Next</span>
          </Localized>
        </Button>
      ) : (
        <Button size="lg" type="submit" disabled={!canSubmit || busy} data-testid="provision-submit">
          <Localized id="setup-provision-submit">
            <span>Finish setup</span>
          </Localized>
        </Button>
      )}
    </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ProvisioningFooter({ appVersion, appBuildId }: { appVersion: string; appBuildId: string }) {
  return (
    <>
    {/* The locale the terminal is being provisioned WITH, stated before the
        submit rather than discovered afterwards. `provisionDevice` has
        always sent currency and timezone; until now the merchant was told
        neither. Not an input — a disclosure, because a wrong guess found out
        after the first sale is a merchant's problem to undo. */}
    <p className="provisioning-locale-note" data-testid="provisioning-locale-note">
      <Localized id="setup-provision-locale-note" vars={{ currency: PROVISION_CURRENCY, timezone: PROVISION_TIMEZONE }}>
        {'Set up in { $currency } ({ $timezone }). You can change this later in Settings.'}
      </Localized>
    </p>

    {/* Version and IP, matching every other setup and auth surface
        (StaffLoginScreen, LicenseActivationScreen). The footer was already
        invented and agreed on; this flow is the one screen that omitted it,
        so a merchant told their terminal's version on the next screen read a
        different one here. Not localized: it is a version string and a legal
        line, and every sibling surface renders it identically. */}
    <p className="provisioning-footer" data-testid="provisioning-footer">
      {`${formatDisplayVersion(appVersion, null, appBuildId)} • kasir.mu © 2026 All rights reserved.`}
    </p>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export default function ProvisioningFlow({ onProvisioned }: ProvisioningFlowProps) {
  const { l10n } = useLocalization();
  // Real version + stamped commit. This footer was added to MATCH the other
  // surfaces, whose strings were themselves hardcoded -- so all of them could
  // drift from the app together. See src/build-id.ts.
  const { currentVersion: appVersion, buildId: appBuildId } = useVersionStatus();
  const { addToast } = useToast();
  const { refresh: refreshSubscription } = useSubscription();
  // 'linked' is the DEFAULT, not merely an offered choice: the free plan attaches
  // to a kasir.mu account (Google or an emailed code), so a fresh terminal signs
  // up before it opens a register. The 'local' mode stays reachable — a merchant
  // with no connection needs a way to provision at all — but it is now the
  // deliberate exception rather than the path of least resistance.
  const [provisionMode, setProvisionMode] = useState<ProvisioningMode>('linked');
  const [isOffline, setIsOffline] = useState(() => (typeof navigator !== 'undefined' ? !navigator.onLine : false));
  const [storeType, setStoreType] = useState<Preset | null>(null);
  const [taxPreset, setTaxPreset] = useState<TaxPreset>('ppn11');
  const [seedSampleProducts, setSeedSampleProducts] = useState(true);
  const [locationName, setLocationName] = useState('');
  const [ownerName, setOwnerName] = useState('');
  const [ownerUsername, setOwnerUsername] = useState('');
  const [pin, setPin] = useState('');
  const [confirmPin, setConfirmPin] = useState('');
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  /**
   * A failure from the submit itself, rendered BESIDE the submit button rather
   * than in the banner at the top of the card.
   *
   * Measured on the desktop POS viewport (1366x768, ui/e2e/playwright.config.ts):
   * the card is 1460px, so reaching the button means scrolling ~250px down. A
   * failed submit then rendered its message at the top of the card, at
   * `errTop: -87` — 87px ABOVE the viewport. The merchant clicked "Finish setup",
   * it failed, and the screen showed nothing at all. The message has to appear
   * where the user is looking, which is the button they just pressed.
   */
  const [submitError, setSubmitError] = useState<string | null>(null);

  useEffect(() => {
    const handleOnline = () => setIsOffline(false);
    const handleOffline = () => setIsOffline(true);
    window.addEventListener('online', handleOnline);
    window.addEventListener('offline', handleOffline);
    return () => {
      window.removeEventListener('online', handleOnline);
      window.removeEventListener('offline', handleOffline);
    };
  }, []);

  // Account linking state
  const [linkedAccount, setLinkedAccount] = useState<LinkedAccountDto | null>(null);
  const [link, setLink] = useState<LinkState>({ kind: 'idle' });
  const [email, setEmail] = useState('');
  const [code, setCode] = useState('');
  const [emailState, setEmailState] = useState<EmailState>('idle');
  const [codeSent, setCodeSent] = useState(false);

  // Tablet pairing state.
  //
  // 'pair' is the HERO on tablets (Option 3): QR pairing offers an instant scan
  // affordance with a phone. Direct Google Login is unblocked as a first-class tab,
  // and Email Code remains the fallback for solo merchants.
  const [tabletTab, setTabletTab] = useState<TabletTab>('pair');
  const [pairingSession, setPairingSession] = useState<PairingSessionStart | null>(null);
  const [pairingLoading, setPairingLoading] = useState(false);
  const [pairingExpired, setPairingExpired] = useState(false);
  const [pairingError, setPairingError] = useState<string | null>(null);

  const loadPairingSession = useCallback(async () => {
    setPairingLoading(true);
    setPairingExpired(false);
    setPairingError(null);
    try {
      const session = await startDevicePairing(isTabletShell() ? 'Tablet POS' : 'Desktop POS');
      setPairingSession(session);
    } catch (err: unknown) {
      setPairingError(l10nErrorMessage(err, l10n, 'setup-account-failed'));
    } finally {
      setPairingLoading(false);
    }
  }, [l10n]);

  useEffect(() => {
    if (provisionMode === 'linked' && tabletTab === 'pair' && !pairingSession && !pairingLoading && !pairingError && !linkedAccount) {
      void loadPairingSession();
    }
  }, [provisionMode, tabletTab, pairingSession, pairingLoading, pairingError, linkedAccount, loadPairingSession]);

  useEffect(() => {
    if (provisionMode !== 'linked' || tabletTab !== 'pair' || !pairingSession || pairingExpired || linkedAccount) return;

    const interval = setInterval(async () => {
      if (isPairingSessionExpired(pairingSession)) {
        {
          setPairingExpired(true);
          // Mint the replacement IMMEDIATELY rather than waiting for a press.
          //
          // The expiry message used to be the only signal: the QR the merchant
          // had already photographed or scanned was dead, and the merchant was
          // told so 15 minutes after they walked away from the screen — they
          // come back, find "Pairing code expired", and have to find and press
          // "Refresh Code". Nothing at all appeared until the next 3s tick, so
          // the very first reaction (scan the code again, because it used to
          // work) failed for reasons nobody could see.
          //
          // A fresh session replaces the dead one in place: the view re-renders
          // with a new QR and a new code badge, and the merchant's next scan
          // works. If the refresh itself fails, `loadPairingSession` sets
          // `pairingError` and the error branch offers "Refresh Code" by hand —
          // so the automatic path never removes the manual escape.
          void loadPairingSession();
          return;
        }
      }

      try {
        const resp = await pollDevicePairing(pairingSession.poll_token);
        if (resp.status === 'claimed') {
          const linked = linkedAccountFromPairing(resp);
          setLinkedAccount(linked);
          // Re-read entitlements the moment the link claims. Until 2026-10-15 this
          // branch set `linkedAccount` and toasted success WITHOUT refreshing the
          // subscription, so a paired device kept whatever capability state it had
          // before pairing -- and because pairing writes no `tenant_subscription`
          // row of its own, that state was the fail-closed `unavailable` default.
          // The operator saw three symptoms from one cause: 'This terminal has no
          // active licence' on home, the raw `invalid subscription signature` on
          // restaurant-pos, and 'Could not start the session for this workspace'
          // when the blocked login left the picker ticket unusable.
          //
          // A fresh read is the honest fix: ask the backend what this device is
          // entitled to NOW rather than trusting a value cached before the link
          // existed. `refresh()` is idempotent and fail-closed, so a read that
          // still finds no row leaves the operator in the same honest locked
          // state instead of appearing activated.
          refreshSubscription();
          addToast({ type: 'success', message: l10n.getString('auth-pair-success') });
        }
      } catch (err: unknown) {
        console.warn('Pairing poll error', err);
      }
    }, 3000);

    return () => clearInterval(interval);
  }, [provisionMode, tabletTab, pairingSession, pairingExpired, linkedAccount, addToast, l10n, loadPairingSession, refreshSubscription]);

  const linkingBusy =
    link.kind === 'linking' || emailState === 'sending' || emailState === 'verifying';

  const linkWithGoogle = async () => {
    setLink({ kind: 'linking' });
    setErrorMsg(null);
    try {
      const account = await linkDeviceGoogle();
      setLink({ kind: 'linked', account });
      setLinkedAccount(account);
    } catch (err) {
      console.error('[ProvisioningFlow] linkWithGoogle failed:', err);
      // No `setErrorMsg` here: the failure is rendered inline, beside the
      // control that caused it, by the `link.kind === 'failed'` branch below.
      // Setting both drew the same sentence twice on one screen — once in the
      // form-wide banner at the top, once next to the button.
      setLink({ kind: 'failed', messageKey: linkFailedMessageKey(err) });
    }
  };

  const sendCode = async () => {
    setEmailState('sending');
    setErrorMsg(null);
    try {
      await requestDeviceLinkCode(email);
      setCodeSent(true);
      setEmailState('sent');
    } catch {
      // No `setErrorMsg`: the message belongs beside the field that produced it,
      // which is where the sendFailed branch below puts it.
      setEmailState('sendFailed');
    }
  };

  const verifyCode = async () => {
    setEmailState('verifying');
    setErrorMsg(null);
    try {
      const account = await consumeDeviceLinkCode(code);
      const linked: LinkedAccountDto = {
        tenantId: account.tenantId,
        provider: 'email',
        email: account.email,
        terminal: account.terminal,
      };
      setLinkedAccount(linked);
      setEmailState('verified');
    } catch {
      setEmailState('verifyFailed');
    }
  };

  const isLinked = linkedAccount !== null;

  // ── Inline PIN validation ──────────────────────────────────────────
  //
  // `canSubmit` disables the button on a short or mismatched PIN, which leaves
  // the merchant with a dead control and no reason for it. These two messages
  // name the problem instead. Each is gated on the user having typed enough to
  // HAVE the problem — a "PINs do not match" on first paint, before the confirm
  // field is touched, reads as an accusation rather than help.
  const gate: ProvisioningGateInput = {
    provisionMode, isLinked, storeType, locationName, ownerName, ownerUsername, pin, confirmPin,
  };
  const pinKey = pinErrorKey(pin, confirmPin);
  const pinError = pinKey ? l10n.getString(pinKey) : null;
  const canSubmit = canSubmitProvisioning(gate);
  const submitBlockers = submitBlockersFor(gate);
  /**
   * Move the merchant to the control that must change.
   *
   * `scrollIntoView` is feature-detected rather than called straight: jsdom does
   * not implement it, and a focus helper that throws where it is not supported
   * would take the test environment (and any embedded webview without it) down
   * with it. `focus()` is what actually matters for a keyboard or screen-reader
   * user — the scroll only decides whether they can see where they landed.
   */
  const focusField = useCallback((id: string) => {
    const el = document.getElementById(id);
    if (!el) return;
    if (typeof el.scrollIntoView === 'function') {
      el.scrollIntoView({ block: 'center' });
    }
    el.focus();
  }, []);

  // ── Progress rail ──────────────────────────────────────────────────
  //
  // The three steps ARE the three groups the form already gates submission on,
  // derived from the same values as `canSubmit` rather than from a second state
  // machine that could disagree with it. Measured on a 1366px tablet: the card
  // is 1423px tall, so the submit button and the last two fields start BELOW the
  // fold. Without a rail the merchant sees a long form with no idea how much is
  // left, and no signal that anything is still required off-screen.
  //
  // Step 1 has no field of its own — it is the mode choice — and on the default
  // 'linked' mode it completes only once an account is actually linked. That is
  // deliberate: the step is "is this terminal attached to an account", which the
  // mode alone does not answer.
  /**
   * Which of the three steps the wizard is SHOWING.
   *
   * This is navigation, not the completion meter beside it: the rail's ticks
   * stay derived from `stepDone`, and this is the one the merchant moves with
   * Back/Next. They were one state before, which is why "go back and change an
   * answer" and "this step is finished" could not be expressed at once — the
   * rail could not show a step as complete unless it was also the open one.
   */
  const [activeStep, setActiveStep] = useState(0);
  const lastStep = STEPS.length - 1;

  const stepDone = stepDoneFor(gate);

  /**
   * Whether the rail may jump straight to step `i`.
   *
   * Backwards is always allowed from the step you are on; forwards is allowed
   * only once every step before the target is complete. Without the forward
   * guard a dot would be a way around the Next gate, and a merchant could reach
   * the submit with a gap they were never shown.
   */
  // Not a useCallback: `stepDone` is rebuilt every render, so a memo would
  // either churn every render or need its own useMemo wrapper for no gain —
  // this is only read during render.
  const canJumpTo = (i: number) => i === activeStep || stepDone.slice(0, i).every(Boolean);

  // ── Step navigation ────────────────────────────────────────────────
  //
  // The card used to show every section at once and COLLAPSE the ones past the
  // current step. Measured on the desktop POS viewport (1366x768, the terminal
  // this ships to): the card is 1423px, so the submit button and the last two
  // fields started below the fold, and the only signal that anything remained
  // was the rail at the very top.
  //
  // It now shows ONE step at a time. The panels stay MOUNTED rather than being
  // unmounted: half-typed values survive a trip back, and `canSubmit` reads
  // every field regardless of which panel is open. `hidden` is the mechanism
  // for the same reason — it removes the panel from the layout and from the
  // accessibility tree while leaving the form's state exactly as it was.
  const goBack = useCallback(() => setActiveStep((s) => Math.max(0, s - 1)), []);
  const goNext = useCallback(() => setActiveStep((s) => Math.min(lastStep, s + 1)), [lastStep]);

  const handleSubmit = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      // RE-ENTRY GUARD. The submit button is disabled while busy, but this
      // handler is also the form's `onSubmit` — pressing Enter in a field submits
      // it directly and never consults the button. Without this, two submits ran
      // `provisionDevice` twice, which CREATES the device, the location and the OWNER
      // ACCOUNT in one call (:1558-1561). This is the one-shot first-run operation, so a
      // duplicate either creates two of each or fails on the owner's uniqueness — and the
      // merchant is at the first-run screen either way.
      //
      // Fourth instance of the round-60 mechanism (table Save, Reserve, EDC terminal).
      if (busy) return;
      setErrorMsg(null);
      setSubmitError(null);
      if (provisionMode === 'linked' && !isLinked) {
        setErrorMsg(l10n.getString('setup-provision-account-required'));
        return;
      }
      if (!canSubmit || !storeType) return;

      setBusy(true);
      try {
        const terminalId = await getDeviceId();
        // The store type IS the answer to "which features does this terminal
        // start with" (ADR #56 §2.3: the preset is *evaluated, not
        // interrogated*). Resolve it here — this flow is the one that asks the
        // question, which is where `ProvisionDeviceArgs::preset`'s doc places the
        // derivation. The list comes from core rather than a local copy, so the
        // two cannot drift.
        //
        // An unknown preset resolves to `[]` rather than failing the submit: a
        // build that does not know a store type must not strand the merchant at
        // the first-run screen, which is the same degradation
        // `write_provisioning_settings` applies to an unknown feature key.
        const features = await getPresetFeatures(storeType)
          .then((r) => r.features)
          .catch(() => []);
        await provisionDevice(provisionDeviceArgs({
          terminalId, locationName, ownerUsername, ownerName, pin, storeType, features,
          provisionMode, linkedAccount, taxPreset, seedSampleProducts,
        }));
        addToast({
          type: 'success',
          message: l10n.getString('setup-provision-success'),
        });
        rememberRecentCashier(ownerUsername, ownerName);
        refreshSubscription();
        onProvisioned();
      } catch (err: unknown) {
        // Beside the button, not in the top banner — see `submitError` above.
        setSubmitError(l10nErrorMessage(err, l10n, 'setup-provision-error'));
      } finally {
        setBusy(false);
      }
    },
    [
      busy,
      addToast,
      canSubmit,
      isLinked,
      l10n,
      linkedAccount,
      locationName,
      onProvisioned,
      ownerName,
      ownerUsername,
      pin,
      provisionMode,
      refreshSubscription,
      seedSampleProducts,
      storeType,
      taxPreset,
    ],
  );
  return (
    <div className="provisioning-container" data-testid="provisioning-flow">
      <form className="provisioning-card" onSubmit={handleSubmit}>
        <ProvisioningHeader l10n={l10n} stepDone={stepDone} activeStep={activeStep} setActiveStep={setActiveStep} canJumpTo={canJumpTo} />
        {errorMsg && (
          <div className="provisioning-error" role="alert">
            {errorMsg}
          </div>
        )}
        <ModeSelectionStep activeStep={activeStep} provisionMode={provisionMode} setProvisionMode={setProvisionMode} />
        <AccountLinkingStep
          l10n={l10n} activeStep={activeStep} provisionMode={provisionMode} setProvisionMode={setProvisionMode}
          isOffline={isOffline} isLinked={isLinked} linkedAccount={linkedAccount}
          tabletTab={tabletTab} setTabletTab={setTabletTab}
          pairingSession={pairingSession} pairingLoading={pairingLoading} pairingExpired={pairingExpired}
          pairingError={pairingError} loadPairingSession={loadPairingSession}
          link={link} linkWithGoogle={linkWithGoogle}
          email={email} setEmail={setEmail} code={code} setCode={setCode}
          emailState={emailState} setEmailState={setEmailState} codeSent={codeSent}
          sendCode={sendCode} verifyCode={verifyCode} linkingBusy={linkingBusy}
        />
        <StoreStep activeStep={activeStep} storeType={storeType} setStoreType={setStoreType} taxPreset={taxPreset} setTaxPreset={setTaxPreset} seedSampleProducts={seedSampleProducts} setSeedSampleProducts={setSeedSampleProducts} />
        <OwnerStep activeStep={activeStep} locationName={locationName} setLocationName={setLocationName} ownerName={ownerName} setOwnerName={setOwnerName} ownerUsername={ownerUsername} setOwnerUsername={setOwnerUsername} pin={pin} setPin={setPin} confirmPin={confirmPin} setConfirmPin={setConfirmPin} pinError={pinError} />
        <SubmitGateMessages submitError={submitError} activeStep={activeStep} lastStep={lastStep} submitBlockers={submitBlockers} focusField={focusField} />
        <ProvisioningNav activeStep={activeStep} lastStep={lastStep} busy={busy} goBack={goBack} goNext={goNext} stepDone={stepDone} canSubmit={canSubmit} />
        <ProvisioningFooter appVersion={appVersion} appBuildId={appBuildId} />
      </form>
    </div>
  );
}
