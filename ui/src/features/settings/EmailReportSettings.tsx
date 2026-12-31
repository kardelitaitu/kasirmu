/**
 * Email Report Settings — SMTP configuration and test email sending.
 *
 * Renders SMTP host, port, credentials, and from-address fields.
 * Persists via the existing `set_setting` / `get_setting` Tauri
 * commands using the `smtp_config` settings key as JSON.
 */

import { useState, useEffect, useCallback, useRef } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { useToast } from '@/components/Toast';
import { requiredLocalized } from '@/components';
import Tooltip from '@/app/Tooltip';
import { getReportScheduleScoped, saveReportSchedule, type ReportScheduleConfig } from '@/api/email';
import { getSettingScoped, setSettingScoped } from '@/api/settings';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { isTabletShell } from '@/utils/shellKind';

interface SmtpConfigDto {
  host: string;
  port: number;
  username: string | null;
  password: string | null;
  from: string;
  use_tls: boolean;
}

const DEFAULT_SMTP: SmtpConfigDto = {
  host: '',
  port: 587,
  username: null,
  password: null,
  from: '',
  use_tls: true,
};

const SMTP_CONFIG_KEY = 'smtp_config';

/**
 * What the card persists. `password` is OPTIONAL and present only when the
 * operator actually typed into the field — an absent key is the keep signal the
 * backend merge in `crates/kasirmu-export/src/email_report.rs` reads, exactly
 * as `UpdateSyncSettingsArgs::api_key` is for the sync credential
 * (crates/kasirmu-bridge/src/sync.rs:72-74). Sending `password: null` used to mean
 * "clear it" to the whole-blob write, which is how saving this card destroyed a
 * stored SMTP password.
 */
