import { commands } from './generated/tablet';
import type {
  EffectiveReceiptFormat_Serialize,
  ReceiptContentArgs_Deserialize,
  ReceiptContent_Serialize,
  ReceiptLayoutArgs_Deserialize,
  ReceiptLayout_Serialize,
  ReceiptSource as GeneratedReceiptSource,
} from './generated/tablet';

// ── Receipt format (regional receipt-format axis) ───────────────────
//
// Specta migration: DTOs are generated from Rust (generated/tablet.ts;
// both shells register the same three doors with the same signatures —
// the tablet's session-only write gates live in its command bodies, not
// the wire). Response shapes re-export the generated `_Serialize`
// type; argument shapes the `_Deserialize` type (layout fields are all
// optional on the wire, and the content args carry optional
// `taxIdLabel` / `taxRegime` the old hand mirror omitted). Generated
// calls route through loggedInvoke; wrapper argument order is
// preserved (session token first) while the generated parameter order
// follows the Rust signatures.

/** Who answered for a receipt-format group (generated). */
export type ReceiptSource = GeneratedReceiptSource;

/** The statutory content half (legal-entity scope, generated). */
export type ReceiptContent = ReceiptContent_Serialize;

/** The presentational layout half (workspace/terminal scope, generated).
 *  `null` fields fall through to the next layer. */
export type ReceiptLayout = ReceiptLayout_Serialize;

/** The effective receipt format with group-level provenance (generated). */
export type EffectiveReceiptFormat = EffectiveReceiptFormat_Serialize;

/** One layout submission from the card (whole-record write, generated;
 *  every field is optional on the wire). */
export type ReceiptLayoutArgs = ReceiptLayoutArgs_Deserialize;

/** One statutory-content submission from the card (whole-record write,
 *  generated; `requiredFields` is validated against the closed element
 *  enum in core, inside the write transaction). */
export type ReceiptContentArgs = ReceiptContentArgs_Deserialize;

/** Get the effective receipt format (ADR #7 scoped, gated `settings:read`
 *  server-side). `workspaceId` scopes the layout group when the caller
 *  knows it. */
export const getReceiptFormatScoped = (
  sessionToken: string,
  terminalId: string | null,
  workspaceId: string | null,
): Promise<EffectiveReceiptFormat> =>
  commands.getReceiptFormatScoped(terminalId, workspaceId, sessionToken);

/** Replace the workspace-layer layout record (the card's whole-record
 *  write) and get the freshly effective format back (gated
 *  `settings:edit` server-side). */
export const setReceiptLayoutScoped = (
  sessionToken: string,
  workspaceId: string,
  layout: ReceiptLayoutArgs,
): Promise<EffectiveReceiptFormat> =>
  commands.setReceiptLayoutScoped(layout, workspaceId, sessionToken);

/** Replace the primary legal entity's statutory content record (ADR #7
 *  scoped, gated `settings:edit` server-side; the entity is resolved
 *  server-side through the store's primary location and the write fails
 *  closed without one). Returns the freshly effective format. */
export const setReceiptContentScoped = (
  sessionToken: string,
  content: ReceiptContentArgs,
): Promise<EffectiveReceiptFormat> =>
  commands.setReceiptContentScoped(content, sessionToken);
