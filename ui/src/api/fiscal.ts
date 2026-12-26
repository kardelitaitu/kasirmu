// ── Fiscal schemes + statutory numbering (regional slice 5) ─────────
//
// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same seven fiscal commands with identical signatures). Generated
// calls route through loggedInvoke. Do not hand-mirror these DTOs here.

import { commands } from './generated/tablet';
import type {
  DocumentNumberSequence as GeneratedDocumentNumberSequence,
  FiscalScheme as GeneratedFiscalScheme,
  UpsertDocumentNumberSequenceArgs as GeneratedUpsertArgs,
} from './generated/tablet';

/** A legal entity's statutory number series: prefix + counter + reset
 *  policy (camelCase wire). `currentValue` is the LIVE counter — it
 *  never resets on reconfiguration. */
export type DocumentNumberSequence = GeneratedDocumentNumberSequence;
/** Arguments for creating or reconfiguring one statutory number series.
 *  The upsert is keyed on (legalEntityId, documentKind); the counter is
 *  NEVER reset by a reconfiguration (a statutory series must not gap). */
export type UpsertDocumentNumberSequenceArgs = GeneratedUpsertArgs;
/** A legal entity's fiscal scheme — the statutory-configuration anchor
 *  the number series hang off (camelCase wire). */
export type FiscalScheme = GeneratedFiscalScheme;

/** Read the statutory number series for one legal entity and document
 *  kind. Returns null when the pair is not configured — the honest
 *  "no statutory numbering" answer, not an error. */
export const getDocumentNumberSequenceScoped = (
  sessionToken: string,
  legalEntityId: string,
  documentKind: string,
): Promise<DocumentNumberSequence | null> =>
  commands.getDocumentNumberSequenceScoped(sessionToken, legalEntityId, documentKind);

/** Create or reconfigure the statutory number series for one legal entity
 *  and document kind. Gated settings:edit on the backend. */
export const upsertDocumentNumberSequenceScoped = (
  sessionToken: string,
  args: UpsertDocumentNumberSequenceArgs,
): Promise<void> =>
  commands.upsertDocumentNumberSequenceScoped(sessionToken, args).then(() => undefined);

/** List every statutory number series configured for the tenant, ordered
 *  by (legal entity, document kind). Gated settings:read. */
export const listDocumentNumberSequencesScoped = (
  sessionToken: string,
): Promise<DocumentNumberSequence[]> => commands.listDocumentNumberSequencesScoped(sessionToken);

/** The configured series for ONE legal entity (the overview's per-entity
 *  drill-down), ordered by document kind. Gated settings:read. */
export const listDocumentNumberSequencesForEntityScoped = (
  sessionToken: string,
  legalEntityId: string,
): Promise<DocumentNumberSequence[]> =>
  commands.listDocumentNumberSequencesForEntityScoped(sessionToken, legalEntityId);

/** List the tenant's fiscal schemes, ordered by (legal entity, scheme
 *  code). INACTIVE schemes are included — the overview shows the full
 *  configuration surface; filter by `isActive` per your contract. Gated
 *  settings:read. */
export const listFiscalSchemesScoped = (sessionToken: string): Promise<FiscalScheme[]> =>
  commands.listFiscalSchemesScoped(sessionToken);
