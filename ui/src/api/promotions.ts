// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same seven promotions commands with identical signatures). Generated
// calls route through loggedInvoke. Do not hand-mirror these DTOs here.
// Response DTOs re-export the generated `_Serialize` shape; argument
// types the `_Deserialize` shape. `CreatePromotionArgs` now carries the
// wire's optional `active` flag the hand interface omitted.

import { commands } from './generated/tablet';
import type {
  CreatePromotionArgs_Deserialize,
  PromotionApplication as GeneratedPromotionApplication,
  Promotion_Serialize,
} from './generated/tablet';

/** A promotion definition (buy-one-get-one, percentage off, etc). */
export type Promotion = Promotion_Serialize;
/** A promotion that was applied to a specific sale. */
export type PromotionApplication = GeneratedPromotionApplication;
/** Arguments for creating a new promotion. */
export type CreatePromotionArgs = CreatePromotionArgs_Deserialize;

// ── Promotion API (session-scoped — ADR #7) ───────────────────────────

/** List all promotions. */
export const listPromotions = (sessionToken: string): Promise<Promotion[]> =>
  commands.listPromotionsScoped(sessionToken);

/** Get a single promotion by its identifier. */
export const getPromotion = (sessionToken: string, id: string): Promise<Promotion | null> =>
  commands.getPromotionScoped(sessionToken, id);

/** Create a new promotion. */
export const createPromotion = (
  sessionToken: string,
  args: CreatePromotionArgs,
): Promise<Promotion> => commands.createPromotionScoped(sessionToken, args);

/** Update an existing promotion. */
export const updatePromotion = (sessionToken: string, promotion: Promotion): Promise<Promotion> =>
  commands.updatePromotionScoped(sessionToken, promotion);

/** Delete a promotion by its identifier. */
export const deletePromotion = (sessionToken: string, id: string): Promise<void> =>
  commands.deletePromotionScoped(sessionToken, id).then(() => undefined);

/** Apply a promotion to a sale. */
export const applyPromotion = (
  sessionToken: string,
  saleId: string,
  promotionId: string,
): Promise<PromotionApplication> => commands.applyPromotionScoped(sessionToken, saleId, promotionId);

/** Get all promotions applied to a given sale. */
export const getSalePromotions = (
  sessionToken: string,
  saleId: string,
): Promise<PromotionApplication[]> => commands.getSalePromotionsScoped(sessionToken, saleId);

// ── Scoped aliases (ADR #7) ────────────────────────────────────────────
// The commands are registered as *_scoped on both shells — production
// screens must call the *_scoped variants.

/** List promotions (scoped — ADR #7). */
export const listPromotionsScoped = (sessionToken: string): Promise<Promotion[]> =>
  commands.listPromotionsScoped(sessionToken);

/** Get a promotion (scoped — ADR #7). */
export const getPromotionScoped = (sessionToken: string, id: string): Promise<Promotion | null> =>
  commands.getPromotionScoped(sessionToken, id);

/** Create a promotion (scoped — ADR #7). */
export const createPromotionScoped = (
  sessionToken: string,
  args: CreatePromotionArgs,
): Promise<Promotion> => commands.createPromotionScoped(sessionToken, args);

/** Update a promotion (scoped — ADR #7). */
export const updatePromotionScoped = (
  sessionToken: string,
  promotion: Promotion,
): Promise<Promotion> => commands.updatePromotionScoped(sessionToken, promotion);

/** Delete a promotion (scoped — ADR #7). */
export const deletePromotionScoped = (sessionToken: string, id: string): Promise<void> =>
  commands.deletePromotionScoped(sessionToken, id).then(() => undefined);

/** Apply a promotion to a sale (scoped — ADR #7). */
export const applyPromotionScoped = (
  sessionToken: string,
  saleId: string,
  promotionId: string,
): Promise<PromotionApplication> => commands.applyPromotionScoped(sessionToken, saleId, promotionId);

/** Get sale promotions (scoped — ADR #7). */
export const getSalePromotionsScoped = (
  sessionToken: string,
  saleId: string,
): Promise<PromotionApplication[]> => commands.getSalePromotionsScoped(sessionToken, saleId);
