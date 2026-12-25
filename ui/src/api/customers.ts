// ── Customers: CRUD ───────────────────────────────────────────────
//
// Specta H2 (2026-12-25): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same seven customer commands). Generated calls route through
// loggedInvoke. Do not hand-mirror these DTOs here. Response DTOs
// re-export the generated `_Serialize` shape; argument types the
// `_Deserialize` shape.

import { commands } from './generated/tablet';
import type {
  CreateCustomerScopedArgs_Deserialize,
  CustomerDto_Serialize,
  CustomerHistoryDto_Serialize,
  CustomerLoyaltySummaryDto_Serialize,
  CustomerSaleSummaryDto,
  CustomerSearchPage_Serialize,
  UpdateCustomerScopedArgs_Deserialize,
} from './generated/tablet';

/** A customer record. */
export type CustomerDto = CustomerDto_Serialize;
/** Arguments for creating a customer in the session's store. */
export type CreateCustomerScopedArgs = CreateCustomerScopedArgs_Deserialize;
/** Arguments for updating a customer in the session's store. */
export type UpdateCustomerScopedArgs = UpdateCustomerScopedArgs_Deserialize;
/** Bounded page of customer search results (CUST-06). */
export type CustomerSearchPage = CustomerSearchPage_Serialize;
/** A single sale in the customer history view (CUST-05). */
export type CustomerSaleSummary = CustomerSaleSummaryDto;
/** Loyalty summary in the customer history view (CUST-05). */
export type CustomerLoyaltySummary = CustomerLoyaltySummaryDto_Serialize;
/** Read-only customer history: profile, loyalty summary, recent sales. */
export type CustomerHistory = CustomerHistoryDto_Serialize;

/** List all customers for the store resolved from a session token. ADR #7. */
export const listCustomersScoped = (sessionToken: string): Promise<CustomerDto[]> =>
  commands.listCustomersScoped(sessionToken);

/**
 * Server-side customer search (CUST-06): the query runs in the store DB
 * (LIKE over name/email/phone) with an explicit page size and total count,
 * so the renderer never holds the full customer list.
 */
export const searchCustomersScoped = (
  sessionToken: string,
  query: string,
  limit?: number,
  offset?: number,
): Promise<CustomerSearchPage> =>
  commands.searchCustomersScoped(sessionToken, query, limit ?? null, offset ?? null);

/**
 * Get a customer's read-only history (CUST-05): profile, loyalty summary,
 * and a bounded most-recent-first page of sales.
 */
export const getCustomerHistoryScoped = (
  sessionToken: string,
  customerId: string,
  limit?: number,
  offset?: number,
): Promise<CustomerHistory> =>
  commands.getCustomerHistoryScoped(sessionToken, customerId, limit ?? null, offset ?? null);

/** Get a single customer by id, scoped to the session's store (CRM-02). */
export const getCustomerScoped = (
  sessionToken: string,
  id: string,
): Promise<CustomerDto | null> => commands.getCustomerScoped(id, sessionToken);

/** Create a customer in the store resolved from a session token. ADR #7. */
export const createCustomerScoped = (
  sessionToken: string,
  args: CreateCustomerScopedArgs,
): Promise<CustomerDto> => commands.createCustomerScoped(sessionToken, args);

/** Update a customer in the store resolved from a session token. ADR #7. */
export const updateCustomerScoped = (
  sessionToken: string,
  args: UpdateCustomerScopedArgs,
): Promise<CustomerDto> => commands.updateCustomerScoped(sessionToken, args);

/** Delete a customer from the store resolved from a session token. ADR #7. */
export const deleteCustomerScoped = (sessionToken: string, id: string): Promise<void> =>
  commands.deleteCustomerScoped(sessionToken, id).then(() => undefined);
