// ── Topology Persistence ───────────────────────────────────────────
// Save / load the node topology graph via Tauri IPC. The backend
// serialises nodes + wires as JSON and stores each branch under a
// branch-specific settings key derived from `oz-pos/topology`.
//
// Specta topology slice (2026-12-26): topology is a desktop-only
// domain (the tablet shell registers no topology commands), so the
// wrappers delegate to generated/desktop.ts and the DTO types are
// generated from Rust. Two shapes stay local on purpose:
//   - TopologyData / node / wire payloads: the backend treats the
//     diagram as an opaque serde_json::Value envelope, so the canvas
//     shape is a UI domain type, cast at this boundary.
//   - applyTopologyDiff: the command takes twelve parameters and
//     specta rc.28's SpectaFn impls stop at ten, so it cannot be
//     collected without changing its flat wire payload. It keeps the
//     hand loggedInvoke below; its DTO types are still generated
//     (exported via Builder::typ in the desktop shell).
// Generated calls route through loggedInvoke; omitted optionals cross
// as explicit null (the generated `string | null` contract), which
// the backend resolves exactly like an absent key.

import { loggedInvoke } from '@/utils/logged-invoke';
import { commands } from './generated/desktop';
import type {
  CreateInstanceRequest_Deserialize,
  TopologyApplyResult as GeneratedTopologyApplyResult,
  TopologyRevisionGraphResult_Serialize,
  TopologyRevisionPinResult as GeneratedTopologyRevisionPinResult,
  TopologyRevisionSummary_Serialize,
  UpdateInstanceRequest_Deserialize,
  Value,
} from './generated/desktop';

/** A single node in the topology graph. */
export interface TopologyNodePayload {
  id: string;
  type: string;
  name: string;
  subtitle?: string;
  x: number;
  y: number;
  tier_requirement?: string;
  telemetry_badge?: string;
  telemetry_status?: string;
  metadata?: Record<string, unknown>;
  /** Canonical store_profiles.id for a Branch Location node. */
  store_profile_id?: string;
}

/** A wire connecting two port sockets. */
export interface TopologyWirePayload {
  id: string;
  from_node_id: string;
  to_node_id: string;
  direction: string;
  label?: string;
  /** Orthogonal bend points the wire routes through (canvas coords). */
  bends?: Array<{ x: number; y: number }>;
  from_port?: string;
  to_port?: string;
  /** Semantic source port ID; geometric anchors remain presentation data. */
  from_port_id?: string;
  /** Semantic target port ID; geometric anchors remain presentation data. */
  to_port_id?: string;
  /** Closed semantic relationship type. */
  relationship_type?: string;
}

/** Complete topology graph persisted to the backend. */
export interface TopologyData {
  /** Version of the semantic graph envelope. Legacy payloads omit this. */
  schema_version?: number;
  /** Optimistic-concurrency revision assigned by the backend. */
  revision?: number;
  /** Branch-scoped business-rule dismissals persisted with the diagram. */
  resolved_issue_keys?: string[];
  nodes: TopologyNodePayload[];
  wires: TopologyWirePayload[];
}

/** Probe the backend capability used to gate topology editing UI.
 *  R2 (todo-topology-editor.md §5): the probe is location-scoped like the
 *  enforcement — pass the branch being probed for; omitting it asks about
 *  no branch and the scoped gate treats that as the session's own scope. */
export const canSaveTopology = (
  sessionToken: string,
  branchId?: string,
): Promise<boolean> =>
  commands.canSaveTopology(sessionToken, branchId ?? null);

/** Load the persisted topology graph for a branch, or `null` if none saved yet.
 *  R1 (todo-topology-editor.md §5, ruled 2026-09-16): the read is sessioned
 *  like the template reads it mirrors — a diagram reveals a branch's
 *  configuration, which is exactly why those reads required a session. */
export const loadTopology = async (
  sessionToken: string,
  branchId?: string,
): Promise<TopologyData | null> =>
  (await commands.loadTopology(sessionToken, branchId ?? null)) as TopologyData | null;

// ── Deployed revision history (ADR #46) ─────────────────────────

/** One row of a branch's deploy history (generated; metadata only). */
export type TopologyRevisionSummary = TopologyRevisionSummary_Serialize;

/** One revision's graph, for diffing or loading as a draft. The
 *  generated shape, with `status` narrowed to the three values the
 *  backend emits and `diagram` read as the canvas envelope.
 *
 *  `"deflated"` and `"not-found"` are distinct deliberately: a pruned deploy
 *  still happened, and collapsing the two silently rewrites history at the
 *  moment someone is reconstructing an incident. */
export type TopologyRevisionGraph = Omit<
  TopologyRevisionGraphResult_Serialize,
  'status' | 'diagram'
> & {
  status: 'restorable' | 'deflated' | 'not-found';
  /** Present only when `status === 'restorable'`. */
  diagram?: TopologyData;
};

/** Read a branch's deploy history, newest first. Gated on `audit:view`. */
export const listTopologyRevisions = (
  sessionToken: string,
  branchId?: string,
  limit?: number,
): Promise<TopologyRevisionSummary[]> =>
  commands.listTopologyRevisions(sessionToken, branchId ?? null, limit ?? null);

