// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same eight loyalty commands with identical signatures). Generated
// calls route through loggedInvoke. Do not hand-mirror these DTOs
// here. Response DTOs re-export the generated `_Serialize` shape.

import { commands } from './generated/tablet';
import type {
  LoyaltyAccountWithDetails_Serialize,
  LoyaltyAccount_Serialize,
  LoyaltyTier as GeneratedLoyaltyTier,
  LoyaltyTransaction_Serialize,
  RedeemResult_Serialize,
} from './generated/tablet';

/** A loyalty tier defining points thresholds and earn rates. */
export type LoyaltyTier = GeneratedLoyaltyTier;
/** A customer's loyalty account with current points balance. */
export type LoyaltyAccount = LoyaltyAccount_Serialize;
/** A points earn or redeem transaction on a loyalty account. */
export type LoyaltyTransaction = LoyaltyTransaction_Serialize;
/** A loyalty account with tier info, recent transactions, and next tier progress. */
export type LoyaltyAccountWithDetails = LoyaltyAccountWithDetails_Serialize;
/** Result of redeeming loyalty points, with the generated transaction and discount amount. */
export type RedeemResult = RedeemResult_Serialize;

/** Get a loyalty account from the store resolved by the active session. */
export const getLoyaltyAccount = (
  sessionToken: string,
  customerId: string,
): Promise<LoyaltyAccountWithDetails | null> =>
  commands.getLoyaltyAccountScoped(sessionToken, customerId);

/** List loyalty accounts from the store resolved by the active session. */
export const listLoyaltyAccounts = (sessionToken: string): Promise<LoyaltyAccountWithDetails[]> =>
  commands.listLoyaltyAccountsScoped(sessionToken);

/** Earn loyalty points in the store resolved by the active session. */
export const earnLoyaltyPoints = (
  sessionToken: string,
  customerId: string,
  saleId: string,
  totalMinor: number,
): Promise<LoyaltyTransaction> =>
  commands.earnLoyaltyPointsScoped(sessionToken, customerId, saleId, totalMinor);

/** Redeem loyalty points in the store resolved by the active session. */
export const redeemLoyaltyPoints = (
  sessionToken: string,
  customerId: string,
  points: number,
  saleId: string,
): Promise<RedeemResult> => commands.redeemLoyaltyPointsScoped(sessionToken, customerId, points, saleId);

/** List loyalty tiers from the store resolved by the active session. */
export const listLoyaltyTiers = (sessionToken: string): Promise<LoyaltyTier[]> =>
  commands.listLoyaltyTiersScoped(sessionToken);

/** Update a loyalty tier in the store resolved by the active session. */
export const updateLoyaltyTier = (sessionToken: string, tier: LoyaltyTier): Promise<LoyaltyTier> =>
  commands.updateLoyaltyTierScoped(sessionToken, tier);

/** Convert loyalty points into minor currency units in the active store. */
export const getPointsValue = (sessionToken: string, points: number): Promise<number> =>
  commands.getPointsValueScoped(sessionToken, points);

/** Get or create a loyalty account in the store resolved by the active session. */
export const getOrCreateLoyaltyAccount = (
  sessionToken: string,
  customerId: string,
): Promise<LoyaltyAccount> => commands.getOrCreateLoyaltyAccountScoped(sessionToken, customerId);
