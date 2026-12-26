// ── Tables ─────────────────────────────────────────────────────────
//
// Specta migration: DTOs are generated from Rust (generated/tablet.ts;
// both shells register the same eleven doors). Response shapes
// re-export the generated `_Serialize` type; the create/update
// argument is the `_Deserialize` type (serde-defaulted id /
// active_sale_id / timestamps optional). Generated calls route
// through loggedInvoke; wrapper signatures are preserved.
// Wire truth the hand mirror got wrong: pos_x / pos_y / width /
// height are `number | null` (f64 serialises NaN as JSON null), and
// created_at / updated_at are always present on responses.

import { commands } from './generated/tablet';
import type { Table_Deserialize, Table_Serialize } from './generated/tablet';

/** A table in the floor plan with position, capacity, and status (generated). */
export type Table = Table_Serialize;

/** Table shape accepted by the create/update doors (generated). */
export type TableInput = Table_Deserialize;

/** List all tables, optionally filtered by section (session-scoped — ADR #7). */
export const listTables = (sessionToken: string, section?: string): Promise<Table[]> =>
  commands.listTablesScoped(sessionToken, section ?? null);

/** List tables (scoped — ADR #7). */
export const listTablesScoped = (sessionToken: string, section?: string): Promise<Table[]> =>
  commands.listTablesScoped(sessionToken, section ?? null);

/** Get a single table by its identifier (session-scoped — ADR #7). */
export const getTable = (sessionToken: string, id: string): Promise<Table | null> =>
  commands.getTableScoped(sessionToken, id);

/** Get a table (scoped — ADR #7). */
export const getTableScoped = (sessionToken: string, id: string): Promise<Table | null> =>
  commands.getTableScoped(sessionToken, id);

/** Create a new table in the floor plan (session-scoped — ADR #7). */
export const createTable = (sessionToken: string, table: TableInput): Promise<Table> =>
  commands.createTableScoped(sessionToken, table);

/** Create a table (scoped — ADR #7). */
export const createTableScoped = (sessionToken: string, table: TableInput): Promise<Table> =>
  commands.createTableScoped(sessionToken, table);

/** Update an existing table (session-scoped — ADR #7). */
export const updateTable = (sessionToken: string, table: TableInput): Promise<Table> =>
  commands.updateTableScoped(sessionToken, table);

/** Update a table (scoped — ADR #7). */
export const updateTableScoped = (sessionToken: string, table: TableInput): Promise<Table> =>
  commands.updateTableScoped(sessionToken, table);

/** Delete a table from the floor plan (session-scoped — ADR #7). */
export const deleteTable = (sessionToken: string, id: string): Promise<void> =>
  commands.deleteTableScoped(sessionToken, id).then(() => undefined);

/** Delete a table (scoped — ADR #7). */
export const deleteTableScoped = (sessionToken: string, id: string): Promise<void> =>
  commands.deleteTableScoped(sessionToken, id).then(() => undefined);

/**
 * Claim the cross-terminal edit lease for an open bill / tab. The LAN bridge
 * records the lease and broadcasts `LockAcquired` to every peer terminal so a
 * second terminal warns before it overwrites the same tab (ADR #7).
 */
export const claimTableLeaseScoped = (
  sessionToken: string,
  tabId: string,
  tableNumber: string | null,
): Promise<void> =>
  commands.claimTableLeaseScoped(sessionToken, tabId, tableNumber).then(() => undefined);

/** Release the cross-terminal edit lease for an open bill / tab. */
export const releaseTableLeaseScoped = (sessionToken: string, tabId: string): Promise<void> =>
  commands.releaseTableLeaseScoped(sessionToken, tabId).then(() => undefined);

/** Update a table's status (e.g. free, occupied, reserved) (session-scoped — ADR #7). */
export const updateTableStatus = (
  sessionToken: string,
  id: string,
  status: string,
): Promise<Table> => commands.updateTableStatusScoped(sessionToken, id, status);

/** Update table status (scoped — ADR #7). */
export const updateTableStatusScoped = (
  sessionToken: string,
  id: string,
  status: string,
): Promise<Table> => commands.updateTableStatusScoped(sessionToken, id, status);

/** Assign an active sale (order) to a table (session-scoped — ADR #7). */
export const assignTableOrder = (
  sessionToken: string,
  tableId: string,
  saleId: string,
): Promise<Table> => commands.assignTableOrderScoped(sessionToken, tableId, saleId);

/** Assign order to table (scoped — ADR #7). */
export const assignTableOrderScoped = (
  sessionToken: string,
  tableId: string,
  saleId: string,
): Promise<Table> => commands.assignTableOrderScoped(sessionToken, tableId, saleId);

/** Release a table, clearing its active order assignment (session-scoped — ADR #7). */
export const releaseTable = (sessionToken: string, tableId: string): Promise<Table> =>
  commands.releaseTableScoped(sessionToken, tableId);

/** Release a table (scoped — ADR #7). */
export const releaseTableScoped = (sessionToken: string, tableId: string): Promise<Table> =>
  commands.releaseTableScoped(sessionToken, tableId);

/** List all table sections (session-scoped — ADR #7). */
export const listSections = (sessionToken: string): Promise<string[]> =>
  commands.listSectionsScoped(sessionToken);

/** List sections (scoped — ADR #7). */
export const listSectionsScoped = (sessionToken: string): Promise<string[]> =>
  commands.listSectionsScoped(sessionToken);
