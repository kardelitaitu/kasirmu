// ── Product bundles ────────────────────────────────────────────────
//
// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (generated/tablet.ts — both shells register the same six
// scoped doors; the tablet parameter order, session token first, is
// the one these wrappers have always used). Generated calls route
// through loggedInvoke. Do not hand-mirror these DTOs here. Response
// DTOs re-export the generated `_Serialize` shape (money fields are
// always present as `number | null`); the create arguments re-export
// `_Deserialize`, whose optional fields also admit explicit null.

import { commands } from './generated/tablet';
import type {
  BundleItem_Serialize,
  BundleWithItems_Serialize,
  CreateBundleArgs_Deserialize,
  ProductBundle_Serialize,
} from './generated/tablet';

/** A product bundle definition. */
export type ProductBundle = ProductBundle_Serialize;

/** An item (product) within a bundle. */
export type BundleItem = BundleItem_Serialize;

/** A bundle with its resolved items. */
export type BundleWithItems = BundleWithItems_Serialize;

/** Arguments for creating a new bundle. */
export type CreateBundleArgs = CreateBundleArgs_Deserialize;

/** List all product bundles (session-scoped). */
export const listBundles = (sessionToken: string): Promise<BundleWithItems[]> =>
  commands.listBundlesScoped(sessionToken);

/** Get a single bundle by its identifier (session-scoped). */
export const getBundle = (sessionToken: string, id: string): Promise<BundleWithItems | null> =>
  commands.getBundleScoped(sessionToken, id);

/** Create a new product bundle (session-scoped). */
export const createBundle = (sessionToken: string, args: CreateBundleArgs): Promise<BundleWithItems> =>
  commands.createBundleScoped(sessionToken, args);

/** Update an existing product bundle (session-scoped). */
export const updateBundle = (sessionToken: string, bundle: BundleWithItems): Promise<BundleWithItems> =>
  commands.updateBundleScoped(sessionToken, bundle);

/** Delete a product bundle by its identifier (session-scoped). */
export const deleteBundle = (sessionToken: string, id: string): Promise<void> =>
  commands.deleteBundleScoped(sessionToken, id).then(() => undefined);

/** Look up a bundle by its SKU (session-scoped). */
export const lookupBundleBySku = (sessionToken: string, sku: string): Promise<BundleWithItems | null> =>
  commands.lookupBundleBySkuScoped(sessionToken, sku);
