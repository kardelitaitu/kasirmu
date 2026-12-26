// ── Tax Rates ──────────────────────────────────────────────────────
//
// Specta migration: DTOs are generated from Rust (generated/tablet.ts;
// both shells register the same eight doors). Response shapes
// re-export the generated `_Serialize` type; argument shapes the
// `_Deserialize` type. Generated calls route through loggedInvoke;
// wrapper argument order is preserved (session token first).
// Wire truths the hand mirrors got wrong: the category-assignment
// args are snake_case on the wire (`category_id` / `tax_rate_ids` —
// the Rust struct carries no camelCase rename; the old wrapper
// translated a camelCase hand type), and the create/update args
// carry no `roundingMode` field in Rust yet — it stays a UI-side
// wire-additive extra below, dropped on the preference arm.

import { commands } from './generated/tablet';
import type {
  CartLineTaxInput as GeneratedCartLineTaxInput,
  CartTaxResult as GeneratedCartTaxResult,
  CategoryTaxRateRow as GeneratedCategoryTaxRateRow,
  CreateTaxRateArgs_Deserialize,
  RoundingMode as GeneratedRoundingMode,
  SetCategoryTaxRatesArgs as GeneratedSetCategoryTaxRatesArgs,
  TaxRateDependencyCountsDto,
  TaxRateDto_Serialize,
  TaxRateScopeDto_Serialize,
  TaxRateWindowDto_Serialize,
  UpdateTaxRateArgs_Deserialize,
} from './generated/tablet';

/** A tax rate definition in basis points (generated; `scope`/`window`
 *  are the Option B side-channel joins, null when the row has none). */
export type TaxRateDto = TaxRateDto_Serialize;

/** The authoring scope of a tax-rate row (generated, camelCase wire). */
export type TaxRateScope = TaxRateScopeDto_Serialize;

/** The validity window of a tax-rate row (generated, camelCase wire). */
export type TaxRateWindow = TaxRateWindowDto_Serialize;

/** The statutory rounding directive of a rate row (generated union,
 *  verbatim from the core RoundingMode serde snake_case spellings). */
export type RoundingModeKey = GeneratedRoundingMode;

/** Arguments for creating a new tax rate (generated, plus the E1-6
 *  wire-additive `roundingMode` extra: ''/undefined = the store
 *  preference applies and the key is omitted from the payload; the
 *  backend Args do not carry the field yet and serde drops unknown
 *  keys, so sending it is a no-op until that slice lands).
 *
 *  Scope/window fields are OPTIONAL and mutually exclusive:
 *  legalEntityId XOR locationId (sending both is refused with a typed
 *  validation error); omitting every scope/window field keeps the legacy
 *  tenant-global write. Dates are strict "YYYY-MM-DD"; the exclusive end
 *  must be after the start. */
export type CreateTaxRateArgs = CreateTaxRateArgs_Deserialize & {
  roundingMode?: RoundingModeKey | '';
};

/** Arguments for updating an existing tax rate (generated, plus the
 *  E1-6 `roundingMode` extra — see {@link CreateTaxRateArgs}).
 *  Optional scope/window fields follow the same routing rule.
 *  NOTE: moving a rate between tiers silently empties the vacated tier's
 *  default — the configuration UI must warn before saving. */
export type UpdateTaxRateArgs = UpdateTaxRateArgs_Deserialize & {
  roundingMode?: RoundingModeKey | '';
};

/** A product category and its assigned tax rate identifiers (generated). */
export type CategoryTaxRateRow = GeneratedCategoryTaxRateRow;

/** Arguments for setting tax rates on a product category (generated;
 *  snake_case keys are the wire shape). */
export type SetCategoryTaxRatesArgs = GeneratedSetCategoryTaxRatesArgs;

/** Reference counts for a tax rate (TAX-03) — used by the delete
 *  confirmation UI (generated; snake_case `sale_lines` is the wire). */
export type TaxRateDependencyCounts = TaxRateDependencyCountsDto;

/** A cart line for computing tax in a live preview (generated). */
export type CartLineTaxInput = GeneratedCartLineTaxInput;

/** Result of a cart-level tax preview (generated). The frontend must
 *  add `taxMinor` to the payable total ONLY when `hasExclusive` is
 *  true — inclusive tax is already embedded in the displayed price. */
export type CartTaxResult = GeneratedCartTaxResult;

/** The rejection message when computeCartTax is called without a session
 *  token. F2-2 closes the third silent-zero door (D64 c): a null token
 *  used to RESOLVE a claimed `{ taxMinor: 0 }`, indistinguishable from a
 *  real computed zero. */
