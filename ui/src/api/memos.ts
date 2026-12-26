// Specta migration: DTOs are generated from Rust. The list/ack doors
// are registered on both shells (generated/tablet.ts); create/publish/
// stop/revise/list-authored are desktop-only (generated/desktop.ts).
// Status/duration/delivery narrowings are kept as documented UI-side
// intersections over the generated string fields.

import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  ActiveMemoDto_Serialize,
  CreateMemoArgs_Deserialize,
  MemoCadenceDto,
  MemoDisplayDto_Serialize,
  MemoDto_Serialize,
  ReviseMemoArgs as GeneratedReviseMemoArgs,
} from './generated/desktop';

/** Memo lifecycle status — mirrors `kasirmu_core::memo::MemoStatus`. */
export type MemoStatus = 'draft' | 'published' | 'expired' | 'stopped' | 'archived';

/** Memo display duration — mirrors `kasirmu_core::memo::MemoDuration`. */
export type MemoDuration = '12h' | '24h' | '3d' | '7d' | '30d';

/** Per-terminal delivery state — mirrors `kasirmu_core::memo::DeliveryStatus`. */
export type DeliveryStatus = 'pending' | 'delivered' | 'acknowledged';

/** A memo, as returned over the wire (generated, status/duration narrowed). */
export type Memo = Omit<MemoDto_Serialize, 'status' | 'duration'> & {
  status: MemoStatus;
  duration: MemoDuration;
};

/** A memo plus this terminal's delivery state (generated, narrowed). */
export type ActiveMemo = Omit<ActiveMemoDto_Serialize, 'memo' | 'deliveryStatus'> & {
  memo: Memo;
  deliveryStatus: DeliveryStatus;
};

/**
 * Display cadence served by the backend with the memo list (generated).
 * The server is the single source of truth for the notification
 * intervals — `kasirmu_core::memo` derives the KDS value as 2 × the
 * base — and the UI schedules its polls from these values instead of
 * hardcoding the literals.
 */
export type MemoCadence = MemoCadenceDto;

/** Response envelope of `list_active_memos_scoped` (generated, narrowed). */
export type ActiveMemosResponse = Omit<MemoDisplayDto_Serialize, 'memos'> & {
  memos: ActiveMemo[];
};

/**
 * List the memos the caller's terminal should display, Location Memos stacked
 * above Organization Memos, plus the server-issued poll cadence.
 * Authenticated-only — the recipient set is already terminal-scoped by the
 * backend fan-out (scoped — ADR #7).
 */
export const listActiveMemosScoped = (sessionToken: string): Promise<ActiveMemosResponse> =>
  commands.listActiveMemosScoped(sessionToken) as Promise<ActiveMemosResponse>;

/**
 * Acknowledge a memo on the caller's terminal. Authenticated-only (scoped —
 * ADR #7).
 */
export const acknowledgeMemoScoped = (sessionToken: string, memoId: string): Promise<void> =>
  commands.acknowledgeMemoScoped(memoId, sessionToken).then(() => undefined);

/** Arguments for creating a memo draft (generated, duration narrowed). */
export type CreateMemoArgs = Omit<CreateMemoArgs_Deserialize, 'duration'> & {
  /** Display duration; defaults to `24h` when omitted. */
  duration?: MemoDuration | null;
};

/**
 * Create a memo draft as the authenticated author. Requires `memo:write`
 * (scoped — ADR #7). Desktop-only door.
 */
export const createMemoScoped = (
  sessionToken: string,
  args: CreateMemoArgs,
): Promise<Memo> =>
  desktopCommands.createMemoScoped(
    { ...args, locationIds: args.locationIds ?? [] },
    sessionToken,
  ) as Promise<Memo>;

/**
 * Publish a draft memo. Requires `memo:write` (scoped — ADR #7). Publishing
 * stamps the expiry, snapshots immutable revision 1, and fans out one pending
 * recipient per target terminal. Desktop-only door.
 */
export const publishMemoScoped = (sessionToken: string, memoId: string): Promise<Memo> =>
  desktopCommands.publishMemoScoped(memoId, sessionToken) as Promise<Memo>;

/**
 * Early-stop a published memo (`published → stopped`): it leaves every
 * display surface immediately. Authorization is the 2026-09-07 A2 ruling —
 * the author may always stop their own; anyone else must hold `memo:stop`
 * (Owner/Admin presets). Desktop-only door.
 */
export const stopMemoScoped = (sessionToken: string, memoId: string): Promise<Memo> =>
  desktopCommands.stopMemoScoped(memoId, sessionToken) as Promise<Memo>;

/** Corrected content for a published memo (generated). */
export type ReviseMemoArgs = GeneratedReviseMemoArgs;

/**
 * Revise a published memo: inserts a new immutable revision (v + 1) and
 * never extends the memo's lifetime. Requires `memo:write` (scoped — ADR #7).
 * Desktop-only door.
 */
export const reviseMemoScoped = (
  sessionToken: string,
  memoId: string,
  args: ReviseMemoArgs,
): Promise<Memo> =>
  desktopCommands.reviseMemoScoped(memoId, args, sessionToken) as Promise<Memo>;

/**
 * List every memo authored by the session user, newest first — the
 * management read behind the authoring screen. Requires `memo:write`
 * (scoped — ADR #7). Desktop-only door.
 */
export const listAuthoredMemosScoped = (sessionToken: string): Promise<Memo[]> =>
  desktopCommands.listAuthoredMemosScoped(sessionToken) as Promise<Memo[]>;
