// ── Audit Log ─────────────────────────────────────────────────────
//
// Specta H1 (2026-12-25): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same six audit commands). Generated calls route through loggedInvoke.
// Do not hand-mirror these DTOs here. Response DTOs re-export the
// generated `_Serialize` shape (the wire-out form: Option fields are
// present-and-nullable); argument types re-export `_Deserialize`
// (Option/default fields optional).

import { commands } from './generated/tablet';
import type {
  AuditEntryDto_Serialize,
  AuditExportDto,
  AuditLogPageDto_Serialize,
  AuditReviewStatusDto_Serialize,
  ExportAuditLogArgs_Deserialize,
  ExportSecurityEventsArgs_Deserialize,
  ListAuditLogScopedArgs_Deserialize,
  ListSecurityEventsScopedArgs_Deserialize,
  MarkAuditReviewedArgs,
  ReviewCheckpointDto,
} from './generated/tablet';

/** A single audit log entry recording an action performed by a user. */
export type AuditEntryDto = AuditEntryDto_Serialize;
/** Server-filtered, keyset-paginated page of audit entries (AUD-02/AUD-03). */
export type AuditLogPageDto = AuditLogPageDto_Serialize;
/** Arguments for the store-scoped audit query (AUD-01/02/03). */
export type ListAuditLogScopedArgs = ListAuditLogScopedArgs_Deserialize;
/** Same page contract as the general audit query, on purpose (see below). */
export type ListSecurityEventsScopedArgs = ListSecurityEventsScopedArgs_Deserialize;
/** A persisted server-side review checkpoint (AUD-04). */
export type { ReviewCheckpointDto };
/** Latest checkpoint + server-side unreviewed count (AUD-04). */
export type AuditReviewStatusDto = AuditReviewStatusDto_Serialize;
/** Arguments for marking the audit log reviewed (AUD-04). */
export type { MarkAuditReviewedArgs };
/** Arguments for the server-side audit export (AUD-09). */
export type ExportAuditLogArgs = ExportAuditLogArgs_Deserialize;
/** Result of a server-side audit export (AUD-09). */
export type { AuditExportDto };
/** Arguments for the security-event export (owner ruling D61-7, design D84). */
export type SecurityEventExportArgs = ExportSecurityEventsArgs_Deserialize;

/**
 * Server-filtered, keyset-paginated audit log for the session's store
 * (AUD-01/02/03). The session resolves the store and user server-side and
 * `audit:view` is enforced; filtering + counts run in the store DB.
 */
export const listAuditLogScoped = (
  sessionToken: string,
  args: ListAuditLogScopedArgs,
): Promise<AuditLogPageDto> => commands.listAuditLogScoped(sessionToken, args);

// ── Organization-level security trail ─────────────────────────────

/**
 * Server-filtered, keyset-paginated SECURITY trail for the whole
 * organization: logins, failed logins, logouts and staff account changes.
 *
 * Two things differ from `listAuditLogScoped`, and both change what a caller
 * has to do:
 *
 * - It reads the GLOBAL identity database, not the session's store. Staff,
 *   roles and sessions are tenant-global (ADR #4 / ADR #7), so scoping this
 *   trail per store would silently show a subset of who authenticated into
 *   the organization. A store-bound session still sees every store's events,
 *   and there is deliberately no store filter to pass.
 * - A Free-tier session is REFUSED, not shown an empty page: the backend
 *   gates on the audit tier before `audit:view`, and the error is the signal
 *   that the feature is unavailable. Treat an empty list as "no security
 *   events" and nothing else — it does not mean "no access".
 *
 * Not every action in the trail has a display label yet: the catalog in
 * `features/audit/auditCatalog.ts` maps what it maps, and an unmapped action
 * renders as the fallback label rather than failing. The label lives in the
 * shared locale family, so adding one is a shared.ftl change, not a change
 * here.
 */
export const listSecurityEventsScoped = (
  sessionToken: string,
  args: ListSecurityEventsScopedArgs,
): Promise<AuditLogPageDto> => commands.listSecurityEventsScoped(sessionToken, args);

// ── Review checkpoints (AUD-04) ───────────────────────────────────

/** Fetch the session store's latest review checkpoint + unreviewed count. */
export const getAuditReviewStatusScoped = (
  sessionToken: string,
): Promise<AuditReviewStatusDto> => commands.getAuditReviewStatusScoped(sessionToken);

/** Mark the audit log reviewed up to the given high-water mark (AUD-04). */
export const markAuditReviewedScoped = (
  sessionToken: string,
  args: MarkAuditReviewedArgs,
): Promise<ReviewCheckpointDto> => commands.markAuditReviewedScoped(sessionToken, args);

// ── Export (AUD-09) ───────────────────────────────────────────────

/**
 * Export the session store's audit log to CSV (AUD-09). Server-side: the
 * session selects the store and user, `audit:export` is enforced, and an
 * `audit.export` event records the filter scope + row count.
 */
export const exportAuditLogScoped = (
  sessionToken: string,
  args: ExportAuditLogArgs,
): Promise<AuditExportDto> => commands.exportAuditLogScoped(sessionToken, args);

/**
 * Export only the security-event rows (SECURITY_ACTIONS allowlist) to CSV
 * (owner ruling D61-7, design D84). Same `AuditExportDto` artifact as the
 * full AUD-09 export; the actor/date bounds are normalized server-side
 * before the core filtered export runs.
 */
export const exportSecurityEventsScoped = (
  sessionToken: string,
  args: SecurityEventExportArgs,
): Promise<AuditExportDto> => commands.exportSecurityEventsScoped(sessionToken, args);
