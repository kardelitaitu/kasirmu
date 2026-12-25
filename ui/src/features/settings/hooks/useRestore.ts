//! Restore-from-backup state for Settings -> Data Management (C8 slice S5b).
//!
//! # What this drives
//!
//! The restore tab: lists the backup generations beside the live database with
//! their verdicts, and lets an operator request a restore of one. **It does not
//! perform a restore.** The request is written to `<db>.restore-request.json`
//! and consumed by the BOOT path on the next start, before anything opens the
//! database — that separation is the whole point of the D5 safe-mode design,
//! so nothing here may present the restore as immediate. The copy says so; do
//! not "improve" it into "Restore now".
//!
//! # The one rule this file exists to enforce
//!
//! `restore_prepare` requires the operator to TYPE the store name that the
//! CANDIDATE carries, and the bridge deliberately does not echo the expected
//! name back — "the confirmation is only a real barrier if the answer is not in
//! the error" (`crates/kasirmu-bridge/src/data/restore.rs:209-210`).
//!
//! So this hook must never pre-fill, suggest, or display that name. It is not
//! in `RestoreCandidate`, it is not derived from the live store, and the input
//! starts empty and is cleared on every open and every close. A future
//! contributor "helpfully" seeding it from the live session would turn a
//! deliberate barrier into a copy-paste, which is exactly the failure this
//! comment is here to prevent. The mismatch error copy is likewise generic on
//! purpose: echoing the real name would leak the answer just as surely.

import { useCallback, useEffect, useRef, useState } from 'react';
import { useLocalization } from '@fluent/react';
import { useToast } from '@/components/Toast';
import {
  listRestoreCandidates,
  getRestoreStatus,
  prepareRestore,
  type RestoreCandidate,
  type RestoreStatus,
} from '@/api/data';
import { isTabletShell } from '@/utils/shellKind';
import { errorDetail, parseAppError } from '@/utils/app-error';

/** Everything the restore tab renders. */
export interface RestoreState {
  /**
   * The same three states as `status` below, and for the same reason:
   *   RestoreCandidate[] -> the read ANSWERED
   *   undefined          -> the read never answered; it FAILED
   * Collapsing the failure to `[]` rendered "No backup generations were found beside the
   * database." — a flat claim about the disk — over a read that never came back. The
   * status read in this same object already told the two apart.
   */
  candidates: RestoreCandidate[] | undefined;
  loading: boolean;
  /**
   * Three states, and the third is the one that matters — the same shape
   * `BackupInfo.lastBackup` uses, for the same reason:
   *   RestoreStatus -> the read ANSWERED
   *   undefined     -> the read never answered; it FAILED
   * 'Nothing is pending' and 'we could not find out' are different claims, and
   * only the first may be rendered as a clean state.
   */
  status: RestoreStatus | undefined;
  submitting: boolean;
  /** The candidate the operator opened the confirmation for, if any. */
  confirming: RestoreCandidate | null;
  /** The typed store-name confirmation. Never seeded — see the module doc. */
  confirmName: string;
}

const INITIAL: RestoreState = {
  candidates: [],
  loading: true,
  status: undefined,
  submitting: false,
  confirming: null,
  confirmName: '',
};

/** Map a bridge verdict wire name to its Fluent id. */
export function verdictId(verdict: string): string {
  switch (verdict) {
    case 'Acceptable':
      return 'data-mgmt-restore-verdict-acceptable';
    case 'OlderButAcceptable':
      return 'data-mgmt-restore-verdict-older';
    case 'NewerThanThisBuild':
      return 'data-mgmt-restore-verdict-newer';
    default:
      // 'Corrupt' and any unrecognised value. An unknown verdict is not
      // restorable, so treating it as the corrupt copy is the honest default:
      // it understates usability rather than overstating it.
      return 'data-mgmt-restore-verdict-corrupt';
  }
}

/** Format a byte count for display. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/**
 * Owns the restore tab's list, pending-status read and request submission.
 *
 * The whole surface is desktop-only: all three commands are registered by the
 * desktop shell alone, and each resolves a session on the Rust side. On the
 * tablet the calls would be rejected as unknown commands, so the hook skips
 * the fetch and the section renders a not-available state rather than firing a
 * doomed invoke and showing a misleading error — the same reasoning
 * `useBackupStatus` records for its tablet branch.
 */
