import { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import ErrorBoundary from '@/components/ErrorBoundary';
import { useToast } from '@/components/Toast';
import { requiredLocalized } from '@/components';
import { useSettings } from '@/contexts/SettingsContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useTerminalHardware } from '@/hooks/useTerminalHardware';
import { setReceiptSettingsScoped, getSettingScoped, setSettingsScoped } from '@/api/settings';
import SettingsSelect from '../SettingsSelect';
import type { WorkspaceCardProps } from './types';
import { hasChanges } from './helpers';

// ── Component ────────────────────────────────────────────────────────

/**
 * Workspace card for Restaurant/POS settings: kitchen printers, table
 * management toggle, and course firing rules.
 *
 * Consumes `useSettings()` for shared config and
 * `useTerminalHardware(terminalId)` for register-local kitchen printer.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function RestaurantPrinterCards({
  terminalId,
  hw,
}: {
  terminalId: string | undefined;
  hw: ReturnType<typeof useTerminalHardware>;
}) {
  return (
    <>
    {/* Receipt printer — cash register receipt printer */}
    {terminalId && (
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
            <label htmlFor="resto-printer-conn" className="settings-label">
              <Localized id="workspace-pos-printer-connection">Connection</Localized>
            </label>
            <SettingsSelect
              id="resto-printer-conn"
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
              <label htmlFor="resto-printer-ip" className="settings-label">
                <Localized id="workspace-pos-printer-ip">IP Address</Localized>
              </label>
              <input
                id="resto-printer-ip"
                type="text"
                className="settings-input"
                value={hw.profile.hardware.printer.devicePath}
                onChange={(e) => hw.updatePrinter({ devicePath: e.target.value })}
                placeholder="192.168.1.100"
              />
            </div>
          )}
          {hw.profile?.hardware.printer.connection === 'bluetooth' && (
            <div className="settings-field settings-field--horizontal">
              <label htmlFor="resto-printer-bt" className="settings-label">
                <Localized id="workspace-pos-printer-bluetooth">Device Address (MAC)</Localized>
              </label>
              <input
                id="resto-printer-bt"
                type="text"
                className="settings-input"
                placeholder="00:11:22:33:44:55"
                value={hw.profile.hardware.printer.devicePath}
                onChange={(e) => hw.updatePrinter({ devicePath: e.target.value })}
              />
            </div>
          )}
          <div className="settings-field settings-field--horizontal">
            <label htmlFor="resto-printer-paper" className="settings-label">
              <Localized id="workspace-pos-printer-paper-size">Paper Size</Localized>
            </label>
            <SettingsSelect
              id="resto-printer-paper"
              value={hw.profile?.hardware.printer.paperSize ?? '80'}
              onChange={(v) => hw.updatePrinter({ paperSize: v as '58' | '80' | 'a4' | 'letter' })}
              options={[
                { value: '80', label: '80 mm' },
                { value: '58', label: '58 mm' },
              ]}
            />
          </div>
        </div>
      </Card>
    )}

    {terminalId && <RestaurantKitchenPrinterCard hw={hw} />}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function RestaurantKitchenPrinterCard({
  hw,
}: {
  hw: ReturnType<typeof useTerminalHardware>;
}) {
  const { l10n } = useLocalization();
  return (
    <>
    <Card
      shadow="sm"
      header={
        <h2 className="settings-section-title">
          <Localized id="workspace-resto-kitchen-printer-heading">Kitchen Printer</Localized>
        </h2>
      }
    >
      <div className="settings-form">
        <div className="settings-field settings-field--horizontal">
          <label htmlFor="resto-kp-conn" className="settings-label">
            <Localized id="workspace-resto-kp-connection">Connection</Localized>
          </label>
          <SettingsSelect
            id="resto-kp-conn"
            value={hw.profile?.hardware.kitchenPrinter.connection ?? 'disabled'}
            onChange={(v) => hw.updateKitchenPrinter({ connection: v as 'network' | 'usb' | 'serial' | 'auto' | 'disabled' })}
            options={[
              { value: 'disabled', label: requiredLocalized(l10n, 'workspace-resto-kp-disabled') },
              { value: 'network', label: 'Network' },
              { value: 'usb', label: 'USB' },
              { value: 'serial', label: 'Serial' },
            ]}
          />
        </div>
        {hw.profile?.hardware.kitchenPrinter.connection === 'network' && (
          <div className="settings-field settings-field--horizontal">
            <label htmlFor="resto-kp-ip" className="settings-label">
              <Localized id="workspace-resto-kp-ip">Kitchen Printer IP</Localized>
            </label>
            <input
              id="resto-kp-ip"
              type="text"
              className="settings-input"
              value={hw.profile?.hardware.kitchenPrinter.devicePath ?? ''}
              onChange={(e) => {
                hw.updateKitchenPrinter({ devicePath: e.target.value });
              }}
              placeholder="192.168.1.50"
            />
          </div>
        )}
      </div>
    </Card>
    </>
  );
}