export const CART_TAX_NO_SESSION_MESSAGE =
  'cart tax unavailable: no session token (cannot compute without a session)';

/** Compute total tax for a set of cart lines (live preview) using the scoped variant (ADR #7).
 *
 *  F2-2: a null sessionToken now REJECTS with
 *  {@link CART_TAX_NO_SESSION_MESSAGE} instead of resolving a silent
 *  zero, so a caller can distinguish "no tax applied" (a resolved
 *  CartTaxResult) from "could not compute" (this rejection) — the
 *  distinction the useCartTax failure-window classification needs.
 *  Additive: the resolved shape is unchanged, and the failure now
 *  lands in callers' existing catch paths (which already render a
 *  non-claimed fallback) instead of a fabricated success. */
export const computeCartTax = (
  sessionToken: string | null,
  lines: CartLineTaxInput[],
  currency: string,
): Promise<CartTaxResult> =>
  sessionToken
    ? commands.computeCartTaxScoped(sessionToken, lines, currency)
    : Promise.reject(new Error(CART_TAX_NO_SESSION_MESSAGE));

/** Batch-read the statutory rounding directive of each named rate
 *  (E1-5, over the E1-2 core batch door): `'half_up'` / `'truncate'` =
 *  the row carries a statutory directive that outranks the store
 *  preference; `null` = the '' column or an id that matched no live
 *  row — the preference applies, and a null is never a claimed
 *  directive. Unknown and absent read identically by contract. */
export const listTaxRateRoundingModesScoped = (
  sessionToken: string,
  rateIds: string[],
): Promise<Record<string, RoundingModeKey | null>> =>
  commands.listTaxRateRoundingModesScoped(sessionToken, rateIds);

/** List all tax rates for the store resolved from a session token. ADR #7. */
export const listTaxRatesScoped = (sessionToken: string): Promise<TaxRateDto[]> =>
  commands.listTaxRatesScoped(sessionToken);

/** Create a tax rate in the store resolved from a session token. ADR #7.
 *
 *  E1-6: the payload never carries `roundingMode: ''` — the empty value
 *  (the store-preference arm) is dropped at this boundary, so no caller
 *  can accidentally wire a claimed-directive-shaped key with an empty
 *  value. The backend column accepts ''|half_up|truncate either way,
 *  but omit is the contract the screen's select already renders. */
export const createTaxRateScoped = (
  sessionToken: string,
  args: CreateTaxRateArgs,
): Promise<TaxRateDto> => {
  const { roundingMode, ...rest } = args;
  // roundingMode is wire-additive (see CreateTaxRateArgs): it rides
  // the payload as an extra key serde drops until the backend Args
  // slice lands, so it is cast into the generated shape here.
  const payload = (
    roundingMode ? { ...rest, roundingMode } : rest
  ) as CreateTaxRateArgs_Deserialize;
  return commands.createTaxRateScoped(sessionToken, payload);
};

/** Update a tax rate in the store resolved from a session token. ADR #7.
 *
 *  E1-6: same boundary rule as {@link createTaxRateScoped} — `''`/absent
 *  roundingMode is omitted from the payload, never sent as a claim. */
export const updateTaxRateScoped = (
  sessionToken: string,
  args: UpdateTaxRateArgs,
): Promise<TaxRateDto> => {
  const { roundingMode, ...rest } = args;
  const payload = (
    roundingMode ? { ...rest, roundingMode } : rest
  ) as UpdateTaxRateArgs_Deserialize;
  return commands.updateTaxRateScoped(sessionToken, payload);
};

/** Delete a tax rate in the store resolved from a session token. ADR #7. */
export const deleteTaxRateScoped = (sessionToken: string, id: string): Promise<void> =>
  commands.deleteTaxRateScoped(sessionToken, id).then(() => undefined);

/** Get reference counts for a tax rate in the session store (TAX-03). */
export const getTaxRateDependencyCountsScoped = (
  sessionToken: string,
  id: string,
): Promise<TaxRateDependencyCounts> =>
  commands.getTaxRateDependencyCountsScoped(sessionToken, id);

/** List category-to-tax-rate assignments for a session store. ADR #7. */
export const listCategoryTaxRatesScoped = (
  sessionToken: string,
): Promise<CategoryTaxRateRow[]> => commands.listCategoryTaxRatesScoped(sessionToken);

/** Set category tax rates in the store resolved from a session token. ADR #7. */
export const setCategoryTaxRatesScoped = (
  sessionToken: string,
  args: SetCategoryTaxRatesArgs,
): Promise<void> =>
  commands.setCategoryTaxRatesScoped(sessionToken, args).then(() => undefined);
