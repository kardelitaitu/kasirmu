// ── Products: CRUD, variants, categories, barcode, stock adjustment ──
//
// Specta H2 (2026-12-25): DTO types and command functions are generated
// from Rust. The shared surface imports ui/src/api/generated/tablet.ts
// (both shells register the same product commands except the warehouse
// pair: desktop has list_warehouse_products_at_location, tablet has
// list_warehouse_products_scoped — the at-location wrapper below uses
// the desktop bindings and stays shell-guarded by its callers, as
// before). Generated calls route through loggedInvoke. Do not
// hand-mirror these DTOs here. Response DTOs re-export the generated
// `_Serialize` shape; argument types the `_Deserialize` shape.
//
// Product images (spec 0046b) are NOT migrated yet: those wrappers at
// the bottom still hand-mirror ProductImageDto's sibling surface and
// call loggedInvoke directly, pending the products_images domain.

import { loggedInvoke } from '@/utils/logged-invoke';
import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  AdjustStockArgs,
  CategoryDto,
  CreateCategoryArgs,
  CreateProductResult,
  CreateProductScopedArgs_Deserialize,
  ProductDto_Serialize,
  ProductImageDto,
  RecipeIngredientInputDto,
  RecipeItemDto,
  SetRecipeScopedArgs,
  UpdateCategoryArgs,
  UpdateProductResult,
  UpdateProductScopedArgs_Deserialize,
} from './generated/tablet';

/**
 * A product as returned by the backend. Field names/types are the
 * generated wire shape (`ProductDto_Serialize`); the fields the old
 * hand mirror declared optional stay optional here because UI code
 * constructs local/unsaved products and fixtures without them (the
 * backend itself always sends them). Plus two UI-only optional fields
 * the backend never sends: the retail screens read
 * `low_stock_threshold` / `high_stock_threshold` with defaults when
 * absent, and EditProductModal round-trips them on the local object.
 * They are not part of the IPC contract.
 */
type ProductDtoOptionalFields =
  | 'id'
  | 'cost_minor'
  | 'brand'
  | 'rack_location'
  | 'notes'
  | 'unit'
  | 'is_active'
  | 'default_supplier_id'
  | 'popularity_score'
  | 'image_hash'
  | 'images';
export type ProductDto = Omit<ProductDto_Serialize, ProductDtoOptionalFields> &
  Partial<Pick<ProductDto_Serialize, ProductDtoOptionalFields>> & {
    low_stock_threshold?: number | null;
    high_stock_threshold?: number | null;
  };

/** ADR #7: Scoped product creation — `userId` is read from session, not args. */
export type CreateProductScopedArgs = CreateProductScopedArgs_Deserialize;
/** ADR #7: Scoped product update — `userId` is read from session, not args. */
export type UpdateProductScopedArgs = UpdateProductScopedArgs_Deserialize;
/** Arguments for adjusting a product's stock quantity. */
export type { AdjustStockArgs };
/** A product category (generated; pilot domain, re-exported here for callers). */
export type { CategoryDto };
/** Arguments for creating a new product category. */
export type { CreateCategoryArgs };
/** Arguments for updating an existing product category. */
export type { UpdateCategoryArgs };
/** A product image assignment returned by the backend (spec 0046b). */
export type { ProductImageDto };
/** A recipe ingredient row returned by the backend. */
export type { RecipeItemDto };
/** Input for defining an ingredient row in a recipe. */
export type { RecipeIngredientInputDto };
/** Request payload for `setRecipeScoped`. */
export type { SetRecipeScopedArgs };

// ── Products ──────────────────────────────────────────────────────

/**
 * Fetch products scoped to the store resolved from a session token.
 *
 * ADR #4 / ADR #7 canonical pattern: The backend resolves the opaque
 * `sessionToken` to a `SessionContext` (containing `store_id`), opens
 * the store-scoped database, and returns only that store's products.
 *
 * This is the only door: the unscoped `list_products` it used to be preferred over is gone (T21)
 * -- neither shell registers it, and the desktop has no body for it at all, so "prefer this" was
 * describing a choice between one working call and one that cannot.
 *
 * Signature asymmetry (kept, Specta H2): the tablet command takes
 * limit/offset, the desktop command takes only the token and ignores
 * the extra keys — exactly what this wrapper sent before the migration.
 */
export const listProductsScoped = (
  sessionToken: string,
  limit?: number,
  offset?: number,
): Promise<ProductDto[]> =>
  commands.listProductsScoped(sessionToken, limit ?? null, offset ?? null);

/**
 * List inventory-tracked products with stock at a specific warehouse location.
 * Used by the warehouse workspace to show per-location stock levels.
 * Desktop-only command (tablet registers list_warehouse_products_scoped
 * with no location id); callers shell-guard this, as before.
 */
export const listWarehouseProductsAtLocation = (
  sessionToken: string,
  locationId: string,
): Promise<ProductDto[]> =>
  desktopCommands.listWarehouseProductsAtLocation(sessionToken, locationId);

export const createProductScoped = (
  sessionToken: string,
  args: CreateProductScopedArgs,
): Promise<CreateProductResult> => commands.createProductScoped(sessionToken, args);

export const updateProductScoped = (
  sessionToken: string,
  args: UpdateProductScopedArgs,
): Promise<UpdateProductResult> => commands.updateProductScoped(sessionToken, args);