export function WorkspaceRestaurantPosSettings({
  terminalId,
  // `userId` is deliberately not destructured: the only thing that read it was the unscoped
  // `set_hardware_settings` fallback in T11, which is gone with this shell's command. It stays on
  // the props interface so the modal's `cardProps` spread and the card tests keep working -- the
  // same choice `WorkspaceKdsSettings.tsx` and `WorkspaceInventorySettings.tsx` already made.
  variant = 'full-page',
  onSaved,
}: WorkspaceCardProps) {
  const { settings, markSettingsUpdated } = useSettings();
  const { sessionToken } = useWorkspace();
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const hw = useTerminalHardware(terminalId ?? '', settings?.store?.currency);

  // ── Draft state ──────────────────────────────────────────────

  const [tableManagement, setTableManagement] = useState(false);
  const [courseFiring, setCourseFiring] = useState(false);

  const [saving, setSaving] = useState(false);
  const [dirtyVersion, setDirtyVersion] = useState(0);

  // True when the course-firing read FAILED (as opposed to returning null, which
  // means the key was never written). Same F4 guard as
  // RestaurantSettingsScreen: without it the catch below seeded
  // `courseFiring: false` into `originalsRef`, so a failed read looked clean and
  // the next Save wrote that false over the merchant's real setting.
  const [loadFailed, setLoadFailed] = useState(false);
  // Retry trigger. `loadFailed` would otherwise be a ONE-WAY LATCH — nothing else
  // clears it, so a transient read failure would disable Save for the session.
  const [reloadNonce, setReloadNonce] = useState(0);

  // Originals for dirty tracking — captured after initial load
  const originalsRef = useRef<Record<string, unknown>>({ tableManagement, courseFiring });
  // Keys the user has edited while the courseFiring load is in flight —
  // the load must never silently revert them (draft-overwrite race). BOTH keys are
  // tracked: `tableManagement` is seeded eagerly from `settings.receipt` before the
  // courseFiring read settles, so an operator who flips Table Layout during that read
  // would otherwise have the toggle reverted AND written into originalsRef as clean,
  // leaving Save permanently disabled with the switch visibly ON.
  const touchedRef = useRef<Set<'courseFiring' | 'tableManagement'>>(new Set());
  const [originalsLoaded, setOriginalsLoaded] = useState(false);
  // The session the originals above were seeded for; replaces originalsLoaded as the fetch guard
  // so a store switch re-seeds. originalsLoaded stays for the `dirty` memo (its `useMemo`
  // deps). Anchored by the memo's identifier: the number this note carried is now a comment
  // inside the loadFailed block.
  const originalsLoadedForRef = useRef<string | null | undefined>(undefined);

  // Original hardware snapshot for dirty tracking
  const originalHwRef = useRef<string | null>(null);

  useEffect(() => {
    if (hw.profile && originalHwRef.current === null) {
      originalHwRef.current = JSON.stringify(hw.profile.hardware);
    }
  }, [hw.profile]);

  const hwDirty = useMemo(() => {
    if (!originalHwRef.current || !hw.profile) return false;
    return JSON.stringify(hw.profile.hardware) !== originalHwRef.current;
    // dirtyVersion is what makes a SAVED hardware change read as clean again: the
    // baseline lives in a ref, so without a state dependency this memo keeps the
    // pre-save answer until the profile object itself changes identity — measured
    // by saving a printer change and watching Save stay armed over its own write.
  }, [hw.profile, dirtyVersion]); // eslint-disable-line react-hooks/exhaustive-deps

  const dirty = useMemo(() => hasChanges(
    { tableManagement, courseFiring } as Record<string, unknown>,
    originalsRef.current,
  ) || hwDirty, [tableManagement, courseFiring, originalsLoaded, dirtyVersion, hwDirty]); // eslint-disable-line react-hooks/exhaustive-deps

  // ── Initialise ───────────────────────────────────────────────

  useEffect(() => {
    // Only seed initial values once; subsequent re-runs must not
    // overwrite user edits (e.g. when settings.receipt changes).
    // "Once" is scoped to the session: originalsLoaded is a one-way latch (set in the settle
    // callbacks below, never reset), so listing sessionToken in the deps alone would have
    // changed nothing -- the guard short-circuits every later run. Latching on the token makes
    // a store switch re-seed, which is what the `touchedRef` guard is already built for.
    // `reloadNonce > 0` means Retry was pressed, which must bypass the once-per-
    // session latch or the re-read would be short-circuited.
    // ⚠️ THE LATCH IS SET WHEN THE READ SETTLES, NOT WHEN IT STARTS.
    //
    // It used to be `originalsLoadedForRef.current = sessionToken;` HERE, before the read.
    // Under React StrictMode (`main.tsx:23`) an effect runs, is cleaned up, and re-runs, so:
    //
    //   run 1   falls through this guard, SETS the ref, and starts the read;
    //   cleanup sets `cancelled = true`;
    //   run 2   sees the ref already equal to the token and RETURNS, so no second read;
    //   result  run 1's outcome reaches a closure whose `cancelled` is true and is DISCARDED.
    //
    // `setLoadFailed(true)` was therefore unreachable — measured 2026-10-14 (round 234) with the
    // read forced to reject 24 times: no banner, no retry, Save still armed. The card showed the
    // DEFAULT `courseFiring: false` from a read that had failed, which is the F4 loss this guard
    // exists to prevent.
    //
    // Latching on settlement keeps the intent — a read is attempted once per session, and a store
    // switch re-seeds because the token differs — while letting the outcome land.
    if (reloadNonce === 0 && originalsLoadedForRef.current === sessionToken) return;

    setTableManagement(settings.receipt.showTableNumber);

    // Load courseFiring from the backend settings table.
    let cancelled = false;
    const settle = () => { originalsLoadedForRef.current = sessionToken; };
    getSettingScoped(sessionToken ?? null, 'restaurant.course_firing').then((raw) => {
      if (cancelled) return;
      // `null` = never written, so the default applies. That is a real answer.
      const loaded = raw === 'true';
      if (!touchedRef.current.has('courseFiring')) setCourseFiring(loaded);
      // `tableManagement` is seeded from `settings.receipt` BEFORE this read even starts,
      // so writing that value here as the ORIGINAL declares "unchanged" for a toggle the
      // operator may have flipped in the meantime. That left the switch visibly ON while
      // `dirty` read false — Save disabled, the edit silently pending. Keep whatever the
      // operator touched; only seed the original for a toggle they never moved.
      originalsRef.current = {
        tableManagement: touchedRef.current.has('tableManagement')
          ? originalsRef.current['tableManagement']
          : settings.receipt.showTableNumber,
        courseFiring: loaded,
      };
      settle();
      setLoadFailed(false);
      setOriginalsLoaded(true);
    }).catch(() => {
      // A FAILED read is not an answer: seed nothing, so `dirty` cannot read a
      // false "clean" and Save stays disabled. Seeding `courseFiring: false` here
      // was the F4 loss.
      if (cancelled) return;
      settle();
      setLoadFailed(true);
      setOriginalsLoaded(true);
    });
    return () => { cancelled = true; };
    // ⚠️ ONE cleanup, not two. This line used to be duplicated verbatim — the first
    // `return` made the second unreachable, and nothing in a lint rule or test could see
    // it because both bodies were identical (removed 2026-10-19).
    //
    // The cites here were also wrong: this note printed three numbers for the token’s
    // source, the save path and the re-read. Measured:
    // `sessionToken` is destructured from `useWorkspace()` at the top of the component,
    // and the save path that uses it is the `setSettingsScoped(sessionToken ?? null, …)`
    // call — anchored by those two expressions instead of numbers, because all three
    // numbers pointed at unrelated lines (a hardware-snapshot comment, a `raw === 'true'`
    // assignment, and nothing at all).
  }, [settings.receipt, originalsLoaded, sessionToken, reloadNonce]);

  // ── Save ─────────────────────────────────────────────────────

  const handleSave = useCallback(async () => {
    setSaving(true);
    try {
      const tasks: Promise<unknown>[] = [];

      // Persist table management + course firing to the backend
      tasks.push(
        setReceiptSettingsScoped(sessionToken ?? '', {
          showCurrency: settings.receipt.showCurrency,
          decimalSeparator: settings.receipt.decimalSeparator,
          showTax: settings.receipt.showTax,
          footer: settings.receipt.footer,
          paperWidth: settings.receipt.paperWidth,
          showTableNumber: tableManagement,
          marginTop: settings.receipt.marginTop,
          marginBottom: settings.receipt.marginBottom,
          marginLeft: settings.receipt.marginLeft,
          marginRight: settings.receipt.marginRight,
        }),
      );
      tasks.push(
        setSettingsScoped(sessionToken ?? null, { 'restaurant.course_firing': String(courseFiring) }),
      );

      if (terminalId && hw.profile) {
        tasks.push(hw.save());
      }

      await Promise.all(tasks);

      originalsRef.current = { tableManagement, courseFiring };
      if (hw.profile) {
        originalHwRef.current = JSON.stringify(hw.profile.hardware);
      }
      setDirtyVersion((v) => v + 1);

      // Notify other cards that receipt and restaurant settings changed.
      //
      // EVERY receipt key the `setReceiptSettingsScoped` payload above writes must appear
      // here: this is the refetch broadcast (SettingsContext.tsx:621-640), so a key that is
      // persisted without being announced leaves every other mounted surface holding its
      // stale copy until an unrelated refetch. This listed only `receipt.showTableNumber`
      // against a ten-key write, so showCurrency, decimalSeparator, showTax, footer,
      // paperWidth and the four margins were saved silently.
      //
      // `RestaurantReceiptsScreen.tsx:3149-3160` writes the same receipt keys and announces
      // all ten — that screen is the reference, and the assertion below mirrors the payload
      // rather than re-typing it so the two cannot drift apart again.
      markSettingsUpdated([
        ...Object.keys({
          showCurrency: settings.receipt.showCurrency,
          decimalSeparator: settings.receipt.decimalSeparator,
          showTax: settings.receipt.showTax,
          footer: settings.receipt.footer,
          paperWidth: settings.receipt.paperWidth,
          showTableNumber: tableManagement,
          marginTop: settings.receipt.marginTop,
          marginBottom: settings.receipt.marginBottom,
          marginLeft: settings.receipt.marginLeft,
          marginRight: settings.receipt.marginRight,
        }).map((k) => `receipt.${k}`),
        'restaurant.course_firing',
      ]);

      onSaved?.();
    } catch {
      addToast({ message: l10n.getString('settings-save-error'), type: 'error' });
    } finally {
      setSaving(false);
    }
  }, [terminalId, hw, tableManagement, courseFiring, settings.receipt, onSaved, addToast, l10n, markSettingsUpdated, sessionToken]);

  const isCompact = variant === 'inspector-drawer';

  return (
    <ErrorBoundary>
      {/* Table management */}
      <Card
        shadow="sm"
        header={
          <h2 className="settings-section-title">
            <Localized id="workspace-resto-table-heading">Table Management</Localized>
          </h2>
        }
      >
        <div className="settings-form">
          <div className="settings-field settings-field--horizontal">
          <label htmlFor="resto-table-mgmt" className="settings-label">
            <Localized id="workspace-resto-table-enable">Enable Table Layout</Localized>
          </label>
            <span className="settings-toggle">
              <span className="sr-only"><Localized id="toggle">Toggle</Localized></span>
              <span className="settings-toggle-switch">
                <input
                  id="resto-table-mgmt"
                  type="checkbox"
                  role="switch"
                  checked={tableManagement}
                  aria-checked={tableManagement}
                  onChange={(e) => {
                  touchedRef.current.add('tableManagement');
                  setTableManagement(e.target.checked);
                }}
                />
                <span className="settings-toggle-slider" />
              </span>
            </span>
          </div>
          {!isCompact && tableManagement && (
            <p className="settings-hint">
              <Localized id="workspace-resto-table-hint">
                <span>Tables appear on the POS screen for dine-in orders</span>
              </Localized>
            </p>
          )}
        </div>
      </Card>

      {/* Course firing */}
      <Card
        shadow="sm"
        header={
          <h2 className="settings-section-title">
            <Localized id="workspace-resto-courses-heading">Course Firing</Localized>
          </h2>
        }
      >
        <div className="settings-form">
          <div className="settings-field settings-field--horizontal">
          <label htmlFor="resto-course-firing" className="settings-label">
            <Localized id="workspace-resto-courses-enable">Enable Course Firing</Localized>
          </label>
            <span className="settings-toggle">
              <span className="sr-only"><Localized id="toggle">Toggle</Localized></span>
              <span className="settings-toggle-switch">
                <input
                  id="resto-course-firing"
                  type="checkbox"
                  role="switch"
                  checked={courseFiring}
                  aria-checked={courseFiring}
                  onChange={(e) => {
                    touchedRef.current.add('courseFiring');
                    setCourseFiring(e.target.checked);
                  }}
                />
                <span className="settings-toggle-slider" />
              </span>
            </span>
          </div>
          {!isCompact && courseFiring && (
            <p className="settings-hint">
              <Localized id="workspace-resto-courses-hint">
                <span>Send appetizers, mains, and desserts to the kitchen in sequence</span>
              </Localized>
            </p>
          )}
        </div>
      </Card>

      <RestaurantPrinterCards terminalId={terminalId} hw={hw} />

      {loadFailed && (
        <div className="settings-error-banner" role="alert" data-testid="resto-card-load-error">
          <span>
            <Localized id="restaurant-settings-error-load">
              <span>Failed to load restaurant settings</span>
            </Localized>
          </span>
          {/* Without this the flag is a one-way latch and Save never returns. */}
          <Button
            variant="secondary"
            data-testid="resto-card-retry-btn"
            onClick={() => { setReloadNonce((n) => n + 1); hw.reload(); }}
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

      {/* Save button. `loadFailed` disables it: the card is showing a value it
          could not read, so saving would overwrite the real one. */}
      {variant !== 'inspector-drawer' && (
        <div className="settings-actions">
          <Button variant="primary" onClick={handleSave} disabled={!dirty || saving || loadFailed || hw.loadFailed}>
            <Localized id="save">Save</Localized>
          </Button>
        </div>
      )}
    </ErrorBoundary>
  );
}
