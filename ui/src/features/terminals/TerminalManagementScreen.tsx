import { useState, useCallback, useEffect, useRef, type Dispatch, type SetStateAction } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { SettingsPopup, useToast, requiredLocalized, EmptyState } from '@/components';
import { NoTerminalsIcon } from '@/components/EmptyStateIllustrations';
import {
  listTerminalsScoped,
  registerTerminalScoped,
  updateTerminalScoped,
  deleteTerminalScoped,
  listTerminalOverridesScoped,
  setTerminalOverrideScoped,
  deleteTerminalOverrideScoped,
  getDeviceBindingScoped,
  setDeviceBindingScoped,
  clearDeviceBindingScoped,
  type TerminalDto,
  type TerminalFeatureOverride,
  type DeviceBindingDto,
} from '@/api/terminals';
import { listLocationsScoped, type LocationProfile } from '@/api/locations';
import {
  listWorkspacesForStoreScoped,
  type WorkspaceDto,
} from '@/api/workspaces';
import { FEATURES } from '@/hooks/useFeatures';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { formatStoreTimestamp } from '@/features/sales/eodReportRows';
import { useSubscription } from '@/contexts/SubscriptionContext';
import { LocaleContext } from '@/i18n/locale-context';
import { useContext } from 'react';
import { openUpgradePricing } from '@/utils/upgrade';
import { asArray, asObject } from '@/utils/ipc-payload';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { Skeleton } from '@/components/Skeleton';
import { l10nErrorMessage } from '@/utils/app-error';
import './TerminalManagementScreen.css';

// ── Feature groups for the override toggle UI ─────────────────────

const FEATURE_GROUPS: { label: string; i18nKey: string; keys: string[] }[] = [
  {
    label: 'Sales',
    i18nKey: 'terminal-feature-group-sales',
    keys: [
      FEATURES.SIMPLE_RETAIL,
      FEATURES.RESTAURANT,
      FEATURES.DISCOUNT_ENGINE,
      FEATURES.TAX_ENGINE,
      FEATURES.PROMOTIONS_ENGINE,
      FEATURES.PRODUCT_BUNDLES,
      FEATURES.LOYALTY_PROGRAM,
      FEATURES.KITCHEN_DISPLAY,
      FEATURES.TABLE_MANAGEMENT,
    ],
  },
  {
    label: 'Payments',
    i18nKey: 'terminal-feature-group-payments',
    keys: [
      FEATURES.CASH_PAYMENT,
      FEATURES.CARD_PAYMENT,
      FEATURES.MULTI_CURRENCY,
    ],
  },
  {
    label: 'Inventory & Products',
    i18nKey: 'terminal-feature-group-inventory-products',
    keys: [
      FEATURES.INVENTORY_TRACKING,
      FEATURES.PRODUCT_VARIANTS,
      FEATURES.CATEGORIES_ENABLED,
      FEATURES.BARCODE_SCANNING,
    ],
  },
  {
    label: 'Hardware',
    i18nKey: 'terminal-feature-group-hardware',
    keys: [
      FEATURES.RECEIPT_PRINTING,
      FEATURES.CASH_DRAWER,
      FEATURES.CUSTOMER_DISPLAY,
      FEATURES.NFC_READER,
    ],
  },
  {
    label: 'Staff & Security',
    i18nKey: 'terminal-feature-group-staff-security',
    keys: [
      FEATURES.STAFF_LOGIN,
      FEATURES.STAFF_ROLES,
      FEATURES.SHIFT_MANAGEMENT,
      FEATURES.AUDIT_LOG,
    ],
  },
  {
    label: 'System',
    i18nKey: 'terminal-feature-group-system',
    keys: [
      FEATURES.CLOUD_SYNC,
      FEATURES.MULTI_STORE,
      FEATURES.MULTI_TERMINAL,
      FEATURES.REPORTING,
      FEATURES.ANALYTICS,
      FEATURES.EXPORT_IMPORT,
      FEATURES.PLUGIN_SYSTEM,
      FEATURES.SELF_SERVICE_KIOSK,
    ],
  },
];

/** Convert a kebab-case feature key to a human-readable label. */
function featureLabel(key: string): string {
  return key
    .split('-')
    .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
    .join(' ');
}

// ── Form state ──────────────────────────────────────────────────────

interface FormData {
  name: string;
  deviceId: string;
  terminalSecret: string;
  metadata: string;
  isActive: boolean;
}

const EMPTY_FORM: FormData = {
  name: '',
  deviceId: '',
  terminalSecret: '',
  metadata: '',
  isActive: true,
};

// ── Helpers ─────────────────────────────────────────────────────────

/** Short readable "last seen" / created timestamp on the STORE's clock.
 *
 * A terminal's heartbeat and registration are store events (STORE-EVENT-STAMP class):
 * a bare toLocaleString() read them on the DEVICE calendar, so a manager on a laptop
 * set to another zone saw a "last seen" hours off the shift the device was in. The
 * instant is shifted into the store's zone by `formatStoreTimestamp`. */
