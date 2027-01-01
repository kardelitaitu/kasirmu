import { parseAppError, redactDiagnostic } from '@/utils/app-error';

/**
 * Operator-facing text for a refused local-API door call. The
 * backend raises validation/tier/bind/cap refusals as
 * `AppError::Invalid` with a message written for the operator (the
 * remedy is named in it), so that one kind is surfaced — redacted
 * and capped. Every other typed kind (internal, permission,
 * session) collapses to the localized fallback: raw backend text
 * must never render (app-error.ts). A plain `Error` only comes from
 * the dev-mock, which mirrors the same operator messages.
 */
export function operatorErrorMessage(err: unknown, fallback: string): string {
  const typed = parseAppError(err);
  if (typed) {
    return typed.kind === 'invalid' && typed.message
      ? redactDiagnostic(typed.message).slice(0, 300)
      : fallback;
  }
  if (err instanceof Error && err.message) {
    return redactDiagnostic(err.message).slice(0, 300);
  }
  return fallback;
}

/** ISO timestamp -> its calendar date (YYYY-MM-DD), as minted tokens show. */
export function datePart(iso: string): string {
  return iso.slice(0, 10);
}
