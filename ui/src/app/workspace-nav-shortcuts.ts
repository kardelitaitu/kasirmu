//! Workspace-level keyboard shortcuts for the app shell.
//!
//! Owns the Escape ownership contract between the shell and the two POS
//! workspaces: plain Escape returns to the workspace picker for ordinary
//! workspaces, while `restaurant-pos` and `store-pos` reserve the key so their
//! screens can unwind their own layers (sub-views, sidebars, overlays) instead
//! of throwing away a sale in progress. Ctrl/Cmd+Shift+Escape is the emergency
//! escape that always returns to the picker, even with a modal open.
//!
//! Kept as its own module (rather than a private hook in AppShell.tsx) so the
//! tests exercise the real implementation instead of a hand-copied twin.
import { useEffect } from 'react';
import { isAnyAriaModalOpen, consumeShortcut } from '@/utils/modal-guard';
import { isCommandModifier } from '@/utils/keyboard-modifier';
import { isSidebarOverlayPresented } from './AppLayout';

/** Workspaces whose screens own plain Escape themselves. */
const ESCAPE_OWNING_WORKSPACES: ReadonlySet<string> = new Set(['restaurant-pos', 'store-pos']);

/**
 * Workspace navigation keyboard shortcuts.
 *
 * @param active - the active workspace id, or null when no workspace is open
 * @param onBack - returns to the workspace picker
 */
export function useWorkspaceNavShortcuts(active: string | null, onBack: () => void) {
  useEffect(() => {
    if (!active) return;
    const handler = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        // Ctrl+Shift+Escape (or ⌘+Shift+Escape on macOS) always returns to the
        // picker, bypassing modals.
        if (isCommandModifier(e) && e.shiftKey) {
          consumeShortcut(e);
          onBack();
        } else if (
          !e.defaultPrevented &&
          // The portrait sidebar overlay, while it is presented, is the FIRST
          // Escape owner: AppLayout listens on `document` in the CAPTURE phase
          // and consumes the key, so this branch is normally skipped by
          // `defaultPrevented` above. Asking explicitly states the contract
          // rather than resting on listener order alone — and it closes the tick
          // where the overlay is painted but its effect has not yet attached.
          !isSidebarOverlayPresented() &&
          !isAnyAriaModalOpen() &&
          // The two POS workspaces reserve plain Escape for their own screens
          // (PosScreen.tsx / RetailPosScreen.tsx unwind sub-views, sidebars and
          // overlays on it). Navigating away here would discard the sale in
          // progress — an accidental keypress must never do that.
          !ESCAPE_OWNING_WORKSPACES.has(active)
        ) {
          consumeShortcut(e);
          onBack();
        }
      }
    };
    document.addEventListener('keydown', handler);
    return () => document.removeEventListener('keydown', handler);
  }, [active, onBack]);
}