function formatDate(iso: string, locale: string, storeTz: string | null): string {
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) return iso;
  return formatStoreTimestamp(ms, storeTz, locale, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

interface FeatureOverrideRowProps {
  featureKey: string;
  enabled: boolean | undefined;
  disabled: boolean;
  label: string;
  ariaLabel: string;
  onToggle: (featureKey: string, checked: boolean) => void;
}

function FeatureOverrideRow({ featureKey, enabled, disabled, label, ariaLabel, onToggle }: FeatureOverrideRowProps) {
  const isOverridden = enabled !== undefined;
  const checked = enabled ?? false;
  const toggleId = `toggle-${featureKey}`;

  return (
    <label
      htmlFor={toggleId}
      className={
        'terminal-mgmt-toggle-row' +
        (isOverridden ? ' terminal-mgmt-toggle-row--overridden' : '')
      }
    >
      <span className="terminal-mgmt-toggle-label">
        <span className="terminal-mgmt-toggle-name">{label}</span>
        {isOverridden && (
          <span className="terminal-mgmt-toggle-badge">
            <Localized id="terminal-overridden">overridden</Localized>
          </span>
        )}
      </span>
      <span className="terminal-mgmt-toggle-switch">
        <input
          type="checkbox"
          id={toggleId}
          className="terminal-mgmt-toggle-input"
          checked={checked}
          disabled={disabled}
          onChange={() => onToggle(featureKey, checked)}
          aria-label={ariaLabel}
        />
        <span className="terminal-mgmt-toggle-track">
          <span className="terminal-mgmt-toggle-thumb" />
        </span>
      </span>
    </label>
  );
}

// ── Component ───────────────────────────────────────────────────────

/** Terminal management screen — register, configure, and manage POS terminals, feature overrides, and device bindings for multi-store deployments. */
export default function TerminalManagementScreen() {
  const { l10n } = useLocalization();
  // C2.2: terminal-limit warning (Plus→Pro trigger) — `max_pos_instances()`
  // caps how many registers the tier may register.
  const { caps } = useSubscription();
  const locale = useContext(LocaleContext)?.locale ?? 'en';
  const atTerminalLimit = isAtTerminalLimit(caps);
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken ?? '';
  // Terminal heartbeats are store events: print them on the store calendar.
  const storeTz = useStoreTimezone(sessionToken);
  const { addToast } = useToast();
  // Timestamps follow the active Fluent locale (not the browser default).
  const numLocale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  // Two errors, two claims. The list read failing means the screen
  // cannot say what terminals exist; a form refusal means one write
  // did not land. One shared slot let each impersonate the other:
  // opening Register cleared a failed load into a false empty state,
  // and a refused save replaced the loaded table with the failed-
  // load card. Only load() writes loadError; only the form writes
  // formError.
  const { terminals, loading, loadError, load } =
    useTerminalList(sessionToken, l10n);
  const [formError, setFormError] = useState<string | null>(null);

  // Add / Edit modal
  const [showModal, setShowModal] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [form, setForm] = useState<FormData>(EMPTY_FORM);

  // Delete confirmation
  const [deleteTarget, setDeleteTarget] = useState<TerminalDto | null>(null);
  const [deleting, setDeleting] = useState(false);
  /** Synchronous mirrors of the busy flags — see the re-entry guards in their handlers. */
  const deletingRef = useRef(false);

  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);

  // Identity of the session currently on screen, for the write handlers
  // below and in the override/binding hooks -- same shape as the shifts
  // screen's session-identity ref. The READ is sequence-guarded in
  // useTerminalList, but a write started under session A that resolves
  // after a hot-swap to session B used to apply A's outcome to B's
  // screen: a late save/delete called the load captured under A,
  // re-reading with A's token and installing A's terminals, whose
  // Edit/Delete/Bind actions would then run under B's token against ids B
  // does not own; a late override/bind/reset outcome overwrote the lists
  // B's own reads had just landed; a late refusal toasted/bannered B with
  // A's error. The write itself already happened server-side under A; only
  // its adoption by B's screen is refused. The pending/saving flags still
  // clear in `finally` either way, so B's buttons re-arm.
  const sessionTokenRef = useRef(sessionToken);
  sessionTokenRef.current = sessionToken;
  const writeSuperseded = useCallback(
    (token: string) => sessionTokenRef.current !== token,
    [],
  );

  const overridesState = useTerminalOverrides(sessionToken, editingId, l10n, writeSuperseded);
  const bindingState = useDeviceBinding(sessionToken, editingId, l10n, writeSuperseded);
  const { resetOverrides, overrideSavingRef, overridesResettingRef } = overridesState;
  const { resetBinding, bindingSavingRef } = bindingState;

  // Dialog state belongs to the session that opened it, same as the reads
  // and writes above (and the shifts screen's dialogs). `writeSuperseded`
  // refuses to ADOPT a write already in flight across a hot-swap, but a
  // dialog merely OPEN across the swap kept its form while the table
  // underneath became the new session's -- so submitting it started a NEW
  // write under the new token: an edit (with its override toggles and
  // device binding) against the previous session's terminal id, a register
  // carrying its typed secret/metadata, or a delete confirmation naming
  // its terminal. A session change therefore closes both dialogs and
  // clears their forms (the override/binding lists through their reset
  // helpers). The busy flags are deliberately left alone: an in-flight
  // handler's `finally` clears them, and the pending refs keep guarding
  // re-entry until it does.
  const dialogSessionRef = useRef(sessionToken);
  useEffect(() => {
    if (dialogSessionRef.current === sessionToken) return;
    dialogSessionRef.current = sessionToken;
    setShowModal(false);
    setEditingId(null);
    setForm(EMPTY_FORM);
    setFormError(null);
    resetOverrides();
    resetBinding();
    setDeleteTarget(null);
  }, [sessionToken, resetOverrides, resetBinding]);

  // ── Modal handlers ──────────────────────────────────────────────

  const openCreate = useCallback(() => {
    setForm(EMPTY_FORM);
    setEditingId(null);
    setFormError(null);
    setShowModal(true);
  }, []);

  const openEdit = useCallback((terminal: TerminalDto) => {
    setForm({
      name: terminal.name,
      deviceId: terminal.deviceId,
      terminalSecret: '',
      metadata: terminal.metadata ?? '',
      isActive: terminal.isActive,
    });
    setEditingId(terminal.id);
    setFormError(null);
    resetOverrides();
    setShowModal(true);
  }, [resetOverrides]);

  const closeModal = useCallback(() => {
    setShowModal(false);
    setFormError(null);
    resetOverrides();
    resetBinding();
    // Reset the editing target, not just its loaded lists: the override and
    // binding loads key on `editingId`, so leaving it set meant reopening
    // the SAME terminal never re-ran them and the dialog showed the cleared
    // lists -- every toggle off, no binding -- over state the backend still
    // held. Clearing it also runs the binding effect's reset arm.
    setEditingId(null);
  }, [resetBinding, resetOverrides]);

  // Dismissal is not the same act as the success path's close above.
  // Cancel is disabled while a write is in flight, but Escape, the X
  // and the overlay reach the popup's onClose directly and bypassed
  // that rule -- the shifts write dialogs guard the same paths.
  // Closing mid-write cleared the editing target and the loaded lists,
  // and a refusal then wrote its error into a closed dialog: the
  // operator reopened the terminal to its old values with no word that
  // the typed save (or toggle, reset, or bind) never landed. The refs,
  // not the state flags, because they are current in the same tick the
  // write started. handleSave's own closeModal call stays unguarded:
  // it runs while savingRef is still set, in the success arm.
  const requestCloseModal = useCallback(() => {
    if (
      savingRef.current ||
      overrideSavingRef.current ||
      overridesResettingRef.current ||
      bindingSavingRef.current
    ) {
      return;
    }
    closeModal();
  }, [closeModal, overrideSavingRef, overridesResettingRef, bindingSavingRef]);

  const openDelete = useCallback((terminal: TerminalDto) => {
    setDeleteTarget(terminal);
  }, []);

  const closeDelete = useCallback(() => {
    setDeleteTarget(null);
  }, []);

  // Same dismissal guard as requestCloseModal, destructive arm: the
  // confirmation must stay up while its delete is in flight, or the
  // outcome arrives with no dialog to report in and Edit can be
  // reopened on a terminal being deleted underneath it. The footer
  // Cancel is already disabled while deleting; Escape/X/overlay were
  // not. handleDelete's own closeDelete stays unguarded.
  const requestCloseDelete = useCallback(() => {
    if (deletingRef.current) return;
    closeDelete();
  }, [closeDelete]);

  // ── Save / Update ──────────────────────────────────────────────

  // No blank-name/deviceId refusal here: the modal's saveDisabled
  // gate uses the same two trimmed predicates, so Save cannot be
  // dispatched with either blank and a refusal arm would be
  // unreachable (it sat uncovered behind the disabled button).
  // No useCallback needed — only used as onClick on a single button.
  const handleSave = async () => {
    const name = form.name.trim();
    const deviceId = form.deviceId.trim();

    // Re-entry guard, after the two validations. REGISTER mints a new terminal row bound to
    // `deviceId`, refused only by device_id UNIQUE -- and that refusal lands in the catch as
    // terminal-error-save, an error over a terminal that was registered. `saving` is STATE.
    if (savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    setFormError(null);
    try {
      await saveTerminal(sessionToken, editingId, form, name, deviceId);
      if (writeSuperseded(sessionToken)) return;
      closeModal();
      await load();
    } catch (err) {
      if (writeSuperseded(sessionToken)) return;
      setFormError(l10nErrorMessage(err, l10n, 'terminal-error-save'));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  // ── Delete ─────────────────────────────────────────────────────

  const handleDelete = async () => {
    if (!deleteTarget) return;
    // Re-entry guard: the second delete reports the NotFound of a row the first removed.
    if (deletingRef.current) return;
    deletingRef.current = true;
    setDeleting(true);
    try {
      await deleteTerminalScoped(sessionToken, deleteTarget.id);
      if (writeSuperseded(sessionToken)) return;
      closeDelete();
      await load();
    } catch {
      if (writeSuperseded(sessionToken)) return;
      addToast({ message: l10n.getString('terminal-error-save'), type: 'error' });
    } finally {
      deletingRef.current = false;
      setDeleting(false);
    }
  };

  // ── Render ─────────────────────────────────────────────────────

  const isEditing = editingId !== null;

  return (
    <div className="terminal-mgmt">
      <TerminalLimitBanner atTerminalLimit={atTerminalLimit} caps={caps} locale={locale} l10n={l10n} />
      <div className="terminal-mgmt-header">
        <Localized id="terminal-management-title">
          <h1 className="terminal-mgmt-title">Terminal Management</h1>
        </Localized>
        <Localized id="terminal-register">
          <Button onClick={openCreate}>Register Terminal</Button>
        </Localized>
      </div>

      <TerminalListSection
        loading={loading}
        loadError={loadError}
        terminals={terminals}
        numLocale={numLocale}
        storeTz={storeTz}
        l10n={l10n}
        load={load}
        openCreate={openCreate}
        openEdit={openEdit}
        openDelete={openDelete}
      />

      <TerminalEditModal
        open={showModal}
        isEditing={isEditing}
        form={form}
        setForm={setForm}
        formError={formError}
        saving={saving}
        l10n={l10n}
        overridesState={overridesState}
        bindingState={bindingState}
        onClose={requestCloseModal}
        onSave={handleSave}
      />

      <TerminalDeleteModal
        deleteTarget={deleteTarget}
        deleting={deleting}
        l10n={l10n}
        closeDelete={requestCloseDelete}
        handleDelete={handleDelete}
      />
    </div>
  );
}


// ── Screen helpers ──────────────────────────────────────────────────

type L10n = ReturnType<typeof useLocalization>['l10n'];
type Caps = ReturnType<typeof useSubscription>['caps'];

/** True when the tier's register cap is reached (C2.2 limit warning). */
function isAtTerminalLimit(caps: Caps): boolean {
  return (
    caps !== null && caps.maxPosInstances !== null && caps.terminalCount >= caps.maxPosInstances
  );
}

/** Register a new terminal, or update the one being edited. */
async function saveTerminal(
  sessionToken: string,
  editingId: string | null,
  form: FormData,
  name: string,
  deviceId: string,
): Promise<void> {
  if (editingId) {
    await updateTerminalScoped(sessionToken, {
      id: editingId,
      name,
      deviceId,
      isActive: form.isActive,
      // Explicit string, never null: the update DTO reads null as
      // "leave unchanged", so clearing the textarea used to report
      // success while the old metadata came back on reopen. The
      // trimmed empty string is the clear the backend applies.
      metadata: form.metadata.trim(),
    });
  } else {
    await registerTerminalScoped(sessionToken, {
      name,
      deviceId,
      // Blank is absent for the optional fields too: a whitespace-only
      // secret/metadata is truthy, so it used to register verbatim -- a
      // credential no terminal presents as typed, and metadata the edit
      // path (which trims) would never have written. A real secret keeps
      // its exact characters; only the all-blank shape becomes null.
      terminalSecret: form.terminalSecret.trim() ? form.terminalSecret : null,
      metadata: form.metadata.trim() || null,
    });
  }
}

/** The terminal list and its load state. */
function useTerminalList(sessionToken: string, l10n: L10n) {
  const [terminals, setTerminals] = useState<TerminalDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  // Sequence guard, same shape as the shifts screen: a session switch (or
  // a write's re-read racing an earlier one) starts a second load while the
  // first is in flight, and a slower earlier answer landing last would
  // resurrect the previous session's terminals -- whose Edit/Delete/Bind
  // actions would then run under the new session's token against terminal
  // ids it does not own. The error and spinner arms are guarded too: a
  // superseded failure must not blank a good list, and a superseded load
  // must not clear the spinner while the current load is still reading.
  const loadSeq = useRef(0);

  const load = useCallback(async () => {
    const seq = ++loadSeq.current;
    const stale = () => loadSeq.current !== seq;
    setLoading(true);
    setLoadError(null);
    try {
      const data = await listTerminalsScoped(sessionToken);
      if (!stale()) setTerminals(asArray<typeof data[number]>(data));
    } catch {
      if (!stale()) setLoadError(l10n.getString('terminal-error-load'));
    } finally {
      if (!stale()) setLoading(false);
    }
  }, [l10n, sessionToken]);

  useEffect(() => { load(); }, [load]);

  return { terminals, loading, loadError, load };
}

/** Feature overrides for the terminal being edited: load, toggle, reset. */
function useTerminalOverrides(sessionToken: string, editingId: string | null, l10n: L10n, writeSuperseded: (token: string) => boolean) {
  // Feature overrides
  const [overrides, setOverrides] = useState<TerminalFeatureOverride[]>([]);
  const [overridesLoading, setOverridesLoading] = useState(false);
  const [overridesError, setOverridesError] = useState<string | null>(null);
  /** In-flight guard for the feature-override toggles. The switch is a
   *  controlled checkbox whose `checked` derives from `overrides`, so two fast
   *  clicks before the refetch resolves both read the SAME stale `checked` and
   *  both write `!currentEnabled` — the operator's second click vanished and
   *  the switch snapped back to where it started. Freeze the whole set while a
   *  write is outstanding: the optimistic `overrides` update lands first, so a
   *  second click is either a no-op or the deliberate reverse AFTER this
   *  round-trip, never a duplicate of it. */
  const [overrideSaving, setOverrideSaving] = useState(false);
  const overrideSavingRef = useRef(false);
  /** Same latch for Reset-all: the list (and its button) only clears when the
   *  deletes land, so a second tap mid-flight re-deleted the same rows and
   *  its failure reported over a reset that worked. The two latches also
   *  exclude EACH OTHER (see both handlers): toggle and reset write the same
   *  list, so interleaving them lets a toggle land after the reset's deletes
   *  -- or a toggle's refetch/rollback undo a reset -- resurrecting an
   *  override the operator just cleared. */
  const [overridesResetting, setOverridesResetting] = useState(false);
  const overridesResettingRef = useRef(false);


  const resetOverrides = useCallback(() => {
    setOverrides([]);
    setOverridesError(null);
  }, []);

  // Load overrides when the edit modal opens for a terminal.
  useEffect(() => {
    if (!editingId) return;
    let cancelled = false;
    (async () => {
      setOverridesLoading(true);
      setOverridesError(null);
      try {
        const data = await listTerminalOverridesScoped(sessionToken, editingId);
        if (!cancelled) setOverrides(asArray<typeof data[number]>(data));
      } catch {
        if (!cancelled) setOverridesError(l10n.getString('terminal-error-overrides-load'));
      } finally {
        if (!cancelled) setOverridesLoading(false);
      }
    })();
    return () => { cancelled = true; };
  }, [editingId, l10n, sessionToken]);

  const overrideEnabled = (featureKey: string): boolean | undefined => {
    const ov = overrides.find((o) => o.feature === featureKey);
    return ov?.enabled;
  };

  const handleToggleOverride = async (featureKey: string, currentEnabled: boolean) => {
    if (!editingId) return;
    // The state flags are checked above, but they are stale inside one tick; the ref is the
    // one that actually refuses the replayed tap. Two flips would write `nextEnabled`
    // twice, and the second's refetch can land BEFORE the first's, pinning the row to the
    // value the operator had already toggled away from.
    if (overrideSavingRef.current || overridesResettingRef.current) return;
    if (overrideSaving || overridesLoading) return;
    overrideSavingRef.current = true;
    // Two windows must be frozen, not one: the write round-trip AND the
    // initial load. Clicking a toggle before the list arrives would snapshot
    // an EMPTY `previous` and roll the switch back to nothing, and it would
    // also refetch over the load's own response.
    const nextEnabled = !currentEnabled;
    // Optimistic so the controlled checkbox reflects the click immediately —
    // otherwise it re-renders from the unchanged `overrides` and visibly snaps
    // back for the whole round-trip.
    const previous = overrides;
    // Only the update-existing case can be predicted honestly — a first-time
    // override needs `terminal_id`/`created_at`/`updated_at` that only the
    // backend can supply, and inventing them here would put a row in this list
    // that is not what the server stored. The refetch below writes the real
    // list either way; this only stops the switch snapping back mid-flight.
    setOverrides((prev) =>
      prev.map((o) => (o.feature === featureKey ? { ...o, enabled: nextEnabled } : o)),
    );
    setOverridesError(null);
    setOverrideSaving(true);
    try {
      try {
        await setTerminalOverrideScoped(sessionToken, editingId, featureKey, nextEnabled);
      } catch {
        if (writeSuperseded(sessionToken)) return;
        // The write itself refused: undo the optimistic flip, or the
        // switch keeps advertising a state the backend never stored.
        setOverrides(previous);
        setOverridesError(l10n.getString('terminal-error-override-update'));
        return;
      }
      if (writeSuperseded(sessionToken)) return;
      try {
        const data = await listTerminalOverridesScoped(sessionToken, editingId);
        if (writeSuperseded(sessionToken)) return;
        setOverrides(asArray<typeof data[number]>(data));
      } catch {
        if (writeSuperseded(sessionToken)) return;
        // The write LANDED and only the reconciliation read failed.
        // Rolling back here would advertise the state the backend no
        // longer holds, and the update error would claim a refusal
        // that never happened -- so keep the landed flip showing and
        // report the read that actually failed. (A first-time override
        // has no optimistic row to keep, per the note above; the load
        // error is what tells the operator the list is unconfirmed
        // until the dialog is reopened.)
        setOverridesError(l10n.getString('terminal-error-overrides-load'));
      }
    } finally {
      overrideSavingRef.current = false;
      setOverrideSaving(false);
    }
  };

  const handleResetOverrides = async () => {
    if (!editingId) return;
    if (overridesResettingRef.current || overrideSavingRef.current) return;
    overridesResettingRef.current = true;
    setOverridesResetting(true);
    setOverridesError(null);
    try {
      // allSettled, not all: the deletes are independent rows and the
      // backend refuses deleting a row that is already gone, so a partial
      // failure must reconcile the list with what actually remains --
      // keeping the deleted rows listed makes every retry re-delete them,
      // fail on their NotFound, and trap the operator with overrides the
      // backend already cleared.
      const results = await Promise.allSettled(
        overrides.map((o) =>
          deleteTerminalOverrideScoped(sessionToken, editingId, o.feature),
        ),
      );
      if (writeSuperseded(sessionToken)) return;
      if (results.some((r) => r.status === 'rejected')) {
        try {
          const data = await listTerminalOverridesScoped(sessionToken, editingId);
          if (writeSuperseded(sessionToken)) return;
          setOverrides(asArray<typeof data[number]>(data));
        } catch {
          if (writeSuperseded(sessionToken)) return;
          // The re-read failed too: at least drop the rows whose delete
          // was confirmed, so a retry only re-attempts the rest.
          setOverrides(
            overrides.filter((_, i) => results[i]?.status !== 'fulfilled'),
          );
        }
        if (writeSuperseded(sessionToken)) return;
        setOverridesError(l10n.getString('terminal-error-override-reset'));
      } else {
        setOverrides([]);
      }
    } finally {
      overridesResettingRef.current = false;
      setOverridesResetting(false);
    }
  };

  return {
    overrides,
    overridesLoading,
    overridesError,
    overrideSaving,
    overridesResetting,
    overrideSavingRef,
    overridesResettingRef,
    overrideEnabled,
    handleToggleOverride,
    handleResetOverrides,
    resetOverrides,
  };
}

type TerminalOverridesState = ReturnType<typeof useTerminalOverrides>;

/** Device binding for the terminal being edited (ADR #4 Phase 3). */
function useDeviceBinding(sessionToken: string, editingId: string | null, l10n: L10n, writeSuperseded: (token: string) => boolean) {
  // Device binding (ADR #4 Phase 3)
  const [binding, setBinding] = useState<DeviceBindingDto | null>(null);
  const [bindingLoading, setBindingLoading] = useState(false);
  const [bindingStores, setBindingStores] = useState<LocationProfile[]>([]);
  const [bindingInstances, setBindingInstances] = useState<WorkspaceDto[]>([]);
  const [selectedStoreId, setSelectedStoreId] = useState('');
  const [selectedInstanceId, setSelectedInstanceId] = useState('');
  const [bindingSaving, setBindingSaving] = useState(false);
  /** Synchronous mirror of `bindingSaving`, SHARED by bind and clear — see their guards. */
  const bindingSavingRef = useRef(false);
  const [bindingError, setBindingError] = useState<string | null>(null);
  // The INSTANCE list's own read. `bindingError` covers the binding read; without this
  // the instance read's failure was invisible, so an unanswered list looked exactly like
  // a store with no instances.
  const [instancesError, setInstancesError] = useState<string | null>(null);


  const resetBinding = useCallback(() => {
    setBinding(null);
    setBindingError(null);
    setInstancesError(null);
  }, []);

  // Load device binding + stores when the edit modal opens for a terminal.
  useEffect(() => {
    if (!editingId) {
      setBinding(null);
      setBindingStores([]);
      setBindingInstances([]);
      setSelectedStoreId('');
      setSelectedInstanceId('');
      return;
    }
    let cancelled = false;
    (async () => {
      setBindingLoading(true);
      setBindingError(null);
      try {
        const [b, stores] = await Promise.all([
          getDeviceBindingScoped(sessionToken, editingId),
          listLocationsScoped(sessionToken),
        ]);
        if (!cancelled) {
          // asObject for the binding: it is read field-by-field right here, and
          // an absent payload must not reach those reads (utils/ipc-payload).
      // asArray for the store list: the render maps it below.
          const binding = asObject<typeof b>(b);
          setBinding(binding);
          setBindingStores(asArray<typeof stores[number]>(stores));
          if (binding?.boundStoreId) {
            setSelectedStoreId(binding.boundStoreId);
            // Load instances for the bound store (audit-open-findings: session-scoped,
            // never a hardcoded role-owner claim).
            try {
              const instances = sessionToken
                ? await listWorkspacesForStoreScoped(sessionToken, binding.boundStoreId)
                : [];
              if (!cancelled) {
                // Coerce too: an absent instance list must not reach the render's map.
                setBindingInstances(asArray(instances));
                if (binding.boundInstanceId) setSelectedInstanceId(binding.boundInstanceId);
              }
            } catch {
              // An UNANSWERED instance read is not an empty store. Without this the
              // "— Select instance —" placeholder is byte-identical to a store that
              // genuinely has no instances, Bind stays disabled, and `bindingError`
              // stays null so no alert renders — the outer catch reports, this inner one
              // swallowed the only failure the operator needed to know about.
              if (!cancelled) {
                setBindingInstances([]);
                setInstancesError(l10n.getString('terminal-error-instances-load'));
              }
            }
          }
        }
      } catch {
        if (!cancelled) setBindingError(l10n.getString('terminal-error-binding-load'));
      } finally {
        if (!cancelled) setBindingLoading(false);
      }
    })();
    return () => { cancelled = true; };
  }, [editingId, l10n, sessionToken]);

  // Load instances when the selected store changes.
  useEffect(() => {
    if (!selectedStoreId || !editingId) {
      setBindingInstances([]);
      setSelectedInstanceId('');
      return;
    }
    let cancelled = false;
    (async () => {
      try {
        const instances = sessionToken
          ? await listWorkspacesForStoreScoped(sessionToken, selectedStoreId)
          : [];
        if (!cancelled) {
          // Coerce like the sibling read above: an absent payload must not reach the map.
          const list = asArray(instances);
          setBindingInstances(list);
          setSelectedInstanceId((prev) =>
            list.some((i) => i.instance_id === prev) ? prev : '',
          );
          setInstancesError(null);
        }
      } catch {
        if (!cancelled) {
          setBindingInstances([]);
          // Clear the selection too, like the success arm does for an
          // instance the new store does not offer: emptying the option list
          // only blanks the DOM value, so Bind stayed armed with the
          // PREVIOUS store's instance id against the newly chosen store.
          setSelectedInstanceId('');
          setInstancesError(l10n.getString('terminal-error-instances-load'));
        }
      }
    })();
    return () => { cancelled = true; };
  }, [selectedStoreId, editingId, sessionToken, l10n]);

  const handleBind = async () => {
    if (!editingId || !selectedStoreId || !selectedInstanceId) return;
    // Re-entry guard: the write is an upsert of one (terminal, store, instance) triple, so a
    // replay cannot bind anything twice -- but two runs share one `bindingError`, so the
    // second can report a failure over a binding that landed.
    if (bindingSavingRef.current) return;
    bindingSavingRef.current = true;
    setBindingSaving(true);
    setBindingError(null);
    try {
      await setDeviceBindingScoped(sessionToken, editingId, selectedStoreId, selectedInstanceId);
      if (writeSuperseded(sessionToken)) return;
      const b = await getDeviceBindingScoped(sessionToken, editingId);
      if (writeSuperseded(sessionToken)) return;
      setBinding(b);
    } catch {
      if (writeSuperseded(sessionToken)) return;
      setBindingError(l10n.getString('terminal-error-binding-save'));
    } finally {
      bindingSavingRef.current = false;
      setBindingSaving(false);
    }
  };

  const handleClearBinding = async () => {
    if (!editingId) return;
    // Shares handleBind's ref on purpose: both write the SAME binding through the same
    // slot, so a bind and a clear racing each other is the state this must prevent. An
    // ordinary tap still passes, because the first handler clears the ref in `finally`.
    if (bindingSavingRef.current) return;
    bindingSavingRef.current = true;
    setBindingSaving(true);
    setBindingError(null);
    try {
      await clearDeviceBindingScoped(sessionToken, editingId);
      if (writeSuperseded(sessionToken)) return;
      setBinding({ bounded: false, boundStoreId: null, boundInstanceId: null, signatureValid: false });
      setSelectedStoreId('');
      setSelectedInstanceId('');
    } catch {
      if (writeSuperseded(sessionToken)) return;
      setBindingError(l10n.getString('terminal-error-binding-clear'));
    } finally {
      bindingSavingRef.current = false;
      setBindingSaving(false);
    }
  };

  return {
    binding,
    bindingLoading,
    bindingStores,
    bindingInstances,
    selectedStoreId,
    setSelectedStoreId,
    selectedInstanceId,
    setSelectedInstanceId,
    bindingSaving,
    bindingSavingRef,
    bindingError,
    instancesError,
    handleBind,
    handleClearBinding,
    resetBinding,
  };
}

type DeviceBindingState = ReturnType<typeof useDeviceBinding>;

/** C2.2: non-blocking banner when the tier's register limit is reached. */
function TerminalLimitBanner({ atTerminalLimit, caps, locale, l10n }: {
  atTerminalLimit: boolean;
  caps: Caps;
  locale: string;
  l10n: L10n;
}) {
  if (!atTerminalLimit) return null;
  return (
    <div className="terminal-limit-banner" role="note">
      <span>{l10n.getString('terminal-limit-reached', { limit: caps?.maxPosInstances ?? 0 })}</span>
      <Button variant="primary" size="sm" onClick={() => openUpgradePricing(locale, 'pro')}>
        {l10n.getString('terminal-limit-upgrade-cta')}
      </Button>
    </div>
  );
}

/** The terminal table, or its loading / error / empty state. */
function TerminalListSection({ loading, loadError, terminals, numLocale, storeTz, l10n, load, openCreate, openEdit, openDelete }: {
  loading: boolean;
  loadError: string | null;
  terminals: TerminalDto[];
  numLocale: string;
  storeTz: string | null;
  l10n: L10n;
  load: () => void;
  openCreate: () => void;
  openEdit: (terminal: TerminalDto) => void;
  openDelete: (terminal: TerminalDto) => void;
}) {
  return loading ? (
        <div className="terminal-mgmt-loading-skeleton" aria-hidden="true">
          <div className="terminal-mgmt-header">
            <Skeleton variant="block" width="14rem" height="1.75rem" />
            <Skeleton variant="block" width="9rem" height="2.25rem" />
          </div>
          <div className="terminal-mgmt-table-wrap">
            <table className="terminal-mgmt-table" aria-hidden="true">
              <thead>
                <tr>
                  {['Name', 'Device ID', 'Status', 'Last Seen', 'Created', ''].map((_, i) => (
                    <th key={i}><Skeleton variant="text" width={i < 5 ? '5rem' : '3rem'} height="0.75rem" /></th>
                  ))}
                </tr>
              </thead>
              <tbody>{[0, 1, 2, 3].map((r) => (
                  <tr key={r}>
                    <td><Skeleton variant="text" width="7rem" height="0.875rem" /></td>
                    <td><Skeleton variant="text" width="6rem" height="0.75rem" /></td>
                    <td><Skeleton variant="block" width="4rem" height="1.125rem" style={{ borderRadius: 'var(--radius-full)' }} /></td>
                    <td><Skeleton variant="text" width="7rem" height="0.75rem" /></td>
                    <td><Skeleton variant="text" width="7rem" height="0.75rem" /></td>
                    <td>
                      <div className="terminal-mgmt-cell-actions">
                        <Skeleton variant="block" width="3rem" height="1.375rem" />
                        <Skeleton variant="block" width="3rem" height="1.375rem" />
                      </div>
                    </td>
                  </tr>
                ))}
    </tbody>
            </table>
          </div>
        </div>
      ) : loadError ? (
        <Card shadow="sm">
          <div className="terminal-mgmt-empty">
            <Localized id="terminal-management-error">
              <p>Failed to load terminals. Please try again.</p>
            </Localized>
            <Localized id="terminal-management-retry">
              <Button variant="secondary" onClick={load}>Retry</Button>
            </Localized>
          </div>
        </Card>
      ) : terminals.length === 0 ? (
        <Card shadow="sm">
          <EmptyState
            region="table"
            icon={<NoTerminalsIcon />}
            title={requiredLocalized(l10n, 'terminal-management-empty')}
            action={{
              label: requiredLocalized(l10n, 'terminal-register'),
              onClick: openCreate,
            }}
          />
        </Card>
      ) : (
        <div className="terminal-mgmt-table-wrap">
          <table className="terminal-mgmt-table" aria-label={l10n.getString('terminal-table-label')}>
            <thead>
              <tr>
                <Localized id="terminal-name"><th>Name</th></Localized>
                <Localized id="terminal-device-id"><th>Device ID</th></Localized>
                <Localized id="terminal-status"><th>Status</th></Localized>
                <Localized id="terminal-last-seen"><th>Last Seen</th></Localized>
                <Localized id="terminal-created"><th>Created</th></Localized>
                <Localized id="terminal-col-actions" attrs={{ "aria-label": true }}>
                  <th> </th>
                </Localized>
              </tr>
            </thead>
            <tbody>{terminals.map((terminal) => (
                <tr key={terminal.id}>
                  <td className="terminal-mgmt-cell-name">
                    {terminal.name}
                    {terminal.code && (
                      <span
                        className="terminal-mgmt-code-badge"
                        style={{
                          marginLeft: 6,
                          fontSize: '0.75rem',
                          fontFamily: 'monospace',
                          fontWeight: 'normal',
                          opacity: 0.75,
                        }}
                      >
                        #{terminal.code}
                      </span>
                    )}
                  </td>
                  <td className="terminal-mgmt-cell-device-id">{terminal.deviceId}</td>
                  <td>
                    {terminal.isActive ? (
                      <Localized id="terminal-is-active">
                        <span className="terminal-mgmt-status-active">Active</span>
                      </Localized>
                    ) : (
                      <Localized id="terminal-is-inactive">
                        <span className="terminal-mgmt-status-inactive">Inactive</span>
                      </Localized>
                    )}
                  </td>
                  <td className="terminal-mgmt-cell-last-seen">
                    {terminal.lastSeenAt ? formatDate(terminal.lastSeenAt, numLocale, storeTz) : (
                      <Localized id="terminal-never">
                        <span>Never</span>
                      </Localized>
                    )}
                  </td>
                  <td className="terminal-mgmt-cell-created">{formatDate(terminal.createdAt, numLocale, storeTz)}</td>
                  <td>
                    <div className="terminal-mgmt-cell-actions">
                    <Localized id="terminal-edit-action" attrs={{ "aria-label": true }} vars={{ name: terminal.name }}>
                      <button
                        type="button"
                        className="terminal-mgmt-action-btn"
                        onClick={() => openEdit(terminal)}
                      >
                        <Localized id="terminal-edit-action"><span>Edit</span></Localized>
                      </button>
                    </Localized>
                    <Localized id="terminal-delete-action" attrs={{ "aria-label": true }} vars={{ name: terminal.name }}>
                      <button
                        type="button"
                        className="terminal-mgmt-action-btn terminal-mgmt-action-btn--danger"
                        onClick={() => openDelete(terminal)}
                      >
                        <Localized id="terminal-delete-action"><span>Delete</span></Localized>
                      </button>
                    </Localized>
                    </div>
                  </td>
                </tr>
              ))}
    </tbody>
          </table>
        </div>
      );
}


/** Feature Overrides — edit mode only. */
function FeatureOverridesPanel({ l10n, overridesState }: {
  l10n: L10n;
  overridesState: TerminalOverridesState;
}) {
  const {
    overrides, overridesLoading, overridesError, overrideSaving,
    overridesResetting, overrideEnabled, handleToggleOverride,
    handleResetOverrides,
  } = overridesState;
  return (
      <div className="terminal-mgmt-feature-overrides">
        <Localized id="terminal-feature-overrides">
          <h3 className="terminal-mgmt-feature-overrides-title">
            Feature Overrides
          </h3>
        </Localized>
        {overridesLoading ? (
          <div className="terminal-mgmt-overrides-skeleton" aria-hidden="true">
            {[0, 1, 2].map((groupIdx) => (
              <div key={groupIdx} className="terminal-mgmt-skeleton-group">
                <div className="terminal-mgmt-feature-group-header">
                  <Skeleton width="4rem" height="0.75rem" />
                  <Skeleton width="3rem" height="0.75rem" />
                </div>
                <div className="terminal-mgmt-feature-group-items">
                  {[0, 1].map((rowIdx) => (
                    <div key={rowIdx} className="terminal-mgmt-skeleton-toggle-row">
                      <Skeleton width="60%" height="0.875rem" />
                      <Skeleton variant="block" width="2.25rem" height="1.375rem" style={{ borderRadius: '0.6875rem' }} />
                    </div>
                  ))}
                </div>
              </div>
            ))}
          </div>
        ) : (
          <div className="terminal-mgmt-feature-groups">
            {FEATURE_GROUPS.map((group) => {
              const groupOverrides = group.keys.filter((k) =>
                overrideEnabled(k) !== undefined,
              );
              return (
                <div key={group.label} className="terminal-mgmt-feature-group">
                  <div className="terminal-mgmt-feature-group-header">
                    <span className="terminal-mgmt-feature-group-label">
                      {l10n.getString(group.i18nKey)}
                    </span>
                    {groupOverrides.length > 0 && (
                      <span className="terminal-mgmt-feature-group-count">
                        {requiredLocalized(l10n, 'terminal-overrides-count', { count: groupOverrides.length })}
                      </span>
                    )}
                  </div>
                  <div className="terminal-mgmt-feature-group-items">
                    {group.keys.map((featureKey) => (
                      <FeatureOverrideRow
                        key={featureKey}
                        featureKey={featureKey}
                        enabled={overrideEnabled(featureKey)}
                        disabled={overrideSaving || overridesResetting || overridesLoading}
                        label={featureLabel(featureKey)}
                        ariaLabel={l10n.getString('terminal-override-aria', {
                          feature: featureLabel(featureKey),
                        })}
                        onToggle={handleToggleOverride}
                      />
                    ))}
                  </div>
                </div>
              );
            })}
          </div>
        )}
        {overridesError && (
          <div className="terminal-mgmt-error" role="alert">
            <span>{overridesError}</span>
          </div>
        )}
        {overrides.length > 0 && (
          <div className="terminal-mgmt-reset-overrides">
            <Localized id="terminal-reset-overrides">
              <Button variant="ghost" size="sm" disabled={overridesResetting || overrideSaving} onClick={handleResetOverrides}>
                Reset all overrides
              </Button>
            </Localized>
          </div>
        )}
      </div>
  );
}

/** Device Binding (ADR #4 Phase 3) — edit mode only. */
function DeviceBindingPanel({ l10n, bindingState }: {
  l10n: L10n;
  bindingState: DeviceBindingState;
}) {
  const {
    binding, bindingLoading, bindingStores, bindingInstances,
    selectedStoreId, setSelectedStoreId, selectedInstanceId,
    setSelectedInstanceId, bindingSaving, bindingError, instancesError,
    handleBind, handleClearBinding,
  } = bindingState;
  return (
      <div className="terminal-mgmt-feature-overrides">
        <h3 className="terminal-mgmt-feature-overrides-title">
          <Localized id="terminal-binding-title">Device Binding</Localized>
        </h3>
        {bindingLoading ? (
          <div className="terminal-mgmt-binding-skeleton" aria-hidden="true">
            <div className="terminal-mgmt-skeleton-binding-info">
              <Skeleton width="70%" height="0.875rem" />
              <Skeleton width="50%" height="0.75rem" style={{ marginTop: '0.25rem' }} />
            </div>
            <div className="terminal-mgmt-binding-fields">
              <div className="terminal-mgmt-skeleton-field">
                <Skeleton width="3rem" height="0.875rem" />
                <Skeleton variant="block" width="100%" height="2.375rem" style={{ borderRadius: 'var(--radius-lg)' }} />
              </div>
              <div className="terminal-mgmt-skeleton-field">
                <Skeleton width="5rem" height="0.875rem" />
                <Skeleton variant="block" width="100%" height="2.375rem" style={{ borderRadius: 'var(--radius-lg)' }} />
              </div>
            </div>
            <div className="terminal-mgmt-binding-actions">
              <Skeleton variant="block" width="7rem" height="2rem" style={{ borderRadius: 'var(--radius-lg)' }} />
            </div>
          </div>
        ) : (
          <>
            {binding?.bounded && (
              <div className="terminal-mgmt-binding-info">
                <p>
                  <Localized id="terminal-binding-bound-store">Bound to store:</Localized> <strong>{binding.boundStoreId}</strong>
                  {binding.boundInstanceId && (<> &middot; <Localized id="terminal-binding-instance-conjunction">instance:</Localized> <strong>{binding.boundInstanceId}</strong></>)}
                </p>
                <p className={binding.signatureValid ? 'terminal-mgmt-status-active' : 'terminal-mgmt-status-inactive'}>
                  <Localized id="terminal-binding-signature">Signature:</Localized> {binding.signatureValid ? requiredLocalized(l10n, 'terminal-binding-valid') : requiredLocalized(l10n, 'terminal-binding-invalid')}
                </p>
              </div>
            )}
            <div className="terminal-mgmt-binding-fields">
              <label className="terminal-mgmt-field terminal-mgmt-field--horizontal" htmlFor="bind-store">
                <span className="terminal-mgmt-label"><Localized id="terminal-binding-store-label">Store</Localized></span>
                <select
                  id="bind-store"
                  className="terminal-mgmt-input"
                  value={selectedStoreId}
                  onChange={(e) => setSelectedStoreId(e.target.value)}
                >
                  <option value="">{requiredLocalized(l10n, 'terminal-binding-select-store')}</option>
                  {bindingStores.map((s) => (
                    <option key={s.id} value={s.id}>{s.name}{s.is_primary ? ` ${requiredLocalized(l10n, 'terminal-binding-primary')}` : ''}</option>
                  ))}
                </select>
              </label>
              <label className="terminal-mgmt-field terminal-mgmt-field--horizontal" htmlFor="bind-instance">
                <span className="terminal-mgmt-label"><Localized id="terminal-binding-instance-label">Workspace Instance</Localized></span>
                <select
                  id="bind-instance"
                  className="terminal-mgmt-input"
                  value={selectedInstanceId}
                  onChange={(e) => setSelectedInstanceId(e.target.value)}
                  disabled={!selectedStoreId}
                >
                  <option value="">{requiredLocalized(l10n, 'terminal-binding-select-instance')}</option>
                  {bindingInstances.map((i) => (
                    <option key={i.instance_id} value={i.instance_id}>{i.name} ({i.type_key})</option>
                  ))}
                </select>
              </label>
            </div>
            <div className="terminal-mgmt-binding-actions">
              <Button
                variant="primary"
                size="sm"
                loading={bindingSaving}
                disabled={!selectedStoreId || !selectedInstanceId}
                onClick={handleBind}
              >
                {binding?.bounded ? requiredLocalized(l10n, 'terminal-binding-update') : requiredLocalized(l10n, 'terminal-binding-bind')}
              </Button>
              {binding?.bounded && (
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={bindingSaving}
                  onClick={handleClearBinding}
                >
                  <Localized id="terminal-binding-clear">Clear Binding</Localized>
                </Button>
              )}
            </div>
          </>
        )}
        {bindingError && (
          <div className="terminal-mgmt-error" role="alert">
            <span>{bindingError}</span>
          </div>
        )}
        {instancesError && (
          <div className="terminal-mgmt-error" role="alert">
            <span>{instancesError}</span>
          </div>
        )}
      </div>
  );
}

/** Add/Edit modal: form fields, plus overrides and binding when editing. */
function TerminalEditModal({ open, isEditing, form, setForm, formError, saving, l10n, overridesState, bindingState, onClose, onSave }: {
  open: boolean;
  isEditing: boolean;
  form: FormData;
  setForm: Dispatch<SetStateAction<FormData>>;
  formError: string | null;
  saving: boolean;
  l10n: L10n;
  overridesState: TerminalOverridesState;
  bindingState: DeviceBindingState;
  onClose: () => void;
  onSave: () => void;
}) {
  return (
    <SettingsPopup
      open={open}
      onClose={onClose}
      title={l10n.getString(isEditing ? 'terminal-edit-title' : 'terminal-register-title')}
      error={formError}
      saving={saving}
      onSave={onSave}
      saveLabel={l10n.getString(isEditing ? 'terminal-save' : 'terminal-register-action')}
      saveDisabled={!form.name.trim() || !form.deviceId.trim()}
      cancelLabel={l10n.getString('terminal-cancel')}
      size="lg"
    >
      {/* Name */}
      <label className="terminal-mgmt-field terminal-mgmt-field--horizontal" htmlFor="terminal-field-name" aria-label={l10n.getString('terminal-field-name-aria')}>
        <Localized id="terminal-name-label">
          <span className="terminal-mgmt-label">Terminal name</span>
        </Localized>
        <Localized id="terminal-name-placeholder" attrs={{ placeholder: true }}>
          <input
            className="terminal-mgmt-input"
            type="text"
            id="terminal-field-name"
            value={form.name}
            onChange={(e) => setForm((prev) => ({ ...prev, name: e.target.value }))}
            placeholder="e.g. Front Counter"
            autoComplete="off"
          />
        </Localized>
      </label>

      {/* Device ID */}
      <label className="terminal-mgmt-field terminal-mgmt-field--horizontal" htmlFor="terminal-field-device-id" aria-label={l10n.getString('terminal-field-device-id-aria')}>
        <Localized id="terminal-device-id-label">
          <span className="terminal-mgmt-label">Device identifier</span>
        </Localized>
        <Localized id="terminal-device-id-placeholder" attrs={{ placeholder: true }}>
          <input
            className="terminal-mgmt-input"
            type="text"
            id="terminal-field-device-id"
            value={form.deviceId}
            onChange={(e) => setForm((prev) => ({ ...prev, deviceId: e.target.value }))}
            placeholder="e.g. hostname or MAC address"
            autoComplete="off"
          />
        </Localized>
      </label>

      {/* Secret — only for register */}
      {!isEditing && (
        <label className="terminal-mgmt-field terminal-mgmt-field--horizontal" htmlFor="terminal-field-secret" aria-label={l10n.getString('terminal-field-secret-aria')}>
          <Localized id="terminal-secret-label">
            <span className="terminal-mgmt-label">Optional shared secret for sync authentication</span>
          </Localized>
          <input
            className="terminal-mgmt-input"
            type="password"
            id="terminal-field-secret"
            value={form.terminalSecret}
            onChange={(e) => setForm((prev) => ({ ...prev, terminalSecret: e.target.value }))}
            autoComplete="off"
          />
        </label>
      )}

      {/* Metadata */}
      <label className="terminal-mgmt-field terminal-mgmt-field--horizontal" htmlFor="terminal-field-metadata" aria-label={l10n.getString('terminal-field-metadata-aria')}>
        <Localized id="terminal-metadata-label">
          <span className="terminal-mgmt-label">Optional JSON metadata</span>
        </Localized>
        <textarea
          className="terminal-mgmt-input terminal-mgmt-textarea"
          id="terminal-field-metadata"
          value={form.metadata}
          onChange={(e) => setForm((prev) => ({ ...prev, metadata: e.target.value }))}
          rows={3}
        />
      </label>

      {/* Active toggle — only for edit */}
      {isEditing && (
        <div className="terminal-mgmt-checkbox-wrap">
          <input
            className="terminal-mgmt-checkbox"
            type="checkbox"
            id="terminal-field-active"
            checked={form.isActive}
            onChange={(e) => setForm((prev) => ({ ...prev, isActive: e.target.checked }))}
          />
          <Localized id="terminal-is-active">
            <label className="terminal-mgmt-checkbox-label" htmlFor="terminal-field-active">
              Active
            </label>
          </Localized>
        </div>
      )}

      {isEditing && (
        <FeatureOverridesPanel l10n={l10n} overridesState={overridesState} />
      )}

      {isEditing && (
        <DeviceBindingPanel l10n={l10n} bindingState={bindingState} />
      )}
    </SettingsPopup>
  );
}

/** Delete confirmation modal. */
function TerminalDeleteModal({ deleteTarget, deleting, l10n, closeDelete, handleDelete }: {
  deleteTarget: TerminalDto | null;
  deleting: boolean;
  l10n: L10n;
  closeDelete: () => void;
  handleDelete: () => void;
}) {
  return (
    <SettingsPopup
        open={deleteTarget !== null}
        onClose={closeDelete}
        title={l10n.getString('terminal-delete-title')}
        onSave={handleDelete}
        saveLabel={l10n.getString('terminal-delete')}
        cancelLabel={l10n.getString('terminal-cancel')}
        saving={deleting}
        size="sm"
        footer={
          <>
            <Localized id="terminal-cancel">
              <Button variant="ghost" onClick={closeDelete} disabled={deleting}>
                Cancel
              </Button>
            </Localized>
            <Button variant="danger" loading={deleting} onClick={handleDelete}>
              <Localized id="terminal-delete"><span>Delete</span></Localized>
            </Button>
          </>
        }
      >
        <Localized id="terminal-delete-confirm" vars={{ name: deleteTarget?.name ?? '' }}>
          <p>Are you sure you want to delete terminal &quot;{deleteTarget?.name ?? ''}&quot;? This action cannot be undone.</p>
        </Localized>
    </SettingsPopup>
  );
}
