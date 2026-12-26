// ── Gift cards ─────────────────────────────────────────────────────
//
// Specta migration: DTOs are generated from Rust (generated/tablet.ts;
// both shells register the same eight doors). Response shapes
// re-export the generated `_Serialize` type; argument shapes the
// `_Deserialize` type. Generated calls route through loggedInvoke;
// wrapper argument order is preserved (session token first).
// Wire truth the hand mirrors got wrong: there is no `pin` field on
// the card or the issue input — the column was dropped
// (20261015_gift_cards_drop_pin.sql) and the backend never sends or
// accepts one.

import { commands } from './generated/tablet';
import type {
  BalanceResult as GeneratedBalanceResult,
  GiftCard_Serialize,
  GiftCardFilter_Deserialize,
  GiftCardTransaction_Serialize,
  GiftCardWithTransactions_Serialize,
  IssueGiftCardInput_Deserialize,
  RedeemGiftCardResult_Serialize,
} from './generated/tablet';

/** A gift card record with balance and status (generated). */
export type GiftCard = GiftCard_Serialize;

/** A transaction against a gift card (issue, redeem, top-up, freeze) (generated). */
export type GiftCardTransaction = GiftCardTransaction_Serialize;

/** A gift card with its full transaction history (generated). */
export type GiftCardWithTransactions = GiftCardWithTransactions_Serialize;

/** Filter parameters for listing gift cards (generated). */
export type GiftCardFilter = GiftCardFilter_Deserialize;

/** Input for issuing a new gift card (generated). */
export type IssueGiftCardInput = IssueGiftCardInput_Deserialize;

/** Gift card balance check result (generated). */
export type BalanceResult = GeneratedBalanceResult;

/** Result of redeeming a gift card against a sale (generated). */
export type RedeemGiftCardResult = RedeemGiftCardResult_Serialize;

/** Issue a new gift card with an initial balance (session-scoped). */
export const issueGiftCard = (
  sessionToken: string,
  input: IssueGiftCardInput,
): Promise<GiftCardWithTransactions> => commands.issueGiftCardScoped(sessionToken, input);

/** Get a gift card by card number or ID, including transactions (session-scoped). */
export const getGiftCard = (
  sessionToken: string,
  cardNumberOrId: string,
): Promise<GiftCardWithTransactions | null> =>
  commands.getGiftCardScoped(sessionToken, cardNumberOrId);

/** List gift cards with optional filtering (session-scoped). */
export const listGiftCards = (
  sessionToken: string,
  filter: GiftCardFilter,
): Promise<GiftCardWithTransactions[]> => commands.listGiftCardsScoped(sessionToken, filter);

/** Check a gift card's current balance and status (session-scoped). */
export const getGiftCardBalance = (
  sessionToken: string,
  cardNumberOrId: string,
): Promise<BalanceResult | null> =>
  commands.getGiftCardBalanceScoped(sessionToken, cardNumberOrId);

/** Redeem a gift card for a given amount against a sale (session-scoped). */
export const redeemGiftCard = (
  sessionToken: string,
  cardNumberOrId: string,
  amountMinor: number,
  currency: string,
  saleId: string,
): Promise<RedeemGiftCardResult> =>
  commands.redeemGiftCardScoped(sessionToken, cardNumberOrId, amountMinor, currency, saleId);

/** Add funds to an existing gift card (session-scoped). */
export const topUpGiftCard = (
  sessionToken: string,
  cardNumberOrId: string,
  amountMinor: number,
  currency: string,
): Promise<GiftCardWithTransactions> =>
  commands.topUpGiftCardScoped(sessionToken, cardNumberOrId, amountMinor, currency);

/** Freeze a gift card to prevent further use (session-scoped). */
export const freezeGiftCard = (
  sessionToken: string,
  cardNumberOrId: string,
): Promise<GiftCard> => commands.freezeGiftCardScoped(sessionToken, cardNumberOrId);

/** Unfreeze a previously frozen gift card (session-scoped). */
export const unfreezeGiftCard = (
  sessionToken: string,
  cardNumberOrId: string,
): Promise<GiftCard> => commands.unfreezeGiftCardScoped(sessionToken, cardNumberOrId);
