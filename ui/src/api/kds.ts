import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  KdsConnectionStatus as GeneratedKdsConnectionStatus,
  KdsDevice_Serialize,
  RegisterKdsDeviceInput as GeneratedRegisterKdsDeviceInput,
} from './generated/desktop';
import type {
  CreateKdsLineItemInput_Deserialize,
  KdsLineItem_Serialize,
  KdsModifier_Serialize,
  KdsOrder_Serialize,
  KdsRoutingRule as GeneratedKdsRoutingRule,
  KdsRoutingRuleInput_Deserialize,
  KdsRuleMatcher as GeneratedKdsRuleMatcher,
  PublishCourseFiredArgs_Deserialize,
  PublishCourseFiredItem as GeneratedPublishCourseFiredItem,
  UpdateKdsOrderItemsInput_Deserialize,
} from './generated/tablet';

/** Status of a Kitchen Display System order. */
export type KdsStatus = 'pending' | 'preparing' | 'ready' | 'served' | 'cancelled';

// Specta migration: the order/line/modifier DTOs are generated from
// Rust (generated/tablet.ts; both shells register the same nine
// doors). Response shapes re-export the generated `_Serialize` type
// with the status narrowing kept as a documented UI-side
// intersection; argument shapes are the `_Deserialize` type.
// Wire truth the hand mirrors got wrong: `ticket_prefix` is always
// present on an order and `target_instance_id` is required-nullable,
// not optional.

/** A modifier choice attached to a line item (generated). */
export type KdsModifier = KdsModifier_Serialize;

/** A single line item on a KDS order ticket (generated). */
export type KdsLineItem = KdsLineItem_Serialize;

/** A Kitchen Display System order (generated, status narrowed). */
export type KdsOrder = Omit<KdsOrder_Serialize, 'status'> & { status: KdsStatus };

/** List KDS orders, optionally filtered by status (session-scoped — ADR #7). */
export const listKdsOrders = (sessionToken: string, status?: KdsStatus): Promise<KdsOrder[]> =>
  commands.listKdsOrdersScoped(sessionToken, status ?? null) as Promise<KdsOrder[]>;

/** List KDS orders (scoped — ADR #7). */
export const listKdsOrdersScoped = (sessionToken: string, status?: KdsStatus): Promise<KdsOrder[]> =>
  commands.listKdsOrdersScoped(sessionToken, status ?? null) as Promise<KdsOrder[]>;

/** Get the KDS queue, optionally filtered by kitchen zone (session-scoped — ADR #7). */
export const getKdsQueue = (sessionToken: string, kdsZone?: string): Promise<KdsOrder[]> =>
  commands.getKdsQueueScoped(sessionToken, kdsZone ?? null) as Promise<KdsOrder[]>;

/** Get the KDS queue (scoped — ADR #7), optionally filtered by kitchen zone. */
export const getKdsQueueScoped = (sessionToken: string, kdsZone?: string): Promise<KdsOrder[]> =>
  commands.getKdsQueueScoped(sessionToken, kdsZone ?? null) as Promise<KdsOrder[]>;

/** Update a KDS order's status (e.g. preparing, ready, served) (session-scoped — ADR #7). */
export const updateKdsStatus = (sessionToken: string, id: string, status: KdsStatus): Promise<KdsOrder> =>
  commands.updateKdsStatusScoped(sessionToken, id, status) as Promise<KdsOrder>;

/** Update a KDS order's status (scoped — ADR #7). */
export const updateKdsStatusScoped = (sessionToken: string, id: string, status: KdsStatus): Promise<KdsOrder> =>
  commands.updateKdsStatusScoped(sessionToken, id, status) as Promise<KdsOrder>;

/** Create KDS orders from a completed sale (session-scoped — ADR #7). Returns one order per kitchen zone. */
export const createKdsOrderFromSale = (sessionToken: string, saleId: string): Promise<KdsOrder[]> =>
  commands.createKdsOrderFromSaleScoped(sessionToken, saleId) as Promise<KdsOrder[]>;

/** Create KDS orders from a sale (scoped — ADR #7). */
export const createKdsOrderFromSaleScoped = (sessionToken: string, saleId: string): Promise<KdsOrder[]> =>
  commands.createKdsOrderFromSaleScoped(sessionToken, saleId) as Promise<KdsOrder[]>;

/** A single item within a fired course (generated). */
export type FiredCourseItem = GeneratedPublishCourseFiredItem;

/** Arguments for publishing a fired course (generated). */
export type FireCourseForSaleArgs = PublishCourseFiredArgs_Deserialize;

/**
 * Publish one fired course for a completed sale (scoped — ADR #7).
 *
 * Called at checkout after the KDS fan-out, once per course whose lines the
 * waiter fired (`coursingStatus === 'fired'`). Carries the REAL sale id and
 * the ticket display number — firing happens at checkout, not on the
 * pre-sale cart, so no cart-id correlation is needed. Best-effort like the
 * KDS ticket call: the sale is already committed; a publish failure must
 * surface as a warning, never as a failed checkout.
 */
export const publishCourseFiredScoped = async (
  sessionToken: string,
  args: FireCourseForSaleArgs,
): Promise<void> => {
  await commands.publishCourseFiredScoped(sessionToken, args);
};

/** Get a single KDS order by its identifier (session-scoped — ADR #7). */
export const getKdsOrder = (sessionToken: string, id: string): Promise<KdsOrder | null> =>
  commands.getKdsOrderScoped(sessionToken, id) as Promise<KdsOrder | null>;

/** Get a KDS order by id (scoped — ADR #7). */
export const getKdsOrderScoped = (sessionToken: string, id: string): Promise<KdsOrder | null> =>
  commands.getKdsOrderScoped(sessionToken, id) as Promise<KdsOrder | null>;