/**
 * Record an acted-upon product search for the popularity index (ADR #37 D2).
 *
 * Fire-and-forget: failures are logged server-side and never surfaced.
 * The UI calls this when a search result is actually added to the cart.
 */
export const recordProductSearchScoped = (sessionToken: string, sku: string): Promise<void> =>
  commands.recordProductSearchScoped(sessionToken, sku)
    .then(() => undefined)
    .catch((err) => {
      // ADR #37 D3: non-blocking — a tracking failure must never fail an add-to-cart.
      console.warn('record_product_search_scoped failed (ignored)', err);
    });

/** ADR #7: Scoped product deletion — `userId` is read from session, not args. */
export const deleteProductScoped = (sessionToken: string, sku: string): Promise<void> =>
  commands.deleteProductScoped(sessionToken, { sku }).then(() => undefined);

// ── Barcode / SKU Lookup ───────────────────────────────────────────

/** ADR #7: Scoped barcode lookup using session token. */
export const lookupByBarcodeScoped = (
  sessionToken: string,
  barcode: string,
): Promise<ProductDto | null> => commands.lookupByBarcodeScoped(sessionToken, barcode);

/** Check whether a product tracks serial numbers, store-scoped. ADR #7. */
export const getProductTrackSerialScoped = (sessionToken: string, sku: string): Promise<boolean> =>
  commands.getProductTrackSerialScoped(sessionToken, sku);

/** ADR #7: Scoped SKU lookup using session token. */
export const lookupProductBySkuScoped = (
  sessionToken: string,
  sku: string,
): Promise<ProductDto | null> => commands.lookupProductBySkuScoped(sessionToken, sku);

// ── Inventory Adjustment ──────────────────────────────────────────

/**
 * Adjust stock scoped to the store resolved from a session token.
 *
 * The unscoped `adjustStock` wrapper was deleted in Specta H2
 * (2026-12-25): neither shell registered `adjust_stock`, no production
 * caller used it, and its ipc-parity allowlist entries (desktop +
 * tablet) shrank away with it.
 */
export const adjustStockScoped = (sessionToken: string, args: AdjustStockArgs): Promise<number> =>
  commands.adjustStockScoped(sessionToken, args);

// ── Categories ────────────────────────────────────────────────────

/** List all product categories for the store resolved from a session token. ADR #7. */
export const listCategoriesScoped = (sessionToken: string): Promise<CategoryDto[]> =>
  commands.listCategoriesScoped(sessionToken);

/** Create a new product category in the store resolved from a session token. ADR #7 (CAT-01). */
export const createCategoryScoped = (
  sessionToken: string,
  args: CreateCategoryArgs,
): Promise<{ id: string }> => commands.createCategoryScoped(sessionToken, args);

/** Update an existing product category in the store resolved from a session token. ADR #7 (CAT-01). */
export const updateCategoryScoped = (
  sessionToken: string,
  args: UpdateCategoryArgs,
): Promise<{ id: string }> => commands.updateCategoryScoped(sessionToken, args);

/** Delete a product category in the store resolved from a session token (CAT-01). */
export const deleteCategoryScoped = (
  sessionToken: string,
  id: string,
): Promise<{ affected_products: number }> =>
  commands.deleteCategoryScoped(sessionToken, { id });

// ── Product images (spec 0046b, not yet specta-migrated) ──────────

/**
 * Assign the image at `sourcePath` to `productId` at `slot` (1..=5).
 *
 * The ingest pipeline runs entirely in Rust (sniff → transcode → hash →
 * atomic write → DB assignment); only the file path crosses IPC. Returns
 * the 16-hex-char content hash of the transcoded image.
 */
export const productsSetImageScoped = (
  sessionToken: string,
  productId: string,
  slot: number,
  sourcePath: string,
): Promise<string> =>
  loggedInvoke<string>('products_set_image_scoped', { sessionToken, productId, slot, sourcePath });

/** Remove the image assignment at `slot` (the file is left for GC). */
export const productsClearImageScoped = (
  sessionToken: string,
  productId: string,
  slot: number,
): Promise<void> =>
  loggedInvoke<void>('products_clear_image_scoped', { sessionToken, productId, slot });

/** List the image assignments for a product, ordered by slot. */
export const productsListImagesScoped = (
  sessionToken: string,
  productId: string,
): Promise<ProductImageDto[]> =>
  loggedInvoke<ProductImageDto[]>('products_list_images_scoped', { sessionToken, productId });

// ── Recipe / BOM (ingredient deduction & authoring) ──────────────────

/** Fetch recipe ingredients for a parent product, store-scoped. */
export const getRecipeScoped = (
  sessionToken: string,
  parentProductId: string,
): Promise<RecipeItemDto[]> => commands.getRecipeScoped(sessionToken, parentProductId);

/** Set or replace the recipe ingredients for a parent product, store-scoped. */
export const setRecipeScoped = (
  sessionToken: string,
  args: SetRecipeScopedArgs,
): Promise<RecipeItemDto[]> => commands.setRecipeScoped(sessionToken, args);

/** Delete all recipe ingredients for a parent product, store-scoped. */
export const deleteRecipeScoped = (
  sessionToken: string,
  parentProductId: string,
): Promise<number> => commands.deleteRecipeScoped(sessionToken, parentProductId);