export function useRestore({ sessionToken, open }: {
  sessionToken: string;
  /** Whether the restore tab is currently mounted. Fetches run on open. */
  open: boolean;
}): {
  restore: RestoreState;
  isAvailable: boolean;
  refresh: () => void;
  startConfirm: (candidate: RestoreCandidate) => void;
  cancelConfirm: () => void;
  setConfirmName: (name: string) => void;
  submit: () => Promise<void>;
} {
  const { l10n } = useLocalization();
  const { addToast } = useToast();
  const [restore, setRestore] = useState<RestoreState>(INITIAL);
  // Re-entry guard for the one write on this surface. `submitting` drives the button's
  // `loading` prop, and React commits it on its NEXT render -- after the second submit of
  // a real double tap. MEASURED: two calls in one batch both reach the write
  // (useRestore.test.tsx 'writes the restore request once for a double submit').
  //
  // The consequence is not a duplicate row. The bridge writes
  // `<db>.restore-request.json` with `std::fs::write` UNCONDITIONALLY
  // (crates/kasirmu-bridge/src/data/restore.rs:256), so the second write REPLACES the first
  // and the LAST WRITE WINS. That pending request is what runs on the next boot, so a double
  // submit -- or an operator who picks another generation while the first is in flight --
  // silently changes WHICH GENERATION gets restored, and the banner would show only one
  // pending request. A ref, not the state, because only the ref is authoritative at the
  // moment the second submit runs.
  const submitPendingRef = useRef(false);
  const [reloadKey, setReloadKey] = useState(0);

  const isAvailable = !isTabletShell() && sessionToken !== '';

  // ── Load the generations and the pending status ────────────────

  useEffect(() => {
    if (!open || !isAvailable) return;
    let cancelled = false;
    setRestore((prev) => ({ ...prev, loading: true }));

    // Both reads are independent; a failure of one must not blank the other.
    // `allSettled` rather than `all`, so a pending-status read that fails still
    // leaves the generation list on screen.
    void Promise.allSettled([
      listRestoreCandidates(sessionToken),
      getRestoreStatus(sessionToken),
    ]).then(([listResult, statusResult]) => {
      if (cancelled) return;
      setRestore((prev) => ({
        ...prev,
        loading: false,
        candidates:
          listResult.status === 'fulfilled' ? listResult.value.candidates : undefined,
        // A rejected read leaves `status` undefined = never answered, which the
        // section renders as 'unknown' rather than 'nothing pending'.
        status: statusResult.status === 'fulfilled' ? statusResult.value : undefined,
      }));
      if (listResult.status === 'rejected') {
        addToast({ message: l10n.getString('data-mgmt-toast-restore-fail'), type: 'error' });
      }
    });

    return () => {
      cancelled = true;
    };
    // `l10n` and `addToast` stay out, matching useBackupStatus: `l10n` is not
    // reliably stable in this codebase, and listing it would refetch on every
    // locale change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, isAvailable, sessionToken, reloadKey]);

  const refresh = useCallback(() => setReloadKey((k) => k + 1), []);

  // ── Confirmation ───────────────────────────────────────────────

  const startConfirm = useCallback((candidate: RestoreCandidate) => {
    // confirmName is reset here, never carried over from a previous open.
    setRestore((prev) => ({ ...prev, confirming: candidate, confirmName: '' }));
  }, []);

  const cancelConfirm = useCallback(() => {
    setRestore((prev) => ({ ...prev, confirming: null, confirmName: '' }));
  }, []);

  const setConfirmName = useCallback((name: string) => {
    setRestore((prev) => ({ ...prev, confirmName: name }));
  }, []);

  // ── Submit ─────────────────────────────────────────────────────

  const submit = useCallback(async () => {
    const candidate = restore.confirming;
    if (!candidate) return;
    // Block an empty confirmation before spending an IPC roundtrip: the bridge
    // would refuse it anyway, but its refusal is the generic mismatch error and
    // an empty field is a clearer thing to catch here.
    if (restore.confirmName.trim() === '') return;
    if (submitPendingRef.current) return;
    submitPendingRef.current = true;

    setRestore((prev) => ({ ...prev, submitting: true }));
    try {
      await prepareRestore(sessionToken, {
        candidate_path: candidate.path,
        confirm_store_name: restore.confirmName.trim(),
      });
      submitPendingRef.current = false;
      setRestore((prev) => ({
        ...prev,
        submitting: false,
        confirming: null,
        confirmName: '',
      }));
      addToast({ message: l10n.getString('data-mgmt-toast-restore-success'), type: 'success' });
      refresh();
    } catch (err) {
      // ONLY THE CONFIRMATION BARRIER IS ABOUT THE NAME (RESTORE-REFUSAL-BLAMES-THE-NAME-01).
      // restore.rs refuses a mismatch, a corrupt candidate, a candidate with no store
      // name, a path outside the store, insufficient disk space and a lost permission
      // with DIFFERENT errors — but this catch used to toast the store-name copy for
      // every one of them. An operator who copied the name from the candidate was then
      // told to fix the one field that was right, and retried it forever while the real
      // cause (a full disk, a dead candidate) went unread.
      //
      // The barrier's refusal is the only message that names it, and it deliberately
      // names no EXPECTED value, so matching it neither leaks the answer nor depends on
      // the candidate. Everything else gets the neutral copy, with the diagnostic detail
      // attached so the true cause is still one tap away.
      submitPendingRef.current = false;
      setRestore((prev) => ({ ...prev, submitting: false }));
      const typed = parseAppError(err);
      const raw =
        typed && 'message' in typed && typeof typed.message === 'string'
          ? typed.message
          : err instanceof Error
            ? err.message
            : '';
      const isNameMismatch = raw.includes('does not match the name the candidate carries');
      const detail = errorDetail(err);
      addToast({
        message: l10n.getString(
          isNameMismatch ? 'data-mgmt-toast-restore-store-mismatch' : 'data-mgmt-toast-restore-refused',
        ),
        type: 'error',
        ...(detail ? { detail } : {}),
      });
      // The typed name stays on screen either way, so a real mismatch can be corrected
      // without reopening the dialog.
    }
  }, [addToast, l10n, refresh, restore.confirmName, restore.confirming, sessionToken]);

  return {
    restore,
    isAvailable,
    refresh,
    startConfirm,
    cancelConfirm,
    setConfirmName,
    submit,
  };
}