/** Input for creating a KDS line item (generated). */
export type CreateKdsLineItemInput = CreateKdsLineItemInput_Deserialize;

/** Input for updating items on an existing KDS order (generated). */
export type UpdateKdsOrderItemsInput = UpdateKdsOrderItemsInput_Deserialize;

/** Update KDS order items (scoped — ADR #7). */
export const updateKdsOrderItemsScoped = (sessionToken: string, args: UpdateKdsOrderItemsInput): Promise<KdsOrder> =>
  commands.updateKdsOrderItemsScoped(sessionToken, args) as Promise<KdsOrder>;

/** Print a kitchen chit for a KDS order (scoped — ADR #7). */
export const printKdsChitScoped = (sessionToken: string, orderId: string): Promise<boolean> =>
  commands.printKdsChitScoped(sessionToken, orderId);

/** Get all line items for a KDS order (scoped — ADR #7). */
export const getKdsOrderLinesScoped = (sessionToken: string, orderId: string): Promise<KdsLineItem[]> =>
  commands.getKdsOrderLinesScoped(sessionToken, orderId);

/** Update the status of a single KDS line item (scoped — ADR #7). */
export const updateKdsLineItemStatusScoped = (
  sessionToken: string,
  itemId: string,
  status: KdsStatus,
): Promise<KdsLineItem> =>
  commands.updateKdsLineItemStatusScoped(sessionToken, itemId, status);

// ── KDS Device Management ──────────────────────────────────────
//
// Specta migration: DTOs generated from Rust. Register/list doors
// are on both shells (generated/tablet.ts); get/update-status/
// deactivate/ack are desktop-only (generated/desktop.ts).

/** Connection status of a KDS device (generated union). */
export type KdsConnectionStatus = GeneratedKdsConnectionStatus;

/** A registered KDS display device bound to one Restaurant POS (generated). */
export type KdsDevice = KdsDevice_Serialize;

/** Input for registering a new KDS device (generated). */
export type RegisterKdsDeviceInput = GeneratedRegisterKdsDeviceInput;

/** Register a new KDS device (scoped — ADR #7). */
export const registerKdsDeviceScoped = (
  sessionToken: string,
  input: RegisterKdsDeviceInput,
): Promise<KdsDevice> => commands.registerKdsDeviceScoped(sessionToken, input);

/** List all KDS devices for the Restaurant POS (scoped — ADR #7). */
export const listKdsDevicesScoped = (
  sessionToken: string,
): Promise<KdsDevice[]> => commands.listKdsDevicesScoped(sessionToken);

/** Get a single KDS device by ID (scoped — ADR #7). Desktop-only door. */
export const getKdsDeviceScoped = (
  sessionToken: string,
  deviceId: string,
): Promise<KdsDevice | null> => desktopCommands.getKdsDeviceScoped(sessionToken, deviceId);

/** Update a KDS device's connection status (scoped — ADR #7). Desktop-only door. */
export const updateKdsDeviceStatusScoped = (
  sessionToken: string,
  deviceId: string,
  status: KdsConnectionStatus,
): Promise<void> =>
  desktopCommands.updateKdsDeviceStatusScoped(sessionToken, deviceId, status).then(() => undefined);

/** Deactivate a KDS device (soft-delete) (scoped — ADR #7). Desktop-only door. */
export const deactivateKdsDeviceScoped = (
  sessionToken: string,
  deviceId: string,
): Promise<void> =>
  desktopCommands.deactivateKdsDeviceScoped(sessionToken, deviceId).then(() => undefined);

/** Acknowledge a KDS order (scoped — ADR #7). Returns true if ack succeeded. Desktop-only door. */
export const ackKdsOrderScoped = (
  sessionToken: string,
  orderId: string,
  deviceId: string,
): Promise<boolean> => desktopCommands.ackKdsOrderScoped(sessionToken, orderId, deviceId);

/** Resolve which KDS device IDs should receive an order (scoped — ADR #7).
 *  Desktop-only door: the tablet registers no `resolve_kds_targets_scoped`,
 *  so this wrapper uses the desktop bindings and rejects on tablet exactly
 *  as the hand-invoked call did. */
export const resolveKdsTargetsScoped = (
  sessionToken: string,
  orderId: string,
): Promise<string[]> => desktopCommands.resolveKdsTargetsScoped(sessionToken, orderId);

// ── KDS Routing Rules ──────────────────────────────────────────
//
// Specta migration: the rule DTOs are generated from Rust
// (generated/tablet.ts; both shells register the get/save doors).
// `KdsRoutingRuleInput` re-exports the generated `_Deserialize` shape
// (`is_active` optional — omitted means active, the column default).

/** What a routing rule matches a line item against (generated). */
export type KdsRuleMatcher = GeneratedKdsRuleMatcher;

/** One row of `kds_routing_rules` (generated). */
export type KdsRoutingRule = GeneratedKdsRoutingRule;

/** Client-supplied rule for the save IPC (generated). */
export type KdsRoutingRuleInput = KdsRoutingRuleInput_Deserialize;

/** List the session restaurant's routing rules, highest priority first (scoped — ADR #7). */
export const getKdsRoutingRulesScoped = (
  sessionToken: string,
): Promise<KdsRoutingRule[]> => commands.getKdsRoutingRulesScoped(sessionToken);

/** Replace the session restaurant's whole routing-rule set (scoped — ADR #7). */
export const saveKdsRoutingRulesScoped = (
  sessionToken: string,
  rules: KdsRoutingRuleInput[],
): Promise<KdsRoutingRule[]> => commands.saveKdsRoutingRulesScoped(sessionToken, rules);
