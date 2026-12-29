//! Revoked-tenant screen — shown when the tenant's subscription has been
//! revoked server-side and `create_session` now refuses new sessions.
//!
//! ## Why this screen exists (ADR #58 §2.6 / §4a Q-A option 3)
//!
//! §2.5 refuses all new sessions and invalidates live ones when a tenant is
//! revoked. §2.6 promises that a revoked merchant can still VIEW and EXPORT
//! their own data. The ordinary export path (`export_data`) resolves a session
//! and requires `SETTINGS_EDIT` — so once §2.5 holds, no export is reachable
//! through the normal UI.
//!
//! The solution is the ungated twin `export_data_without_session`, which shares
//! the same body as `export_data` but skips session resolution. This screen is
//! the ONLY caller of that twin in the UI. It satisfies §2.6's promise: the
//! merchant can retrieve their data even while fully locked out of selling.
//!
//! **Sequencing note (ADR §4a Q-A):** this screen MUST ship WITH §2.5's
//! enforcement, never after. §2.5 is already enforced in `create_session`
//! (`crates/kasirmu-bridge/src/auth.rs`), which refuses a revoked tenant outright.

import { useRef, useState } from 'react';
import { useLocalization, Localized } from '@fluent/react';
import { exportDataWithoutSession, pickExportPath } from '@/api/data';
import { plainErrorMessage } from '@/utils/app-error';
import { useToast } from '@/components/Toast';
import StatusBar from '@/components/StatusBar';
import './LicenseActivationScreen.css'; // reuse the auth-screen layout tokens

/**
 * Full-screen gate rendered when `state === 'revoked'`.
 *
 * The merchant can:
 *  - Export their data (read-only, local-only — no session required)
 *  - Contact support
 *
 * The merchant cannot:
 *  - Log in
 *  - Sell, sync, or mutate data
 */
export default function RevokedScreen() {
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const [exporting, setExporting] = useState(false);
  const [exportPassword, setExportPassword] = useState('');
  const [exportPasswordConfirm, setExportPasswordConfirm] = useState('');
  /** Synchronous mirror of `exporting` — see the re-entry guard in `handleExport`. */
  const exportingRef = useRef(false);

  const handleExport = async () => {
    // Re-entry guard: two taps open TWO save dialogs and can start two whole-database
    // exports at once, which is the last thing a suspended merchant needs on the one
    // screen that exists to get their data out.
    if (exportingRef.current) return;
    // The package password is merchant-chosen, same rule as the settings
    // export wizard (>= 8, confirmed). This screen used to send an empty
    // password, which the core export refuses outright (B50: the Argon2id
    // salt sits in the plaintext header, so an empty password is no key at
    // all) — every revoked export failed before writing a byte. Validate
    // BEFORE the picker so a mistyped password never opens a save dialog.
    if (exportPassword.length < 8) {
      addToast({
        type: 'error',
        message: l10n.getString('auth-revoked-export-password-length'),
      });
      return;
    }
    if (exportPassword !== exportPasswordConfirm) {
      addToast({
        type: 'error',
        message: l10n.getString('auth-revoked-export-password-match'),
      });
      return;
    }
    exportingRef.current = true;
    setExporting(true);
    try {
      const outputPath = await pickExportPath();
      if (!outputPath) {
        exportingRef.current = false;
        setExporting(false);
        return;
      }

      await exportDataWithoutSession({
        // The four arms that exist. `inventory` was never one of them: stock lives
        // on the product rows (`stock_qty`), so it travels inside `products`, and
        // the bridge now REFUSES a token that names no arm (BRIDGE-EXPORT-TYPES-UNKNOWN-01) rather than
        // dropping it — a list carrying a phantom arm would fail this export
        // outright, on the one screen a locked-out merchant has left.
        types: ['sales', 'products', 'customers', 'settings'],
        password: exportPassword,
        output_path: outputPath,
      });

      addToast({
        type: 'success',
        message: l10n.getString('auth-revoked-export-success'),
      });
    } catch (err) {
      // plainErrorMessage, never err.message: raw backend text must not reach a
      // user-facing toast (ERR-10). The FTL message keeps its substitution, so
      // this still reads "Export failed: <user-safe reason>".
      addToast({
        type: 'error',
        message: l10n.getString('auth-revoked-export-error', {
          message: plainErrorMessage(err),
        }),
      });
    } finally {
      exportingRef.current = false;
      setExporting(false);
    }
  };

  return (
    <div className="license-activation-container" data-testid="revoked-screen">
      <div className="license-activation-layout" style={{ flexDirection: 'column', maxWidth: '36rem' }}>
        <section
          className="license-activation-form"
          aria-labelledby="revoked-title"
          style={{ width: '100%' }}
        >
          <h1 id="revoked-title" className="license-form-title">
            <Localized id="auth-revoked-title">Account suspended</Localized>
          </h1>

          <p style={{ marginBottom: 'var(--space-4)', color: 'var(--color-fg-muted)' }}>
            <Localized id="auth-revoked-message">
              Your kasir.mu account has been suspended. You cannot log in or process
              new sales. Your existing data is safe and can be exported below.
            </Localized>
          </p>

          <p style={{ marginBottom: 'var(--space-6)', color: 'var(--color-fg-muted)', fontSize: 'var(--text-sm)' }}>
            <Localized id="auth-revoked-contact">
              If you believe this is an error, please contact our support team.
            </Localized>
          </p>

          <div className="license-form-group">
            <label htmlFor="revoked-export-password">
              <Localized id="auth-revoked-export-password-label">Export password</Localized>
            </label>
            <input
              id="revoked-export-password"
              className="license-input"
              type="password"
              autoComplete="new-password"
              value={exportPassword}
              onChange={(e) => setExportPassword(e.target.value)}
              disabled={exporting}
            />
          </div>

          <div className="license-form-group">
            <label htmlFor="revoked-export-password-confirm">
              <Localized id="auth-revoked-export-password-confirm-label">
                Confirm export password
              </Localized>
            </label>
            <input
              id="revoked-export-password-confirm"
              className="license-input"
              type="password"
              autoComplete="new-password"
              value={exportPasswordConfirm}
              onChange={(e) => setExportPasswordConfirm(e.target.value)}
              disabled={exporting}
            />
            <p
              style={{
                marginTop: 'var(--space-2)',
                color: 'var(--color-fg-muted)',
                fontSize: 'var(--text-sm)',
              }}
            >
              <Localized id="auth-revoked-export-password-hint">
                At least 8 characters. You will need this password to import the package.
              </Localized>
            </p>
          </div>

          <button
            type="button"
            className="license-submit-button"
            onClick={handleExport}
            disabled={exporting}
            aria-label={l10n.getString('auth-revoked-export-aria')}
          >
            {exporting
              ? <Localized id="auth-revoked-exporting">Exporting…</Localized>
              : <Localized id="auth-revoked-export-button">Export my data</Localized>
            }
          </button>
        </section>
      </div>
      <StatusBar />
    </div>
  );
}
