import { useEffect, useRef, useState } from 'react';
import { t, type Labels } from '../../i18n/labels';
import { fmtDate } from './accountShared';

/** A registered terminal/device from GET /api/v1/web/devices. */
export interface Device {
  /** PocketBase record id — used as the revoke target. */
  id?: string;
  machine_id: string;
  created?: string;
  revoked_at?: string | null;
  status?: string;
}

/** Fetch lifecycle for the device list: loading and failure are distinct
 * states, not the empty list — a failed fetch must say so and offer retry
 * instead of silently showing the hint (or worse, the empty state). */
export type DevicesState = 'loading' | 'error' | 'retrying' | 'ready';

interface Props {
  locale: string;
  /** Strings this section reads; AccountView passes its own map. */
  labels: Labels;
  devices: Device[] | null;
  devicesState: DevicesState;
  onRetryDevices: () => void;
  /** License tier used for the "unlimited" entitlement hint when no live count exists. */
  licenseTierKey?: string;
  revokingId: string | null;
  revokeError: string | null;
  /** machine_id of the last successful revoke; drives the section's status line. */
  revokedMachine: string | null;
  onRevoke: (device: Device) => void;
}

/**
 * Device / terminal management — live count badge, up to 5 most recent
 * registrations, per-row revoke, and the empty-state "terminal slots" hint.
 * Presentational: revoke is a callback so the API + session lifecycle stays
 * in the parent.
 */
