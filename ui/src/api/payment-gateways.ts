// Specta money slice 1 (2026-12-25): DTO types and command functions
// are generated from Rust (generated/tablet.ts; both shells register
// the same commands). Generated calls route through loggedInvoke. Do
// not hand-mirror these DTOs here. The generated argument type keeps
// the Rust DTO's snake_case/camelCase alias contract.

import { commands } from './generated/tablet';
import type {
  PaymentGatewayConfig as GeneratedPaymentGatewayConfig,
  SetPaymentGatewayArgs_Deserialize,
} from './generated/tablet';

/** A payment gateway configuration row. */
export type PaymentGatewayConfig = GeneratedPaymentGatewayConfig;
/** Arguments to create or update a payment gateway configuration. */
export type SetPaymentGatewayArgs = SetPaymentGatewayArgs_Deserialize;

/** Get configuration for a single payment gateway (settings:read). */
export const getPaymentGatewayConfigScoped = (
  sessionToken: string,
  gatewayName: string,
): Promise<PaymentGatewayConfig | null> =>
  commands.getPaymentGatewayConfigScoped(gatewayName, sessionToken);

/** List all configured payment gateways for the store (settings:read). */
export const listPaymentGatewaysScoped = (
  sessionToken: string,
): Promise<PaymentGatewayConfig[]> =>
  commands.listPaymentGatewaysScoped(sessionToken);

/** Save or update payment gateway configuration (settings:edit). */
export const setPaymentGatewayConfigScoped = (
  sessionToken: string,
  args: SetPaymentGatewayArgs,
): Promise<PaymentGatewayConfig> =>
  commands.setPaymentGatewayConfigScoped(args, sessionToken);

/** Delete a payment gateway configuration (settings:edit). */
export const deletePaymentGatewayScoped = (
  sessionToken: string,
  gatewayName: string,
): Promise<boolean> =>
  commands.deletePaymentGatewayScoped(gatewayName, sessionToken);
