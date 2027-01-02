import { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import ErrorBoundary from '@/components/ErrorBoundary';
import { useToast } from '@/components/Toast';
import { requiredLocalized } from '@/components';
import { l10nErrorMessage } from '@/utils/app-error';
import { useSettings } from '@/contexts/SettingsContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useTerminalHardware } from '@/hooks/useTerminalHardware';
import { setReceiptSettingsScoped } from '@/api/settings';
import { openCashDrawerScoped } from '@/api/hardware';
import { printSalesReceipt } from '@/api/sales';
import SettingsSelect from '../SettingsSelect';
import type { WorkspaceCardProps } from './types';
import { hasChanges } from './helpers';

/**
 * Workspace card for Store/POS settings: receipt layout, printer config,
 * barcode scanner, weight scale, and workspace presets.
 *
 * Consumes `useSettings()` for shared store configuration and
 * `useTerminalHardware(terminalId)` for register-local hardware bindings.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function StoreReceiptSection({
  paperWidth,
  setPaperWidth,
  showCurrency,
  setShowCurrency,
  showTax,
  setShowTax,
  taxRoundingMode,
  setTaxRoundingMode,
  showTableNumber,
  setShowTableNumber,
  isCompact,
  footer,
  setFooter,
}: {
  paperWidth: string;
  setPaperWidth: (value: string) => void;
  showCurrency: boolean;
  setShowCurrency: (value: boolean) => void;
  showTax: boolean;
  setShowTax: (value: boolean) => void;
  taxRoundingMode: string;
  setTaxRoundingMode: (value: string) => void;
  showTableNumber: boolean;
  setShowTableNumber: (value: boolean) => void;
  isCompact: boolean;
  footer: string;
  setFooter: (value: string) => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
  <Card
    shadow="sm"
    header={
      <h2 className="settings-section-title">
        <Localized id="workspace-pos-receipt-heading">Receipt Settings</Localized>
      </h2>
    }
  >
    <div className="settings-form">
      {/* Paper width */}
      <div className="settings-field settings-field--horizontal">
        <label htmlFor="pos-paper-width" className="settings-label">
          <Localized id="workspace-pos-paper-width">Paper Width</Localized>
        </label>
        <SettingsSelect
          id="pos-paper-width"
          value={paperWidth}
          onChange={setPaperWidth}
          options={[
            { value: 'standard', label: '80 mm' },
            { value: 'narrow', label: '58 mm' },
          ]}
        />
      </div>

      {/* Show currency */}
      <div className="settings-field settings-field--horizontal">
        <label htmlFor="pos-show-currency" className="settings-label">
          <Localized id="workspace-pos-show-currency">Show Currency</Localized>
        </label>
        <span className="settings-toggle">
          <span className="sr-only"><Localized id="toggle">Toggle</Localized></span>
          <span className="settings-toggle-switch">
            <input
              id="pos-show-currency"
              type="checkbox"
              role="switch"
              checked={showCurrency}
              aria-checked={showCurrency}
              onChange={(e) => setShowCurrency(e.target.checked)}
            />
            <span className="settings-toggle-slider" />
          </span>
        </span>
      </div>

      {/* Show tax */}
      <div className="settings-field settings-field--horizontal">
        <label htmlFor="pos-show-tax" className="settings-label">
          <Localized id="workspace-pos-show-tax">Show Tax</Localized>
        </label>
        <span className="settings-toggle">
          <span className="sr-only"><Localized id="toggle">Toggle</Localized></span>
          <span className="settings-toggle-switch">
            <input
              id="pos-show-tax"
              type="checkbox"
              role="switch"
              checked={showTax}
              aria-checked={showTax}
              onChange={(e) => setShowTax(e.target.checked)}
            />
            <span className="settings-toggle-slider" />
          </span>
        </span>
      </div>

      {/* Tax rounding mode (TAX-05 residual) */}
      <div className="settings-field settings-field--horizontal">
        <label htmlFor="pos-tax-rounding" className="settings-label">
          <Localized id="workspace-pos-tax-rounding">Tax Rounding</Localized>
        </label>
        <SettingsSelect
          id="pos-tax-rounding"
          value={taxRoundingMode}
          onChange={setTaxRoundingMode}
          options={[
            { value: 'half_up', label: requiredLocalized(l10n, 'workspace-pos-tax-rounding-halfup') },
            { value: 'truncate', label: requiredLocalized(l10n, 'workspace-pos-tax-rounding-truncate') },
          ]}
        />
      </div>

      {/* Show table number */}
      <div className="settings-field settings-field--horizontal">
        <label htmlFor="pos-show-table" className="settings-label">
          <Localized id="workspace-pos-show-table">Show Table Number</Localized>
        </label>
        <span className="settings-toggle">
          <span className="sr-only"><Localized id="toggle">Toggle</Localized></span>
          <span className="settings-toggle-switch">
            <input
              id="pos-show-table"
              type="checkbox"
              role="switch"
              checked={showTableNumber}
              aria-checked={showTableNumber}
              onChange={(e) => setShowTableNumber(e.target.checked)}
            />
            <span className="settings-toggle-slider" />
          </span>
        </span>
      </div>

      {!isCompact && (
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="pos-footer" className="settings-label">
            <Localized id="workspace-pos-footer">Receipt Footer</Localized>
          </label>
          <textarea
            id="pos-footer"
            className="settings-input"
            value={footer}
            onChange={(e) => setFooter(e.target.value)}
            rows={2}
            maxLength={200}
          />
        </div>
      )}
    </div>
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function StorePrinterSection({
  hw,
  testingPrint,
  handleTestPrint,
  testingDrawer,
  handleTestDrawer,
}: {
  hw: ReturnType<typeof useTerminalHardware>;
  testingPrint: boolean;
  handleTestPrint: () => void;
  testingDrawer: boolean;
  handleTestDrawer: () => void;
}) {
  return (
    <>
  <Card
    shadow="sm"
    header={
      <h2 className="settings-section-title">
        <Localized id="workspace-pos-printer-heading">Printer</Localized>
      </h2>
    }
  >
    <div className="settings-form">
      <div className="settings-field settings-field--horizontal">
        <label htmlFor="pos-printer-conn" className="settings-label">
          <Localized id="workspace-pos-printer-connection">Connection</Localized>
        </label>
        <SettingsSelect
          id="pos-printer-conn"
          value={hw.profile?.hardware.printer.connection ?? 'auto'}
          onChange={(v) => hw.updatePrinter({ connection: v as 'network' | 'usb' | 'serial' | 'bluetooth' | 'auto' })}
          options={[
            { value: 'auto', label: 'Auto' },
            { value: 'network', label: 'Network' },
            { value: 'bluetooth', label: 'Bluetooth' },
            { value: 'usb', label: 'USB' },
            { value: 'serial', label: 'Serial' },
          ]}
        />
      </div>
      {hw.profile?.hardware.printer.connection === 'network' && (
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="pos-printer-ip" className="settings-label">
            <Localized id="workspace-pos-printer-ip">IP Address</Localized>
          </label>
          <input
            id="pos-printer-ip"
            type="text"
            className="settings-input"
            value={hw.profile.hardware.printer.devicePath}
            onChange={(e) => hw.updatePrinter({ devicePath: e.target.value })}
          />
        </div>
      )}
      {hw.profile?.hardware.printer.connection === 'bluetooth' && (
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="pos-printer-bt" className="settings-label">
            <Localized id="workspace-pos-printer-bluetooth">Device Address (MAC)</Localized>
          </label>
          <input
            id="pos-printer-bt"
            type="text"
            className="settings-input"
            placeholder="00:11:22:33:44:55"
            value={hw.profile.hardware.printer.devicePath}
            onChange={(e) => hw.updatePrinter({ devicePath: e.target.value })}
          />
        </div>
      )}
      <div className="settings-field settings-field--horizontal">
        <label htmlFor="pos-printer-paper" className="settings-label">
          <Localized id="workspace-pos-printer-paper-size">Paper Size</Localized>
        </label>
        <SettingsSelect
          id="pos-printer-paper"
          value={hw.profile?.hardware.printer.paperSize ?? '80'}
          onChange={(v) => hw.updatePrinter({ paperSize: v as '58' | '80' | 'a4' | 'letter' })}
          options={[
            { value: '80', label: '80 mm' },
            { value: '58', label: '58 mm' },
            { value: 'a4', label: 'A4' },
            { value: 'letter', label: 'Letter' },
          ]}
        />
      </div>
      <div className="settings-field settings-field--horizontal">
        <span className="settings-label">
          <Localized id="workspace-pos-hardware-actions">Hardware Actions</Localized>
        </span>
        <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
          <Button
            variant="secondary"
            size="sm"
            disabled={testingPrint}
            onClick={handleTestPrint}
          >
            <Localized id="workspace-pos-test-print">Test Print</Localized>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            disabled={testingDrawer}
            onClick={handleTestDrawer}
          >
            <Localized id="workspace-pos-test-drawer">Test Cash Drawer</Localized>
          </Button>
        </div>
      </div>
    </div>
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function StoreScannerSection({
  hw,
  isCompact,
}: {
  hw: ReturnType<typeof useTerminalHardware>;
  isCompact: boolean;
}) {
  return (
    <>
  <Card
    shadow="sm"
    header={
      <h2 className="settings-section-title">
        <Localized id="workspace-pos-scanner-heading">Barcode Scanner</Localized>
      </h2>
    }
  >
    <div className="settings-form">
      <div className="settings-field settings-field--horizontal">
        <label htmlFor="pos-scanner-mode" className="settings-label">
          <Localized id="workspace-pos-scanner-mode">Input Mode</Localized>
        </label>
        <SettingsSelect
          id="pos-scanner-mode"
          value={hw.profile?.hardware.scanner.mode ?? 'auto'}
          onChange={(v) => hw.updateScanner({ mode: v as 'keyboard' | 'serial' | 'auto' | 'none' })}
          options={[
            { value: 'auto', label: 'Auto' },
            { value: 'keyboard', label: 'Keyboard Wedge' },
            { value: 'serial', label: 'Serial' },
            { value: 'none', label: 'Disabled (no scanner)' },
          ]}
        />
      </div>
      {!isCompact && (
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="pos-scanner-device" className="settings-label">
            <Localized id="workspace-pos-scanner-device">Device ID</Localized>
          </label>
          <input
            id="pos-scanner-device"
            type="text"
            className="settings-input"
            value={hw.profile?.hardware.scanner.deviceId ?? ''}
            onChange={(e) => hw.updateScanner({ deviceId: e.target.value })}
          />
        </div>
      )}
    </div>
  </Card>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function StorePosErrorBanners({
  hasPartialError,
  hw,
  refetch,
}: {
  hasPartialError: boolean;
  hw: ReturnType<typeof useTerminalHardware>;
  refetch: () => Promise<void>;
}) {
  const { l10n } = useLocalization();
  return (
    <>
    {(hasPartialError || hw.loadFailed) && (
      <div className="settings-error-banner" role="alert" data-testid="resto-storepos-partial-error">
        <span>
          <Localized id="settings-load-failed">
            <span>Failed to load settings</span>
          </Localized>
        </span>
        {/* Without this the flags are a one-way latch and Save never returns. */}
        <Button
          variant="secondary"
          data-testid="resto-storepos-retry-btn"
          onClick={() => { void refetch(); hw.reload(); }}
        >
          <Localized id="retry"><span>Retry</span></Localized>
        </Button>
      </div>
    )}

    {hw.error && (
      <div className="settings-error-banner" role="alert">
        {/* hw.error is a Fluent KEY (useTerminalHardware.ts:367), not a
            sentence: the hook has no Localization in scope, so the id is
            resolved here and prints as the key itself if the message is
            gone, rather than as English. */}
        {requiredLocalized(l10n, hw.error)}
      </div>
    )}
    </>
  );
}

export function WorkspaceStorePosSettings({
  terminalId,
  // `userId` is deliberately not destructured: the only thing that read it was the unscoped
  // `set_hardware_settings` fallback in T11, which is gone with this shell's command. It stays on
  // the props interface so the modal's `cardProps` spread and the card tests keep working -- the
  // same choice `WorkspaceKdsSettings.tsx` and `WorkspaceInventorySettings.tsx` already made.
  variant = 'full-page',
  onSaved,
}: WorkspaceCardProps) {
  const { settings, markSettingsUpdated, hasPartialError, refetch } = useSettings();
  const { sessionToken } = useWorkspace();
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const hw = useTerminalHardware(terminalId ?? '', settings?.store?.currency);

  // ── Draft state ──────────────────────────────────────────────

  const [paperWidth, setPaperWidth] = useState('standard');
  const [showCurrency, setShowCurrency] = useState(false);
  const [showTax, setShowTax] = useState(true);
  const [showTableNumber, setShowTableNumber] = useState(false);
  const [taxRoundingMode, setTaxRoundingMode] = useState('half_up');
  const [footer, setFooter] = useState('');
  const [saving, setSaving] = useState(false);
  const [testingPrint, setTestingPrint] = useState(false);
  const [testingDrawer, setTestingDrawer] = useState(false);
  const [dirtyVersion, setDirtyVersion] = useState(0);

  // Original values for dirty tracking — captured after initial load
  const originalsRef = useRef<Record<string, unknown>>({});
  const [originalsLoaded, setOriginalsLoaded] = useState(false);

  const dirty = useMemo(() => hasChanges(
    { paperWidth, showCurrency, showTax, showTableNumber, taxRoundingMode, footer } as Record<string, unknown>,
    originalsRef.current,
  ), [paperWidth, showCurrency, showTax, showTableNumber, taxRoundingMode, footer, originalsLoaded, dirtyVersion]); // eslint-disable-line react-hooks/exhaustive-deps

  // ── Initialise from context ──────────────────────────────────

  useEffect(() => {
    setPaperWidth(settings.receipt.paperWidth);
    setShowCurrency(settings.receipt.showCurrency);
    setShowTax(settings.receipt.showTax);
    setShowTableNumber(settings.receipt.showTableNumber);
    setTaxRoundingMode(settings.receipt.taxRoundingMode ?? 'half_up');
    setFooter(settings.receipt.footer);
    if (!originalsLoaded) {
      originalsRef.current = {
        paperWidth: settings.receipt.paperWidth,
        showCurrency: settings.receipt.showCurrency,
        showTax: settings.receipt.showTax,
        showTableNumber: settings.receipt.showTableNumber,
        taxRoundingMode: settings.receipt.taxRoundingMode ?? 'half_up',
        footer: settings.receipt.footer,
      };
      setOriginalsLoaded(true);
    }
    // F4: `settings.receipt` carries DEFAULTS when the context load only partly
    // succeeded, and this card seeds its dirty baseline from them — so a partial
    // failure would look clean and Save would write the defaults over the real
    // values. `hasPartialError` is the context's own signal for that; the card
    // consumed `settings` and ignored it.
  }, [settings.receipt, originalsLoaded]);

  // ── Save ─────────────────────────────────────────────────────

  const handleSave = useCallback(async () => {
    setSaving(true);
    try {
      const tasks: Promise<unknown>[] = [];

      // Persist receipt settings to the backend (unscoped)
      tasks.push(
        setReceiptSettingsScoped(sessionToken ?? '', {
          showCurrency,
          decimalSeparator: settings.receipt.decimalSeparator,
          showTax,
          footer,
          paperWidth,
          showTableNumber,
          marginTop: settings.receipt.marginTop,
          marginBottom: settings.receipt.marginBottom,
          marginLeft: settings.receipt.marginLeft,
          marginRight: settings.receipt.marginRight,
          taxRoundingMode,
        }),
      );

      // Save terminal hardware to filesystem via IPC
      if (terminalId && hw.profile) {
        tasks.push(hw.save());
      }

      await Promise.all(tasks);

      // Update originals so dirty tracking resets
      originalsRef.current = { paperWidth, showCurrency, showTax, showTableNumber, taxRoundingMode, footer };
      setDirtyVersion((v) => v + 1);

      // Notify other cards that receipt settings changed
      markSettingsUpdated(['receipt.paperWidth', 'receipt.showCurrency', 'receipt.showTax', 'receipt.showTableNumber', 'receipt.taxRoundingMode', 'receipt.footer']);

      onSaved?.();
    } catch {
      addToast({ message: l10n.getString('settings-save-error'), type: 'error' });
    } finally {
      setSaving(false);
    }
  }, [terminalId, hw, showCurrency, showTax, paperWidth, showTableNumber, taxRoundingMode, footer, settings.receipt, onSaved, addToast, l10n, markSettingsUpdated, sessionToken]);

  const handleTestPrint = useCallback(async () => {
    if (!sessionToken) {
      addToast({ message: l10n.getString('settings-save-error'), type: 'error' });
      return;
    }
    setTestingPrint(true);
    try {
      const currency = settings?.store?.currency || 'IDR';
      const res = await printSalesReceipt(sessionToken, {
        receiptNumber: 'TEST-0001',
        date: new Date().toLocaleDateString(),
        subtotal: { minorUnits: 10000, currency },
        total: { minorUnits: 10000, currency },
        items: [{ name: 'Test Receipt Item', quantity: 1, unitPrice: { minorUnits: 10000, currency }, totalPrice: { minorUnits: 10000, currency } }],
        payments: [{ method: 'cash', amount: { minorUnits: 10000, currency }, change: null }],
      });
      if (res && res.printed === false) {
        addToast({ message: requiredLocalized(l10n, 'pos-toast-printer-unconfirmed'), type: 'warning' });
      } else {
        addToast({ message: requiredLocalized(l10n, 'pos-toast-test-receipt-sent'), type: 'success' });
      }
    } catch (err) {
      addToast({ message: `Test print failed: ${l10nErrorMessage(err, l10n, 'settings-pos-hardware-failed')}`, type: 'error' });
    } finally {
      setTestingPrint(false);
    }
  }, [sessionToken, settings?.store?.currency, addToast, l10n]);

  const handleTestDrawer = useCallback(async () => {
    if (!sessionToken) {
      addToast({ message: l10n.getString('settings-save-error'), type: 'error' });
      return;
    }
    setTestingDrawer(true);
    try {
      const res = await openCashDrawerScoped(sessionToken);
      if (res && res.opened !== false) {
        addToast({ message: requiredLocalized(l10n, 'pos-toast-drawer-kick-sent'), type: 'success' });
      } else {
        addToast({ message: requiredLocalized(l10n, 'pos-toast-drawer-unconfirmed-short'), type: 'warning' });
      }
    } catch (err) {
      addToast({ message: `Cash drawer kick failed: ${l10nErrorMessage(err, l10n, 'settings-pos-hardware-failed')}`, type: 'error' });
    } finally {
      setTestingDrawer(false);
    }
  }, [sessionToken, addToast, l10n]);

  // ── Variant classes ──────────────────────────────────────────

  const isCompact = variant === 'inspector-drawer';

  // ── Receipt section ──────────────────────────────────────────

  const receiptSection = (
    <StoreReceiptSection
      paperWidth={paperWidth}
      setPaperWidth={setPaperWidth}
      showCurrency={showCurrency}
      setShowCurrency={setShowCurrency}
      showTax={showTax}
      setShowTax={setShowTax}
      taxRoundingMode={taxRoundingMode}
      setTaxRoundingMode={setTaxRoundingMode}
      showTableNumber={showTableNumber}
      setShowTableNumber={setShowTableNumber}
      isCompact={isCompact}
      footer={footer}
      setFooter={setFooter}
    />
  );

  // ── Printer section ──────────────────────────────────────────

  const printerSection = terminalId ? (
    <StorePrinterSection
      hw={hw}
      testingPrint={testingPrint}
      handleTestPrint={handleTestPrint}
      testingDrawer={testingDrawer}
      handleTestDrawer={handleTestDrawer}
    />
  ) : null;

  // ── Scanner section ──────────────────────────────────────────

  const scannerSection = terminalId ? (
    <StoreScannerSection hw={hw} isCompact={isCompact} />
  ) : null;

  // ── Save button ──────────────────────────────────────────────

  const saveButton = variant !== 'inspector-drawer' ? (
    <div className="settings-actions">
      <Button variant="primary" onClick={handleSave} disabled={!dirty || saving || hasPartialError || hw.loadFailed}>
        <Localized id="save">Save</Localized>
      </Button>
    </div>
  ) : null;

  return (
    <ErrorBoundary>
      {receiptSection}
      {printerSection}
      {scannerSection}
      <StorePosErrorBanners
        hasPartialError={hasPartialError}
        hw={hw}
        refetch={refetch}
      />
      {saveButton}
    </ErrorBoundary>
  );
}