/** Fetch one revision's graph. Never mutates — restore-to-draft is
 *  client-side, and re-Applying a past revision is out of scope for v1
 *  (ADR #46 §5). */
export const loadTopologyRevision = async (
  sessionToken: string,
  revision: number,
  branchId?: string,
): Promise<TopologyRevisionGraph> =>
  (await commands.loadTopologyRevision(
    sessionToken,
    branchId ?? null,
    revision,
  )) as unknown as TopologyRevisionGraph;

/** Outcome of a pin/unpin (ADR #46 §4); `status` narrowed from the
 *  generated string to the two values the backend emits. */
export type TopologyRevisionPinResult = Omit<
  GeneratedTopologyRevisionPinResult,
  'status'
> & {
  status: 'updated' | 'not-found';
};

/** Pin or unpin a revision, exempting it from deflation. Gated on
 *  `topology:write` — pinning decides which deploys stay restorable, which is
 *  the same authority Apply needs. */
export const pinTopologyRevision = async (
  sessionToken: string,
  revision: number,
  pinned: boolean,
  branchId?: string,
): Promise<TopologyRevisionPinResult> =>
  (await commands.pinTopologyRevision(
    sessionToken,
    branchId ?? null,
    revision,
    pinned,
  )) as TopologyRevisionPinResult;

// ── Diagram templates (ADR #45 §4.2) ─────────────────────────────

/** Save a diagram template for a branch, replacing any template of that name.
 *  The payload is the serialized canvas; the backend stores it without running
 *  the Apply validation gates, because a template is a starting point rather
 *  than a claim about live configuration. */
export const saveTopologyTemplate = async (
  sessionToken: string,
  name: string,
  payload: unknown,
  branchId?: string,
): Promise<void> => {
  await commands.saveTopologyTemplate(
    sessionToken,
    name,
    payload as Value,
    branchId ?? null,
  );
};

/** Load one diagram template, or `null` when it never existed or is unreadable. */
export const loadTopologyTemplate = async (
  sessionToken: string,
  name: string,
  branchId?: string,
): Promise<unknown | null> =>
  commands.loadTopologyTemplate(sessionToken, name, branchId ?? null);

/** Names of a branch's saved templates, sorted for display. */
export const listTopologyTemplates = (
  sessionToken: string,
  branchId?: string,
): Promise<string[]> =>
  commands.listTopologyTemplates(sessionToken, branchId ?? null);

/** Delete one template. Resolves `false` when there was nothing to delete. */
export const deleteTopologyTemplate = (
  sessionToken: string,
  name: string,
  branchId?: string,
): Promise<boolean> =>
  commands.deleteTopologyTemplate(sessionToken, name, branchId ?? null);

// ── Atomic topology diff (Critical #4) ───────────────────────────

/** Request body for creating a workspace instance in a topology diff
 *  (generated; snake_case fields are the wire shape). */
export type CreateInstanceRequest = CreateInstanceRequest_Deserialize;

/** Request body for updating a workspace instance in a topology diff
 *  (generated). */
export type UpdateInstanceRequest = UpdateInstanceRequest_Deserialize;

/** Result returned after the backend commits a topology Apply. */
export type TopologyApplyResult = GeneratedTopologyApplyResult;

/**
 * Apply a full topology diff atomically.
 *
 * `baseRevision` prevents stale editors from overwriting a newer branch
 * diagram. `requestId` makes retries and accidental double-submits safe to
 * deduplicate on the backend.
 *
 * `changeNote` (ADR #46 §6) is recorded on the immutable revision row and the
 * audit entry. Optional; the backend trims it and rejects it above 500
 * characters before touching anything.
 *
 * Hand-invoked, unlike the wrappers above: twelve command parameters
 * exceed specta rc.28's ten-parameter SpectaFn cap, and bundling them
 * into an args struct would change the flat wire payload every caller
 * and the dev mock already speak.
 */
export const applyTopologyDiff = (
  sessionToken: string,
  workspaceCreations: CreateInstanceRequest[],
  workspaceUpdates: UpdateInstanceRequest[],
  workspaceArchives: string[],
  diagramNodes: TopologyNodePayload[],
  diagramWires: TopologyWirePayload[],
  branchId?: string,
  baseRevision = 0,
  requestId: `${string}-${string}-${string}-${string}-${string}` = crypto.randomUUID(),
  resolvedIssueKeys: string[] = [],
  changeNote?: string,
): Promise<TopologyApplyResult> =>
  loggedInvoke<TopologyApplyResult>('apply_topology_diff', {
    sessionToken,
    workspaceCreations,
    workspaceUpdates,
    workspaceArchives,
    diagramNodes,
    diagramWires,
    ...(branchId !== undefined ? { branchId } : {}),
    baseRevision,
    requestId,
    // Always send the field, including an empty array: clearing the last
    // dismissal must overwrite the branch document instead of leaving a
    // previously persisted key behind on the backend.
    resolvedIssueKeys,
    // Omitted when absent, unlike resolvedIssueKeys: an empty note and no
    // note mean the same thing to the backend, so there is nothing to clear
    // and no stale value a subsequent Apply could inherit.
    ...(changeNote !== undefined ? { changeNote } : {}),
  });
