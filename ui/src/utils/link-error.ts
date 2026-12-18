/**
 * Names the FTL sentence for a device-link failure.
 *
 * The licence server reports WHY a Google sign-in was refused as a short token in the
 * loopback redirect (`link_error`), and the bridge turns it into one sentence:
 * "the sign-in was not completed (<token>)". The wizard used to show ONE generic sentence
 * for every failure — "Could not sign in with Google" — which reads as a network problem
 * even when the server refused the address deliberately (the deployment admin address is
 * refused for every shop, by design: `apps/license-server/identities.go`).
 *
 * The message is matched, never rendered: only a token from this fixed vocabulary selects a
 * key, so no server text and no backend detail can reach the screen (ERR-05). An unknown or
 * unparseable failure keeps the generic sentence, which is what it is for.
 */
import { parseAppError } from './app-error';

/** Server reason token -> FTL key. Mirrors `identities.go` and `desktop_link_google.go`. */
const REASON_KEYS: Record<string, string> = {
  refused_reserved: 'auth-setup-google-failed-reserved',
  refused_unverified: 'auth-setup-google-failed-unverified',
  refused_mismatch: 'auth-setup-google-failed-org-mismatch',
  conflict: 'auth-setup-google-failed-org-conflict',
  access_denied: 'auth-setup-google-failed-cancelled',
  busy: 'auth-setup-google-failed-busy',
};

/** The token the bridge wraps into `BridgeError::Invalid` (`desktop_link.rs`). */
const REFUSED_RE = /the sign-in was not completed \(([A-Za-z0-9_]+)\)/;

/**
 * The generic sentence, used when nothing more specific is known.
 *
 * Deliberately not named `*_KEY`: `ui/src/__tests__/storageKeyPins.test.ts` scans for
 * constants called `*_KEY` because they are localStorage keys, and this one is an FTL id.
 */
export const GENERIC_LINK_FAILURE = 'auth-setup-google-failed';

/** Resolves the FTL key explaining a failed device link. */
export function linkFailedMessageKey(err: unknown): string {
  // Read the message from the typed shape when there is one, falling back to the raw value.
  // Safe because nothing here renders it: it only selects a key from the fixed table below.
  const typed = parseAppError(err);
  const typedMessage = typed && 'message' in typed ? typed.message : undefined;
  const message =
    typedMessage ?? (err instanceof Error ? err.message : typeof err === 'string' ? err : '');

  const refused = REFUSED_RE.exec(message);
  const byReason = refused?.[1] ? REASON_KEYS[refused[1]] : undefined;
  if (byReason) return byReason;

  // The browser tab never came back. Separate sentence because the operator's next move is
  // different: nothing was refused, the window was probably closed before finishing.
  if (/timed out waiting for the browser/.test(message)) {
    return 'auth-setup-google-failed-no-return';
  }
  return GENERIC_LINK_FAILURE;
}