type SmtpSavePayload = Omit<SmtpConfigDto, 'password'> & { password?: string };

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReportScheduleCard({
  schedule,
  scheduleLoading,
  scheduleSaving,
  updateSchedField,
  saveSchedule,
}: {
  schedule: ReportScheduleConfig;
  scheduleLoading: boolean;
  scheduleSaving: boolean;
  updateSchedField: <K extends keyof ReportScheduleConfig>(key: K, value: ReportScheduleConfig[K]) => void;
  saveSchedule: () => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
  {/* ── Report Schedule Configuration ──────────────────────────────────── */}
  <div style={{ height: '1.5rem' }} />
  <Card
    shadow="sm"
    header={
      <h2 className="settings-section-title">
        <Localized id="settings-section-schedule">
          <span>Report Schedule</span>
        </Localized>
      </h2>
    }
  >
    {scheduleLoading ? (
      <div className="settings-loading-inline" style={{ padding: '1rem', textAlign: 'center', color: '#9ca3af' }}>
        <Localized id="settings-schedule-loading">
          <span>Loading schedule…</span>
        </Localized>
      </div>
    ) : (
      <div className="settings-form">
        <p className="settings-hint" style={{ marginBottom: '1rem' }}>
          <Localized id="settings-schedule-description">
            <span>Configure how often scheduled report emails are sent.</span>
          </Localized>
        </p>

        {/* Enabled toggle */}
        <div className="settings-field settings-field--horizontal">
          <span className="settings-label" id="settings-schedule-enabled-label">
            <Localized id="settings-schedule-enabled">
              <span>Enable Scheduled Reports</span>
            </Localized>
          </span>
          <span className="settings-field-input-wrap">
            <label className="settings-toggle" htmlFor="settings-schedule-enabled">
              <span className="sr-only">{requiredLocalized(l10n, 'toggle')}</span>
              <span className="settings-toggle-switch">
                <input
                  id="settings-schedule-enabled"
                  type="checkbox"
                  role="switch"
                  checked={schedule.enabled}
                  aria-checked={schedule.enabled}
                  aria-labelledby="settings-schedule-enabled-label"
                  onChange={(e) => updateSchedField('enabled', e.target.checked)}
                />
                <span className="settings-toggle-slider" />
              </span>
            </label>
          </span>
        </div>

        {/* Cadence / Frequency */}
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-schedule-cadence" className="settings-label">
            {l10n.getString('settings-schedule-cadence')}
          </label>
          <span className="settings-field-input-wrap">
            <select
              id="settings-schedule-cadence"
              className="settings-select"
              value={schedule.cadence}
              onChange={(e) => updateSchedField('cadence', e.target.value)}
              aria-label={l10n.getString('settings-schedule-cadence')}
              style={{ width: '100%', maxWidth: '320px' }}
            >
              <option value="daily">{requiredLocalized(l10n, 'settings-schedule-cadence-daily')}</option>
              <option value="weekly">{requiredLocalized(l10n, 'settings-schedule-cadence-weekly')}</option>
              <option value="monthly">{requiredLocalized(l10n, 'settings-schedule-cadence-monthly')}</option>
            </select>
          </span>
        </div>

        {/* Send time */}
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-schedule-time" className="settings-label">
            {l10n.getString('settings-schedule-time')}
          </label>
          <span className="settings-field-input-wrap">
            <input
              id="settings-schedule-time"
              className="settings-input"
              type="time"
              value={schedule.send_at_time}                    onChange={(e) => updateSchedField('send_at_time', e.target.value)}
              aria-label={l10n.getString('settings-schedule-time')}
              style={{ maxWidth: '160px' }}
            />
          </span>
        </div>

        {/* Timezone */}
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-schedule-tz" className="settings-label">
            {l10n.getString('settings-schedule-timezone')}
          </label>
          <span className="settings-field-input-wrap">
            <input
              id="settings-schedule-tz"
              className="settings-input"
              type="text"
              value={schedule.timezone}                    onChange={(e) => updateSchedField('timezone', e.target.value)}
              placeholder={l10n.getString('settings-schedule-timezone-placeholder')}
              aria-label={l10n.getString('settings-schedule-timezone')}
              style={{ maxWidth: '220px' }}
            />
          </span>
        </div>

        {/* Lookback days */}
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-schedule-lookback" className="settings-label">
            {l10n.getString('settings-schedule-lookback')}
          </label>
          <span className="settings-field-input-wrap">
            <input
              id="settings-schedule-lookback"
              className="settings-input"
              type="number"
              min={1}
              max={365}
              value={schedule.lookback_days}
              onChange={(e) => {
                // Lookback days are whole numbers — ignore fractional input
                // instead of silently truncating it via parseInt.
                const v = Number(e.target.value);
                if (e.target.value === '' || Number.isInteger(v)) {
                  updateSchedField('lookback_days', e.target.value === '' ? 1 : v);
                }
              }}
              aria-label={l10n.getString('settings-schedule-lookback')}
              style={{ maxWidth: '120px' }}
            />
          </span>
        </div>

        {/* Report types */}
        <div className="settings-field settings-field--horizontal" style={{ alignItems: 'flex-start' }}>
          <span className="settings-label">
            <Localized id="settings-schedule-report-types">
              <span>Report Types</span>
            </Localized>
          </span>
          <span className="settings-field-input-wrap">
            <div className="settings-checkbox-group" style={{ display: 'flex', flexDirection: 'column', gap: '0.5rem' }}>
              {([
                ['daily_revenue', 'settings-schedule-report-type-daily-revenue'],
                ['weekly_revenue', 'settings-schedule-report-type-weekly-revenue'],
                ['monthly_revenue', 'settings-schedule-report-type-monthly-revenue'],
                ['top_products', 'settings-schedule-report-type-top-products'],
                ['hourly_heatmap', 'settings-schedule-report-type-hourly-heatmap'],
                ['category_breakdown', 'settings-schedule-report-type-category-breakdown'],
                ['low_stock_alerts', 'settings-schedule-report-type-low-stock-alerts'],
              ] as const).map(([key, i18nKey]) => {
                const localized = requiredLocalized(l10n, i18nKey);
                return (
                  <label key={key} className="settings-checkbox-row" style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', cursor: 'pointer' }}>
                    <input
                      type="checkbox"
                      checked={schedule.report_types.includes(key)}
                      onChange={(e) => {
                        const next = e.target.checked
                          ? [...schedule.report_types, key]
                          : schedule.report_types.filter((r) => r !== key);
                        updateSchedField('report_types', next);
                      }}
                      aria-label={localized}
                    />
                    <span>{localized}</span>
                  </label>
                );
              })}
            </div>
          </span>
        </div>

        {/* Recipients */}
        <div className="settings-field settings-field--horizontal" style={{ alignItems: 'flex-start' }}>
          <span className="settings-label">
            {l10n.getString('settings-schedule-recipients')}
          </span>
          <span className="settings-field-input-wrap">
            <div style={{ display: 'flex', flexDirection: 'column', gap: '0.5rem', width: '100%' }}>
              {schedule.recipients.map((email, i) => (
                <div key={i} style={{ display: 'flex', gap: '0.5rem', alignItems: 'center' }}>
                  <input
                    className="settings-input"
                    type="email"
                    value={email}
                    onChange={(e) => {
                      const next = [...schedule.recipients];
                      next[i] = e.target.value;
                      updateSchedField('recipients', next);
                    }}
                    aria-label={l10n.getString('settings-schedule-recipient-aria', { number: String(i + 1) })}
                    style={{ flex: 1 }}
                  />
                  <button
                    type="button"
                    className="settings-remove-btn"
                    onClick={() => {
                      const next = schedule.recipients.filter((_, j) => j !== i);
                      updateSchedField('recipients', next);
                    }}
                    aria-label={l10n.getString('settings-schedule-recipient-remove-aria', { number: String(i + 1) })}
                    style={{
                      background: 'none',
                      border: '1px solid #d1d5db',
                      borderRadius: '6px',
                      padding: '4px 8px',
                      cursor: 'pointer',
                      color: '#ef4444',
                      fontSize: '0.875rem',
                    }}
                  >
                    ✕
                  </button>
                </div>
              ))}
              <Button
                variant="secondary"
                onClick={() => updateSchedField('recipients', [...schedule.recipients, ''])}
                aria-label={l10n.getString('settings-schedule-recipient-add-aria')}
                style={{ alignSelf: 'flex-start' }}
              >
                <Localized id="settings-schedule-add-recipient">
                  <span>+ Add Recipient</span>
                </Localized>
              </Button>
            </div>
          </span>
        </div>

        {/* Save schedule button */}
        <div className="settings-field settings-field--horizontal" style={{ borderTop: '1px solid #e5e7eb', paddingTop: '1rem', marginTop: '0.5rem' }}>
          <span />
          <span className="settings-field-input-wrap">
            <Button
              variant="primary"
              onClick={saveSchedule}
              loading={scheduleSaving}
              aria-label={l10n.getString('settings-schedule-save-btn')}
            >
              {scheduleSaving ? (
                <span className="btn-spinner" aria-hidden="true" />
              ) : (
                <Localized id="settings-schedule-save-btn">
                  <span>Save Schedule</span>
                </Localized>
              )}
            </Button>
          </span>
        </div>
      </div>
    )}
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SmtpPasswordField({
  config,
  hasStoredPassword,
  passwordTouched,
  setPasswordTouched,
  showPassword,
  setShowPassword,
  updateField,
}: {
  config: SmtpConfigDto;
  hasStoredPassword: boolean;
  passwordTouched: boolean;
  setPasswordTouched: (value: boolean) => void;
  showPassword: boolean;
  setShowPassword: (update: (value: boolean) => boolean) => void;
  updateField: <K extends keyof SmtpConfigDto>(key: K, value: SmtpConfigDto[K]) => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
    {/* SMTP Password */}
    <div className="settings-field settings-field--horizontal">
      <label htmlFor="settings-email-password" className="settings-label">
        {l10n.getString('settings-email-password')}
      </label>
      <span className="settings-field-input-wrap">
        <div className="settings-input-wrap">
          {/* Masked, not empty: when a password is on file the field says so
              with bullets and stays blank until the operator types, which is
              the signal that the save must omit the key. Same shape as
              SyncSection's hasApiKey placeholder (:224-229). */}
          <Localized
            id={hasStoredPassword && !passwordTouched ? 'settings-api-key-masked' : 'settings-email-password-placeholder'}
            attrs={{ placeholder: true }}
          >
            <input
              className="settings-input"
              type={showPassword ? 'text' : 'password'}
              id="settings-email-password"
              // The placeholder is Localized's job: the `id` above plus
              // `attrs={{ placeholder: true }}` already apply it, and reading the
              // same id through getString() here made this file the message's
              // ONLY attribute-less consumer — invisible whenever the masked
              // branch wins, so a rename would leave bullets where a real
              // prompt belonged. It also raced the localized value.
              placeholder={hasStoredPassword && !passwordTouched ? '\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022' : undefined}
              value={config.password ?? ''}
              onChange={(e) => { setPasswordTouched(true); updateField('password', e.target.value || null); }}
              autoComplete="off"
              data-gramm="false"
            />
          </Localized>
          <button
            type="button"
            className="settings-input-toggle"
            onClick={() => setShowPassword((v) => !v)}
            aria-label={l10n.getString(showPassword ? 'settings-email-password-hide' : 'settings-email-password-show')}
            tabIndex={-1}
          >
            {showPassword ? (
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
                <path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94" />
                <path d="M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19" />
                <line x1="1" y1="1" x2="23" y2="23" />
              </svg>
            ) : (
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
                <path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z" />
                <circle cx="12" cy="12" r="3" />
              </svg>
            )}
          </button>
        </div>
      </span>
    </div>
    </>
  );
}

export default function EmailReportSettings() {
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken ?? '';
  // `const userId = useAuth().session?.user_id ?? 'default'` used to sit here. Nothing read it; it
  // existed only to satisfy the useCallback dependency array that has just been dropped, and
  // removing one link exposed the next (the binding, then the import).

  const [config, setConfig] = useState<SmtpConfigDto>(DEFAULT_SMTP);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [sending, setSending] = useState(false);
  /** Synchronous mirrors of the busy flags — see the re-entry guards in the handlers. */
  const savingRef = useRef(false);
  const sendingRef = useRef(false);
  const [saved, setSaved] = useState(false);
  const [showPassword, setShowPassword] = useState(false);
  // The password field is write-only by design: smtp_config is on the backend
  // credential deny list, so getSettingScoped refuses the whole key and no
  // stored secret can be read back into this form. `passwordTouched` is what
  // distinguishes "the operator did not modify the masked field" from "they
  // cleared it"; `hasStoredPassword` is the masked indicator rendered in place
  // of pretending the field is empty (mirror of SyncSection's hasApiKey).
  const [passwordTouched, setPasswordTouched] = useState(false);
  const [hasStoredPassword, setHasStoredPassword] = useState(false);

  // ── Schedule state ────────────────────────────────────────────────
  const [schedule, setSchedule] = useState<ReportScheduleConfig>({
    enabled: false,
    cadence: 'daily',
    report_types: ['daily_revenue', 'top_products'],
    recipients: [],
    send_at_time: '08:00',
    timezone: 'UTC',
    lookback_days: 1,
  });
  const [scheduleLoading, setScheduleLoading] = useState(true);
  const [scheduleSaving, setScheduleSaving] = useState(false);
  /** Synchronous mirror of `scheduleSaving` — see the re-entry guard in `saveSchedule`. */
  const scheduleSavingRef = useRef(false);

  // Guarded. The note above records that the deps were changed to [sessionToken] so a
  // store switch re-fetches instead of showing the previous SMTP config -- correct, and
  // incomplete: re-fetching on that dependency is exactly what makes two reads OVERLAP.
  // The latch was never added, so a slower earlier response lands last and shows the
  // previous store again, by a different route.
  //
  // THE CONSEQUENCE IS CREDENTIALS. `saveConfig` writes the CONFIG STATE that was
  // just rendered, so a stale read does not merely display the wrong host -- it can
  // persist the previous store SMTP host, username and password over this one.
  const configSeqRef = useRef(0);
  const loadConfig = useCallback(async () => {
    const seq = ++configSeqRef.current;
    const stale = () => configSeqRef.current !== seq;
    try {
      const raw = await getSettingScoped(sessionToken ?? null, SMTP_CONFIG_KEY);
      if (raw) {
        const loaded = JSON.parse(raw) as Partial<SmtpConfigDto>;
        // Report the secret, never echo it: the field stays empty and the
        // placeholder shows bullets instead of pretending nothing is stored.
        if (stale()) return;
        setHasStoredPassword(Boolean(loaded.password));
        const { password: _echoed, ...rest } = loaded;
        if (stale()) return;
        setConfig({ ...DEFAULT_SMTP, ...rest });
      }
    } catch {
      // Settings key doesn't exist yet — use defaults
    } finally {
      setLoading(false);
    }
    // sessionToken is derived from `useWorkspace()` and read inside `loadConfig`. This array was
    // empty, and the `useEffect(() => { loadConfig(); }, [loadConfig])` below is latchless, so
    // loadConfig's identity is the only thing that re-triggers the fetch -- it never changed, so the SMTP
    // config shown after a store switch was still the previous store's.
  }, [sessionToken]);

  useEffect(() => { loadConfig(); }, [loadConfig]);

  // ── Load schedule config ───────────────────────────────────────────
  // Same latch as loadConfig above, for the same reason: the deps name sessionToken,
  // so a store switch overlaps two reads. `saveSchedule` writes the schedule
  // state this read populated, so a stale one can be persisted.
  const scheduleSeqRef = useRef(0);
  const loadSchedule = useCallback(async () => {
    const seq = ++scheduleSeqRef.current;
    const stale = () => scheduleSeqRef.current !== seq;
    try {
      // ADR #7 conditional scoping. get_report_schedule_scoped enforces REPORTS_SCHEDULE; the
      // unscoped command checks nothing, while the save path in this same screen already
      // requires a token (api/email.ts:29).
      // SHELL FIRST, then ADR #7 scoping. Both commands are registered by
      // apps/desktop-tauri alone (lib.rs:1421-1423) and apps/mobile-tauri has no
      // email module at all, so on the tablet BOTH arms would throw. The catch
      // below would hide that, but hiding it is not the same as not asking: the
      // screen would still fire an invoke the shell cannot answer on every mount,
      // and the ADR #7 ternary made the file look shell-blind to
      // verify-ipc-parity.py -- which is exactly the shape that leg exists to
      // report. The tablet therefore skips the read and keeps its defaults.
      if (isTabletShell()) {
        return;
      } else {
      if (!sessionToken) return;
      const sched = await getReportScheduleScoped(sessionToken);
      // The scoped read returns null when no schedule exists yet
      // (Tauri IPC resolves with null for unset data). Guard against
      // overwriting the initial default values with null.
      if (sched && !stale()) setSchedule(sched);
      }
    } catch {
      // Use defaults
    } finally {
      setScheduleLoading(false);
    }
  }, [sessionToken]);

  useEffect(() => { loadSchedule(); }, [loadSchedule]);

  const saveConfig = useCallback(async () => {
    // Re-entry guard. The SMTP blob is a same-key set_setting write, so a replay cannot
    // corrupt it -- but two in-flight saves each toast their OWN outcome, so a save that
    // lands can be followed by \`settings-email-save-error\` from the tap that raced it.
    // Taken BEFORE the busy flag; the two validation returns below clear the flag they
    // set, so the guard is released by the \`finally\` on every exit that sets it.
    if (savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    setSaved(false);
    try {
      // Validate
      if (!config.host.trim()) {
        addToast({ message: l10n.getString('settings-email-host-required'), type: 'error' });
        setSaving(false);
        return;
      }
      if (!config.from.trim() || !config.from.includes('@')) {
        addToast({ message: l10n.getString('settings-email-from-required'), type: 'error' });
        setSaving(false);
        return;
      }

      // Keep-on-blank (mirror of crates/kasirmu-bridge/src/sync.rs:72-74): an
      // untouched password field is OMITTED from the saved blob rather than
      // written as null, so the stored secret survives. Typing a value replaces
      // it; clearing a field the operator had just typed into sends "" and is
      // the one shape that means "remove the password".
      const payload: SmtpSavePayload = {
        host: config.host,
        port: config.port,
        username: config.username,
        from: config.from,
        use_tls: config.use_tls,
      };
      if (passwordTouched) payload.password = config.password ?? '';
      await setSettingScoped(sessionToken, SMTP_CONFIG_KEY, JSON.stringify(payload));
      if (passwordTouched) {
        setHasStoredPassword(Boolean(config.password));
        setPasswordTouched(false);
        setConfig((prev) => ({ ...prev, password: null }));
        setShowPassword(false);
      }
      setSaved(true);
      setTimeout(() => setSaved(false), 2000);
      addToast({ message: l10n.getString('settings-email-saved'), type: 'success' });
    } catch {
      addToast({ message: l10n.getString('settings-email-save-error'), type: 'error' });
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
    // sessionToken is read by the `setSettingScoped` call in this body. `userId` used to be
    // listed here and is a different value, so it never covered the token: saving after a
    // store switch wrote SMTP credentials to the previous store -- or failed on the
    // destroyed session, after the success toast had already been scheduled on the happy
    // path. `userId` has since been dropped: nothing in this component read it, and its
    // presence in the array was the only thing keeping the binding from being reported
    // as unused.
  }, [config, l10n, addToast, sessionToken, passwordTouched]);

  // ── Schedule event handlers ────────────────────────────────────────

  const saveSchedule = useCallback(async () => {
    // Re-entry guard, taken BEFORE the busy flag and before the tablet refusal (which has
    // to keep clearing whatever it set). An upsert of the same schedule, so a replay
    // cannot corrupt the row; what it can do is toast success and failure for the same
    // schedule, because both in-flight saves report their own outcome.
    if (scheduleSavingRef.current) return;
    scheduleSavingRef.current = true;
    setScheduleSaving(true);
    // save_report_schedule is registered by apps/desktop-tauri alone (lib.rs:1424);
    // the tablet has no email module at all. This screen is mounted on BOTH shells
    // (settings/screens/registry.ts 'email-reports'), so the write has to be guarded
    // or an owner who opens it on the tablet gets 'command not found'. The READ above
    // is already shell-safe: it falls back to defaults on any failure.
    // Positive/else form so verify-scoped-reads.py reads the call as guarded.
    if (isTabletShell()) {
      scheduleSavingRef.current = false;
      setScheduleSaving(false);
      addToast({
        message: l10n.getString('settings-email-desktop-only'),
        type: 'warning',
      });
      return;
    } else {
    try {
      // Strip empty recipient entries before persisting.
      const cleaned = { ...schedule, recipients: schedule.recipients.filter((r) => r.trim() !== '') };
      setSchedule(cleaned);
      await saveReportSchedule(sessionToken, cleaned);
      addToast({
        message: l10n.getString('settings-email-schedule-saved'),
        type: 'success',
      });
    } catch (err) {
      addToast({
        message: typeof err === 'string' ? err : l10n.getString('settings-email-schedule-save-failed'),
        type: 'error',
      });
    } finally {
      scheduleSavingRef.current = false;
      setScheduleSaving(false);
    }
    }
  }, [schedule, l10n, addToast, sessionToken]);

  const updateSchedField = useCallback(
    <K extends keyof ReportScheduleConfig>(key: K, value: ReportScheduleConfig[K]) => {
      setSchedule((prev) => ({ ...prev, [key]: value }));
    },
    [],
  ) as <K extends keyof ReportScheduleConfig>(key: K, value: ReportScheduleConfig[K]) => void;

  const handleSendTest = useCallback(async () => {
    // Re-entry guard. send_test_report actually SENDS a message, so a replay delivers two
    // test emails to the configured recipients -- the only handler here whose cost is
    // outside the database.
    if (sendingRef.current) return;
    sendingRef.current = true;
    setSending(true);
    // send_test_report is desktop-only for the same reason as the save above.
    if (isTabletShell()) {
      sendingRef.current = false;
      setSending(false);
      addToast({
        message: l10n.getString('settings-email-desktop-only'),
        type: 'warning',
      });
      return;
    } else {
    try {
      // Dynamically import the email API to avoid circular deps
      const { sendTestReport } = await import('@/api/email');
      const message = await sendTestReport(sessionToken);
      addToast({ message, type: 'success' });
    } catch (err) {
      const errorMessage = typeof err === 'string' ? err : l10n.getString('settings-email-test-send-failed');
      addToast({ message: errorMessage, type: 'error' });
    } finally {
      sendingRef.current = false;
      setSending(false);
    }
    }
  }, [addToast, l10n, sessionToken]);

  const updateField = useCallback(
    <K extends keyof SmtpConfigDto>(key: K, value: SmtpConfigDto[K]) => {
      setConfig((prev) => ({ ...prev, [key]: value }));
    },
    [],
  );

  if (loading) {
    return (
      <Card shadow="sm" header={l10n.getString('settings-section-email')}>
        <div className="settings-loading-inline" style={{ padding: '1rem', textAlign: 'center', color: '#9ca3af' }}>
          <Localized id="settings-email-loading">
            <span>Loading email settings…</span>
          </Localized>
        </div>
      </Card>
    );
  }

  return (
    <>
    <Card
      shadow="sm"
      header={
        <h2 className="settings-section-title">
          <Localized id="settings-section-email">
            <span>Email Reports</span>
          </Localized>
        </h2>
      }
    >
      <div className="settings-form">
        <p className="settings-hint" style={{ marginBottom: '1rem' }}>
          <Localized id="settings-email-description">
            <span>Configure SMTP to receive scheduled report emails.</span>
          </Localized>
        </p>

        {/* SMTP Host */}
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-email-host" className="settings-label">
            {l10n.getString('settings-email-host')}
          </label>
          <span className="settings-field-input-wrap">
            <input
              className="settings-input"
              type="text"
              id="settings-email-host"
              placeholder={l10n.getString('settings-email-host-placeholder')}
              value={config.host}
              onChange={(e) => updateField('host', e.target.value)}
              autoComplete="off"
              data-gramm="false"
            />
          </span>
        </div>

        {/* SMTP Port */}
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-email-port" className="settings-label">
            {l10n.getString('settings-email-port')}
          </label>
          <span className="settings-field-input-wrap">
            <input
              className="settings-input"
              type="number"
              id="settings-email-port"
              min={1}
              max={65535}
              value={config.port}
              onChange={(e) => {
                // SMTP ports are whole numbers — ignore fractional in-progress
                // input instead of silently truncating it via parseInt.
                const v = Number(e.target.value);
                if (e.target.value === '' || Number.isInteger(v)) {
                  updateField('port', e.target.value === '' ? 587 : v);
                }
              }}
              style={{ maxWidth: '120px' }}
            />
          </span>
        </div>

        {/* SMTP Username */}
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-email-username" className="settings-label">
            {l10n.getString('settings-email-username')}
          </label>
          <span className="settings-field-input-wrap">
            <input
              className="settings-input"
              type="text"
              id="settings-email-username"
              placeholder={l10n.getString('settings-email-username-placeholder')}
              value={config.username ?? ''}
              onChange={(e) => updateField('username', e.target.value || null)}
              autoComplete="off"
              data-gramm="false"
            />
          </span>
        </div>

        <SmtpPasswordField
          config={config}
          hasStoredPassword={hasStoredPassword}
          passwordTouched={passwordTouched}
          setPasswordTouched={setPasswordTouched}
          showPassword={showPassword}
          setShowPassword={setShowPassword}
          updateField={updateField}
        />

        {/* From address */}
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-email-from" className="settings-label">
            {l10n.getString('settings-email-from')}
          </label>
          <span className="settings-field-input-wrap">
            <input
              className="settings-input"
              type="email"
              id="settings-email-from"
              placeholder={l10n.getString('settings-email-from-placeholder')}
              value={config.from}
              onChange={(e) => updateField('from', e.target.value)}
              autoComplete="off"
              data-gramm="false"
            />
          </span>
        </div>

        {/* Use TLS toggle */}
        <div className="settings-field settings-field--horizontal">
          <span className="settings-label" id="settings-email-use-tls-label">
            <Localized id="settings-email-use-tls">
              <span>Use STARTTLS</span>
            </Localized>
          </span>
          <span className="settings-field-input-wrap">
            <label className="settings-toggle" htmlFor="settings-email-use-tls">
              <span className="sr-only">{requiredLocalized(l10n, 'toggle')}</span>
              <span className="settings-toggle-switch">
                <input
                  id="settings-email-use-tls"
                  type="checkbox"
                  role="switch"
                  checked={config.use_tls}
                  aria-checked={config.use_tls}
                  aria-labelledby="settings-email-use-tls-label"
                  onChange={(e) => updateField('use_tls', e.target.checked)}
                />
                <span className="settings-toggle-slider" />
              </span>
            </label>
          </span>
        </div>

        {/* Action buttons */}
        <div className="settings-field settings-field--horizontal" style={{ borderTop: '1px solid #e5e7eb', paddingTop: '1rem', marginTop: '0.5rem' }}>
          <span />
          <span className="settings-field-input-wrap" style={{ display: 'flex', gap: '0.75rem', alignItems: 'center', flexWrap: 'wrap' }}>
            <Button
              variant="primary"
              onClick={saveConfig}
              disabled={saving}
              aria-label={l10n.getString('settings-email-save-btn')}
            >
              {saving ? (
                <span className="btn-spinner" aria-hidden="true" />
              ) : saved ? (
                <Localized id="settings-email-saved-btn">
                  <span>Saved ✓</span>
                </Localized>
              ) : (
                <Localized id="settings-email-save-btn">
                  <span>Save SMTP Settings</span>
                </Localized>
              )}
            </Button>

            <Tooltip content={l10n.getString('settings-email-test-tooltip')}>
              <Button
                variant="secondary"
                onClick={handleSendTest}
                disabled={sending || !config.host.trim()}
                aria-label={l10n.getString('settings-email-test-btn')}
              >
                {sending ? (
                  <>
                    <span className="btn-spinner" aria-hidden="true" />
                    <Localized id="settings-email-sending">
                      <span> Sending…</span>
                    </Localized>
                  </>
                ) : (
                  <Localized id="settings-email-test-btn">
                    <span>Send Test Report</span>
                  </Localized>
                )}
              </Button>
            </Tooltip>
          </span>
        </div>
      </div>
    </Card>

    <ReportScheduleCard
      schedule={schedule}
      scheduleLoading={scheduleLoading}
      scheduleSaving={scheduleSaving}
      updateSchedField={updateSchedField}
      saveSchedule={saveSchedule}
    />
    </>
  );
}