export default function AccountDevices({ locale, labels, devices, devicesState, onRetryDevices, licenseTierKey, revokingId, revokeError, revokedMachine, onRevoke }: Props) {
  // Focus recovery. The button the user pressed removes itself — its row now
  // renders "Revoked" — and removing the focused element drops focus on <body>,
  // dumping a keyboard user at the top of the document. MEASURED 2026-09-23 in
  // Chromium: activate Revoke with the keyboard, then read
  // document.activeElement → BODY.
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const revokeButtonRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const focusedFor = useRef<string | null>(null);
  const [confirmingId, setConfirmingId] = useState<string | null>(null);
  // Inline-confirm focus (audit 2026-12-25): opening the confirm replaces the
  // focused Revoke button and focus fell to <body>. Confirm takes focus on
  // open; Cancel returns it to the trigger. Success recovery is the effect
  // above (next Revoke button / heading).
  const confirmButtonRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const returnFocusTo = useRef<string | null>(null);
  useEffect(() => {
    if (confirmingId) confirmButtonRefs.current[confirmingId]?.focus();
    else if (returnFocusTo.current) {
      const target = revokeButtonRefs.current[returnFocusTo.current];
      returnFocusTo.current = null;
      target?.focus();
    }
  }, [confirmingId]);

  useEffect(() => {
    if (!revokedMachine || focusedFor.current === revokedMachine) return;
    // Wait for the list to settle. Until this row renders as revoked its own
    // button is still on screen, so there is a focus target and nothing to
    // recover yet — moving focus then would only re-run once the button goes.
    const pressed = (devices ?? []).find((d) => d.machine_id === revokedMachine);
    if (pressed && !pressed.revoked_at) return;
    focusedFor.current = revokedMachine;
    setConfirmingId((cur) => (pressed && cur === pressed.id ? null : cur));
    // The next terminal still offering Revoke keeps the keyboard where the work
    // is; the section heading is the stable fallback. Focus deliberately does
    // NOT go to the status line: that is a live region, and moving focus into it
    // makes assistive tech read the confirmation twice.
    const next = (devices ?? [])
      .filter((d) => d.id && !d.revoked_at)
      .map((d) => revokeButtonRefs.current[d.id as string])
      .find(Boolean);
    (next ?? headingRef.current)?.focus();
  }, [devices, revokedMachine]);

  return (
    <section className="rounded-xl border border-ink/10 bg-surface/40 p-6 shadow-sm" aria-label={t(labels, 'account.devices')}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2.5">
          {/* tabIndex={-1}: programmatic focus target for the revoke recovery
              above. The ring itself is NOT styled here — the global
              :focus-visible rule is the single owner of the focus indicator
              (keyboard-a11y.test.ts bans a second one), so a keyboard user who
              lands here via Enter sees the one ring this site has. */}
          <h2 ref={headingRef} tabIndex={-1} className="text-lg font-semibold">
            {t(labels, 'account.devices')}
          </h2>
          <span className="rounded-full bg-accent/10 px-2.5 py-0.5 text-xs font-semibold text-link">
            {devices !== null
              ? t(labels, devices.filter((d) => !d.revoked_at).length === 1 ? 'account.terminalCountLiveOne' : 'account.terminalCountLive').replace('{count}', String(devices.filter((d) => !d.revoked_at).length))
              : licenseTierKey === 'pro' || licenseTierKey === 'enterprise' || licenseTierKey === 'premium'
                ? t(labels, 'account.terminalUnlimited')
                : t(labels, 'account.terminalCount')}
          </span>
        </div>
        <a
          href={`/${locale}/pair`}
          className="inline-flex min-h-11 items-center gap-1.5 rounded-md bg-accent px-3 py-1.5 text-xs font-semibold text-on-primary transition hover:opacity-90 shadow-sm"
        >
          <svg className="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <line x1="12" y1="5" x2="12" y2="19" />
            <line x1="5" y1="12" x2="19" y2="12" />
          </svg>
          {t(labels, 'account.registerTerminal')}
        </a>
      </div>
      <p className="mt-1 text-sm text-muted">{t(labels, 'account.devicesHint')}</p>
      {devices === null ? (
        devicesState === 'loading' ? (
          <p className="mt-4 text-sm text-muted" role="status">{t(labels, 'account.devicesLoading')}</p>
        ) : (
          <div className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-danger/30 bg-danger/5 p-3">
            <p className="text-sm text-danger" role="alert">{t(labels, 'account.devicesLoadError')}</p>
            <button
              type="button"
              onClick={() => { if (devicesState !== 'retrying') onRetryDevices(); }}
              aria-disabled={devicesState === 'retrying'}
              aria-busy={devicesState === 'retrying'}
              className={`inline-flex min-h-11 items-center rounded-md border border-ink/15 bg-surface px-3 py-1 text-xs font-semibold text-ink transition hover:bg-ink/5 ${devicesState === 'retrying' ? 'opacity-50' : ''}`}
            >
              {t(labels, 'account.devicesRetry')}
            </button>
          </div>
        )
      ) : devices.length > 0 ? (
        <div className="mt-4 space-y-2">
          {devices.slice(0, 5).map((d) => (
            <div key={d.machine_id} className="rounded-lg border border-ink/10 bg-surface p-3 flex items-center justify-between">
              <div className="flex items-center gap-3 min-w-0">
                <div className="w-8 h-8 rounded-lg bg-ink/5 flex items-center justify-center text-muted flex-shrink-0">
                  <svg className="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                    <rect x="2" y="3" width="20" height="14" rx="2" ry="2" />
                    <line x1="8" y1="21" x2="16" y2="21" />
                    <line x1="12" y1="17" x2="12" y2="21" />
                  </svg>
                </div>
                <div className="min-w-0">
                  <p className="text-sm font-medium text-ink truncate">{d.machine_id}</p>
                  <p className="text-xs text-muted">{d.created ? fmtDate(d.created, locale) : '—'}</p>
                </div>
              </div>
              <div className="flex items-center gap-2 flex-shrink-0 ml-2">
                <span className={`inline-flex items-center rounded-full px-2 py-0.5 text-xs font-medium ${
                  d.revoked_at ? 'bg-danger/15 text-danger' : 'bg-success/15 text-success'
                }`}>
                  {d.revoked_at ? t(labels, 'account.statusRevoked') : t(labels, 'account.statusActive')}
                </span>
                {!d.revoked_at && d.id && confirmingId === d.id && (
                  <>
                    <button type="button" ref={(el) => { if (d.id) confirmButtonRefs.current[d.id] = el; }} onKeyDown={(e) => { if (e.key === 'Escape' && revokingId !== d.id) { e.preventDefault(); returnFocusTo.current = d.id ?? null; setConfirmingId(null); } }} onClick={() => { if (revokingId !== d.id) onRevoke(d); }} aria-disabled={revokingId === d.id} className={`inline-flex min-h-11 items-center rounded border border-danger/40 bg-danger/10 px-2 py-1 text-xs font-semibold text-danger ${revokingId === d.id ? 'opacity-50' : ''}`}>{revokingId === d.id ? '…' : t(labels, 'account.revokeConfirm')}</button>
                    <button type="button" onKeyDown={(e) => { if (e.key === 'Escape' && revokingId !== d.id) { e.preventDefault(); returnFocusTo.current = d.id ?? null; setConfirmingId(null); } }} onClick={() => { if (revokingId !== d.id) { returnFocusTo.current = d.id ?? null; setConfirmingId(null); } }} aria-disabled={revokingId === d.id} className="inline-flex min-h-11 items-center rounded border border-ink/15 bg-surface px-2 py-1 text-xs font-medium text-ink">{t(labels, 'account.cancelAction')}</button>
                  </>
                )}
                {!d.revoked_at && d.id && confirmingId !== d.id && (
                  <button
                    type="button"
                    ref={(el) => {
                      if (d.id) revokeButtonRefs.current[d.id] = el;
                    }}
                    onClick={() => setConfirmingId(d.id ?? null)}
                    disabled={revokingId === d.id}
                    className="inline-flex min-h-11 items-center gap-1 rounded border border-ink/15 bg-surface px-2 py-1 text-xs font-medium text-ink transition hover:bg-ink/5 hover:border-danger/40 disabled:opacity-50"
                  >
                    {revokingId === d.id ? '…' : t(labels, 'account.revokeDevice')}
                  </button>
                )}
              </div>
            </div>
          ))}
          {revokeError && (
            <p className="text-xs text-danger" role="alert">{revokeError}</p>
          )}
          {/* `role="status"` (polite live region): a revoke has no dialog and no
              navigation, so this line is the whole confirmation — it must be
              announced, not just drawn. */}
          {revokedMachine && (
            <p className="text-xs text-success" role="status">
              {t(labels, 'account.deviceRevoked').replace('{machine}', revokedMachine)}
            </p>
          )}
          {devices.length > 5 && (
            <p className="text-xs text-muted text-center pt-1">{t(labels, 'account.moreDevices').replace('{count}', String(devices.length - 5))}</p>
          )}
        </div>
      ) : (
        <div className="mt-4 rounded-lg border border-ink/10 bg-surface p-4 flex items-center justify-between">
          <div className="flex items-center gap-3">
            <div className="w-8 h-8 rounded-lg bg-ink/5 flex items-center justify-center text-muted">
              <svg className="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
                <rect x="2" y="3" width="20" height="14" rx="2" ry="2" />
                <line x1="8" y1="21" x2="16" y2="21" />
                <line x1="12" y1="17" x2="12" y2="21" />
              </svg>
            </div>
            <div>
              <p className="text-sm font-medium text-ink">{t(labels, 'account.terminalSlots')}</p>
              <p className="text-xs text-muted">{t(labels, 'account.unbindHint')}</p>
            </div>
          </div>
          <div className="flex items-center gap-2 flex-shrink-0 ml-2">
            <a
              href={`/${locale}/pair`}
              className="inline-flex min-h-11 items-center rounded-md bg-accent px-3 py-1 text-xs font-semibold text-on-primary transition hover:opacity-90 shadow-sm"
            >
              {t(labels, 'account.registerTerminal')}
            </a>
            <a
              href={`/${locale}/docs/activation`}
              className="inline-flex min-h-11 items-center rounded-md border border-ink/15 bg-surface px-2.5 py-1 text-xs font-medium text-ink transition hover:bg-ink/5"
            >
              {t(labels, 'account.activationGuide')}
            </a>
          </div>
        </div>
      )}
    </section>
  );
}
