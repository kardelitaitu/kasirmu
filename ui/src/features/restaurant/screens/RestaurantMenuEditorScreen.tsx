// ── RestaurantMenuEditorScreen ─────────────────────────────────────────────
//
// The full-page menu editor reached from the restaurant POS sidebar. Two panes:
// a category rail on the left and the selected category's items on the right,
// each with full SaaS create / edit / delete capabilities.
//
// Why this exists: the POS surfaces the menu for SELLING (RestaurantMenu), and
// the only place an item could previously be authored was the retail Products
// workspace -- which is a different mental model (SKUs, stock levels, cost
// price) from what a restaurant manager is doing when they say "our menu".
//
// Header: mirrors RestaurantReceiptsScreen's header exactly (same
// .restaurant-settings-* classes, same back button, title icon, dirty badge and
// Save Changes action) so the two sidebar destinations read as one family.
//
// Invariants:
// - The dirty badge reflects a real draft diff; Save is disabled when clean.
// - Back is guarded: unsaved edits open the confirmation dialog, never a silent drop.
// - Items are addressed by SKU and categories by id; neither is ever rendered as
//   a raw identifier to the operator.
// - All money is integer minor units end to end (ADR: Money, never float). The
//   price field converts to/from major units at the boundary only.
// - All created and edited dishes are tagged with productType: 'restaurant' so they
//   immediately appear on the restaurant POS selling grid.

import { useState, useEffect, useCallback, useMemo, useRef, type CSSProperties } from 'react';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { Localized, useLocalization } from '@fluent/react';
import { l10nErrorMessage } from '@/utils/app-error';
import { asArray } from '@/utils/ipc-payload';
import { clampModifierBounds } from '@/utils/modifierBounds';
import { requiredLocalized } from '@/components';
import { UnsavedChangesDialog } from '@/components/UnsavedChangesDialog';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { useToast } from '@/components/Toast';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useOptionalCurrency } from '@/contexts/CurrencyContext';
import { formatMoney } from '@/types/domain';
import {
  listProductsScoped,
  createProductScoped,
  updateProductScoped,
  deleteProductScoped,
  listCategoriesScoped,
  createCategoryScoped,
  updateCategoryScoped,
  deleteCategoryScoped,
  type ProductDto,
  type CategoryDto,
} from '@/api/products';
import { invalidateCatalog } from '@/utils/catalog-cache';
import {
  CATEGORY_ICON_OPTIONS,
  CATEGORY_ICON_IDS,
  CATEGORY_COLOURS,
  categoryIconLabelId,
  nextRadioValue,
  randomCategoryIcon,
  randomCategoryColour,
} from '@/features/categories/categoryIcons';
import { CategoryIconSvg } from '@/features/categories/CategoryIconSvg';
import {
  parsePriceToMinor,
  formatMinorForInput,
  generateMenuSku,
  filterMenuItems,
  sortMenuItems,
  createDuplicateDraft,
  parseDraftNotes,
  parseDraftModifierGroups,
  serializeDraftMenuNotes,
  type MenuItemStatusFilter,
  type MenuItemSortOption,
  type DraftModifierGroup,
  type DraftModifierOption,
} from './menuEditorLogic';
import { RecipeEditorModal } from '@/features/products/RecipeEditorModal';
import './RestaurantSettingsScreens.css';
import './RestaurantMenuEditorScreen.css';

/** True when the event target sits inside a dialog element. A keydown
 * dispatched on `document` (or any non-Element target) has no closest(),
 * and the unguarded call threw inside the listener. */
const isInsideDialog = (target: EventTarget | null): boolean =>
  target instanceof Element && target.closest('[role="dialog"]') !== null;

/**
 * A menu item being authored. Price is held in minor units, as the API wants.
 */
/**
 * Keep a draft group satisfiable after any edit.
 *
 * The POS accepts a dish only when every group satisfies min <= count <= max
 * (`ItemModifierModal.isGroupValid`), so a group whose minimum exceeds its maximum —
 * or the number of options on offer — can never be added to an order. The bounds are
 * typed by hand and options are removed by hand, so both mutations normalise through
 * `clampModifierBounds`; the rule itself lives in `@/utils/modifierBounds`.
 */
function clampDraftGroup(g: DraftModifierGroup): DraftModifierGroup {
  const bounds = clampModifierBounds({
    minSelections: g.minSelections,
    maxSelections: g.maxSelections,
    optionCount: g.options.length,
  });
  return bounds.minSelections === g.minSelections && bounds.maxSelections === g.maxSelections
    ? g
    : { ...g, ...bounds };
}

interface MenuDraft {
  sku: string | null;
  name: string;
  categoryName: string;
  priceMinor: number;
  priceInput?: string;
  isActive: boolean;
  notes: string;
  modifierGroups: DraftModifierGroup[];
}

/** Form state for category creation or editing modal. */
interface CategoryModalState {
  id?: string;
  name: string;
  icon: string;
  colour: string;
}

/** Decorative pencil glyph. */
function EditGlyph() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="15"
      height="15"
      aria-hidden="true"
    >
      <path d="M12 20h9" />
      <path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z" />
    </svg>
  );
}

/** Decorative trash glyph. */
function TrashGlyph() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="15"
      height="15"
      aria-hidden="true"
    >
      <path d="M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" />
    </svg>
  );
}

/** Decorative search glyph. */
function SearchGlyph() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="16"
      height="16"
      aria-hidden="true"
    >
      <circle cx="11" cy="11" r="8" />
      <line x1="21" y1="21" x2="16.65" y2="16.65" />
    </svg>
  );
}

/** Decorative layers glyph for "All Items" category. */
function LayersGlyph() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="18"
      height="18"
      aria-hidden="true"
    >
      <path d="m12 2 10 5-10 5L2 7l10-5Z" />
      <path d="m2 17 10 5 10-5" />
      <path d="m2 12 10 5 10-5" />
    </svg>
  );
}

/** Decorative note glyph for dish description / prep notes. */
function NoteGlyph() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="13"
      height="13"
      aria-hidden="true"
    >
      <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
      <polyline points="14 2 14 8 20 8" />
      <line x1="16" y1="13" x2="8" y2="13" />
      <line x1="16" y1="17" x2="8" y2="17" />
    </svg>
  );
}

/** Decorative duplicate / copy glyph. */
function CopyGlyph() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="15"
      height="15"
      aria-hidden="true"
    >
      <rect width="14" height="14" x="8" y="8" rx="2" ry="2" />
      <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
    </svg>
  );
}

/** Decorative recipe / book glyph for BOM management. */
function RecipeGlyph() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="15"
      height="15"
      aria-hidden="true"
    >
      <path d="M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H20v20H6.5a2.5 2.5 0 0 1-2.5-2.5Z" />
      <path d="M6 6h10" />
      <path d="M6 10h10" />
    </svg>
  );
}

const EMPTY_DRAFT: MenuDraft = {
  sku: null,
  name: '',
  categoryName: '',
  priceMinor: 0,
  priceInput: '',
  isActive: true,
  notes: '',
  modifierGroups: [],
};

export interface RestaurantMenuEditorScreenProps {
  onBack?: () => void;
  sessionToken?: string | null;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export default function RestaurantMenuEditorScreen({
  onBack,
  sessionToken: propSessionToken,
}: RestaurantMenuEditorScreenProps) {
  const { sessionToken: contextSessionToken } = useWorkspace();
  const sessionToken = propSessionToken || contextSessionToken || '';
  const { l10n } = useLocalization();
  const { addToast } = useToast();

  const [items, setItems] = useState<ProductDto[]>([]);
  const [categories, setCategories] = useState<CategoryDto[]>([]);
  // The selected category's NAME. Empty string means "All Items".
  const [selectedCategoryName, setSelectedCategoryName] = useState<string>('');
  const [searchQuery, setSearchQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<MenuItemStatusFilter>('all');
  const [sortOption, setSortOption] = useState<MenuItemSortOption>('default');
  const [bulkUpdating, setBulkUpdating] = useState(false);
  const [draft, setDraft] = useState<MenuDraft | null>(null);
  const [categoryModal, setCategoryModal] = useState<CategoryModalState | null>(null);
  const [recipeModalTarget, setRecipeModalTarget] = useState<{ id?: string | undefined; sku: string; name: string } | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [categorySaving, setCategorySaving] = useState(false);
  /** Synchronous mirror of `categorySaving` — see the re-entry guard in `handleSaveCategory`. */
  const categorySavingRef = useRef(false);
  const [dirty, setDirty] = useState(false);
  const [showUnsavedDialog, setShowUnsavedDialog] = useState(false);

  const [deleteItemTarget, setDeleteItemTarget] = useState<ProductDto | null>(null);
  const [deleteCategoryTarget, setDeleteCategoryTarget] = useState<CategoryDto | null>(null);

  const iconRadioRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const formRef = useRef<HTMLFormElement>(null);
  // Focus management for the category modal. It declared aria-modal="true" with no trap,
  // so focus stayed on the page behind it and Tab left the dialog on the FIRST press —
  // measured. Every sibling POS dialog uses this hook (ItemModifierModal:253,
  // SplitBillModal:37, PromotionsModal:66, RefundModal:176, PriceOverrideModal:176,
  // StockShortfallDialog:115, RestaurantCartSheet, OpenBillModals). Escape is NOT
  // handled here: the screen's own document-level listener already closes the modal
  // (and stops the back-navigation), so a second handler would double-fire.
  const categoryModalRef = useRef<HTMLDivElement>(null);
  useFocusTrap(categoryModalRef, categoryModal !== null, () => setCategoryModal(null));

  const currencyCtx = useOptionalCurrency();
  const currency = currencyCtx?.currency || 'IDR';

  const loadSeqRef = useRef(0);
  // `allSettled` correctly keeps the last-known items when a read fails, but
  // nothing recorded that the load FAILED — so on a first load the grid fell
  // through to "No items in this category yet." with a "New Item" call to
  // action, and the rail counts read 0. A manager on a busy service read that
  // as "my menu was wiped". Flag it so the empty state is not a claim.
  const [loadFailed, setLoadFailed] = useState(false);

  // Load menu products and categories
  const reloadData = useCallback(async () => {
    if (!sessionToken) {
      setLoading(false);
      return;
    }
    const seq = ++loadSeqRef.current;
    setLoadFailed(false);
    try {
      const [prodsRes, catsRes] = await Promise.allSettled([
        listProductsScoped(sessionToken),
        listCategoriesScoped(sessionToken),
      ]);
      if (seq !== loadSeqRef.current) return;

      if (prodsRes.status === 'fulfilled') {
        setItems(asArray<ProductDto>(prodsRes.value));
      } else {
        setLoadFailed(true);
        addToast({
          message: l10nErrorMessage(prodsRes.reason, l10n, 'restaurant-menu-editor-error-load'),
          type: 'error',
        });
      }

      if (catsRes.status === 'fulfilled') {
        const fetchedCats = asArray<CategoryDto>(catsRes.value);
        setCategories(fetchedCats);
      } else {
        setLoadFailed(true);
        addToast({
          message: l10nErrorMessage(catsRes.reason, l10n, 'restaurant-menu-editor-error-load'),
          type: 'error',
        });
      }
    } finally {
      if (seq === loadSeqRef.current) {
        setLoading(false);
      }
    }
  }, [sessionToken, addToast, l10n]);

  useEffect(() => {
    void reloadData();
  }, [reloadData]);

  // Keep menu editor focused on restaurant products (or items created here)
  //
  // `'standard'` was a dead variant: migration 20261020_product_type_check.sql closes
  // `products.product_type` to ('retail','restaurant','service') and backfills every
  // legacy / NULL / 'both' row to 'retail'. The comparison matched nothing a real read
  // can return. The `!p.product_type` arm STAYS, unlike its twin in RestaurantMenu.tsx —
  // this screen creates items in memory before they are persisted, and an item that has
  // not round-tripped yet has no type.
  const restaurantItems = useMemo(
    () => items.filter((p) => p.product_type === 'restaurant' || !p.product_type),
    [items],
  );

  // Filter items matching active category, status, and query
  const filteredItems = useMemo(
    () =>
      filterMenuItems({
        items: restaurantItems,
        selectedCategoryName,
        searchQuery,
        statusFilter,
      }),
    [restaurantItems, selectedCategoryName, searchQuery, statusFilter],
  );

  // Sort items according to active sort option
  const processedItems = useMemo(
    () => sortMenuItems(filteredItems, sortOption),
    [filteredItems, sortOption],
  );

  /** Resolve category name to id for backend calls. */
  const categoryIdFor = useCallback(
    (name: string): string | null => {
      const trimmed = name.trim().toLowerCase();
      if (!trimmed || trimmed === 'all') return null;
      return (
        categories.find((c) => c.name.trim().toLowerCase() === trimmed)?.id ??
        categories.find((c) => c.id.toLowerCase() === trimmed)?.id ??
        null
      );
    },
    [categories],
  );

  // ── Item Actions ──────────────────────────────────────────────────

  const beginCreate = useCallback(() => {
    const defaultCat =
      selectedCategoryName && selectedCategoryName !== 'all'
        ? selectedCategoryName
        : (categories[0]?.name || '');
    setDraft({
      ...EMPTY_DRAFT,
      categoryName: defaultCat,
      notes: '',
      modifierGroups: [],
    });
    setDirty(true);
    setTimeout(() => {
      formRef.current?.scrollIntoView?.({ behavior: 'smooth', block: 'nearest' });
    }, 50);
  }, [selectedCategoryName, categories]);

  const beginEdit = useCallback((p: ProductDto) => {
    setDraft({
      sku: p.sku,
      name: p.name,
      categoryName: p.category ?? '',
      priceMinor: p.price.minor_units,
      priceInput: formatMinorForInput(p.price.minor_units, currency),
      isActive: p.is_active !== false,
      notes: parseDraftNotes(p.notes),
      // A record written by an older build can already be impossible; clamp as it is
      // opened so the editor shows a satisfiable pair and the next save heals the record.
      modifierGroups: parseDraftModifierGroups(p.notes).map(clampDraftGroup),
    });
    setDirty(true);
    setTimeout(() => {
      formRef.current?.scrollIntoView?.({ behavior: 'smooth', block: 'nearest' });
    }, 50);
  }, [currency]);

  const handleDuplicateItem = useCallback((p: ProductDto) => {
    const dup = createDuplicateDraft(p);
    setDraft({
      ...dup,
      priceInput: formatMinorForInput(p.price.minor_units, currency),
    });
    setDirty(true);
    setTimeout(() => {
      formRef.current?.scrollIntoView?.({ behavior: 'smooth', block: 'nearest' });
    }, 50);
  }, [currency]);

  const cancelDraft = useCallback(() => {
    setDraft(null);
    setDirty(false);
  }, []);

  const handleToggleItemAvailability = useCallback(
    async (p: ProductDto) => {
      if (!sessionToken) {
        // Reported, not dropped: the toggle would flip back with nothing said.
        addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
        return;
      }
      const nextActive = p.is_active === false;
      // Optimistic update
      setItems((prev) =>
        prev.map((item) => (item.sku === p.sku ? { ...item, is_active: nextActive } : item)),
      );
      try {
        await updateProductScoped(sessionToken, {
          sku: p.sku,
          name: p.name,
          priceMinor: p.price.minor_units,
          currency,
          categoryId: categoryIdFor(p.category ?? ''),
          productType: 'restaurant',
          taxRateIds: p.tax_rate_ids ?? [],
          isActive: nextActive,
          notes: p.notes ?? null,
        });
        invalidateCatalog(sessionToken);
        addToast({
          message: l10n.getString('restaurant-menu-editor-save-success'),
          type: 'success',
        });
      } catch (err) {
        // Rollback
        setItems((prev) =>
          prev.map((item) => (item.sku === p.sku ? { ...item, is_active: !nextActive } : item)),
        );
        addToast({
          message: l10nErrorMessage(err, l10n, 'restaurant-menu-editor-error-save'),
          type: 'error',
        });
      }
    },
    [sessionToken, categoryIdFor, addToast, l10n, currency],
  );

  const handleBulkSetAvailability = useCallback(
    async (targetActive: boolean) => {
      if (!sessionToken) {
        // Reported, not dropped. See handleToggleItemAvailability above.
        addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
        return;
      }
      if (bulkUpdating) return;
      const targetItems = filteredItems.filter((p) => (p.is_active !== false) !== targetActive);
      if (targetItems.length === 0) return;

      setBulkUpdating(true);
      const targetSkus = new Set(targetItems.map((p) => p.sku));
      setItems((prev) =>
        prev.map((item) =>
          targetSkus.has(item.sku) ? { ...item, is_active: targetActive } : item,
        ),
      );

      try {
        await Promise.all(
          targetItems.map((p) =>
            updateProductScoped(sessionToken, {
              sku: p.sku,
              name: p.name,
              priceMinor: p.price.minor_units,
              currency,
              categoryId: categoryIdFor(p.category ?? ''),
              productType: 'restaurant',
              taxRateIds: p.tax_rate_ids ?? [],
              isActive: targetActive,
              notes: p.notes ?? null,
            }),
          ),
        );
        invalidateCatalog(sessionToken);
        addToast({
          message: l10n.getString('restaurant-menu-editor-bulk-updated', {
            count: targetItems.length,
          }),
          type: 'success',
        });
      } catch (err) {
        // REPORT FIRST, then resync. The failure toast was queued AFTER an `await` inside
        // this same catch block, so a second rejection (the resync read) escaped as an
        // unhandled rejection and the operator saw NOTHING — while the optimistic bulk
        // update stayed on screen as if it had been saved.
        addToast({
          message: l10nErrorMessage(err, l10n, 'restaurant-menu-editor-error-save'),
          type: 'error',
        });
        // The resync is its own attempt: if it fails too, keep the last known items
        // rather than blanking the menu, and say so instead of silently reverting.
        try {
          const freshProds = await listProductsScoped(sessionToken);
          setItems(freshProds);
        } catch (rereadErr) {
          addToast({
            message: l10nErrorMessage(rereadErr, l10n, 'restaurant-menu-editor-error-save'),
            type: 'error',
          });
        }
      } finally {
        setBulkUpdating(false);
      }
    },
    [sessionToken, bulkUpdating, filteredItems, currency, categoryIdFor, addToast, l10n],
  );

  const handleAddModifierGroup = useCallback(() => {
    setDraft((prev) => {
      if (!prev) return prev;
      const newGroup: DraftModifierGroup = {
        id: `mg-${Date.now().toString(36)}-${prev.modifierGroups.length}`,
        name: '',
        minSelections: 0,
        maxSelections: 1,
        options: [
          {
            id: `opt-${Date.now().toString(36)}-0`,
            name: '',
            priceMinor: 0,
          },
        ],
      };
      return {
        ...prev,
        modifierGroups: [...prev.modifierGroups, newGroup],
      };
    });
    setDirty(true);
  }, []);

  const handleRemoveModifierGroup = useCallback((groupId: string) => {
    setDraft((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        modifierGroups: prev.modifierGroups.filter((g) => g.id !== groupId),
      };
    });
    setDirty(true);
  }, []);

  const handleUpdateModifierGroup = useCallback(
    (groupId: string, patch: Partial<DraftModifierGroup>) => {
      setDraft((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          modifierGroups: prev.modifierGroups.map((g) =>
            g.id === groupId ? clampDraftGroup({ ...g, ...patch }) : g,
          ),
        };
      });
      setDirty(true);
    },
    [],
  );

  const handleAddModifierOption = useCallback((groupId: string) => {
    setDraft((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        modifierGroups: prev.modifierGroups.map((g) => {
          if (g.id !== groupId) return g;
          const newOpt: DraftModifierOption = {
            id: `opt-${Date.now().toString(36)}-${g.options.length}`,
            name: '',
            priceMinor: 0,
          };
          return clampDraftGroup({
            ...g,
            options: [...g.options, newOpt],
          });
        }),
      };
    });
    setDirty(true);
  }, []);

  const handleRemoveModifierOption = useCallback((groupId: string, optionId: string) => {
    setDraft((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        modifierGroups: prev.modifierGroups.map((g) => {
          if (g.id !== groupId) return g;
          return clampDraftGroup({
            ...g,
            options: g.options.filter((o) => o.id !== optionId),
          });
        }),
      };
    });
    setDirty(true);
  }, []);

  const handleUpdateModifierOption = useCallback(
    (groupId: string, optionId: string, patch: Partial<DraftModifierOption>) => {
      setDraft((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          modifierGroups: prev.modifierGroups.map((g) => {
            if (g.id !== groupId) return g;
            return {
              ...g,
              options: g.options.map((o) => (o.id === optionId ? { ...o, ...patch } : o)),
            };
          }),
        };
      });
      setDirty(true);
    },
    [],
  );

  // Re-entry guard. `saving` is React state and commits on the NEXT render, so the second
  // dispatch of a real double tap still enters this handler. The CREATE arm mints a fresh SKU
  // on every call -- `generateMenuSku` mixes a monotonic counter with `Math.random()`
  // (menuEditorLogic.ts:39-48) -- and `products.sku` is UNIQUE, so the replay is REFUSED and
  // the catch reports `restaurant-menu-editor-error-save`: "could not save" over a dish that
  // WAS created. The draft then stays on screen with the error, so the operator's reasonable
  // next move is to press Save again, producing a third refusal.
  const savePendingRef = useRef(false);

  const handleSaveDraft = useCallback(async () => {
    if (!draft || !sessionToken || !draft.name.trim()) return;
    if (savePendingRef.current) return;
    savePendingRef.current = true;
    setSaving(true);
    const resolvedPriceMinor =
      draft.priceInput !== undefined
        ? (parsePriceToMinor(draft.priceInput, currency) ?? draft.priceMinor)
        : draft.priceMinor;

    const resolvedModifierGroups = draft.modifierGroups.map((g) => ({
      ...g,
      options: g.options.map((opt) => ({
        ...opt,
        priceMinor:
          opt.priceInput !== undefined
            ? (parsePriceToMinor(opt.priceInput, currency) ?? opt.priceMinor)
            : opt.priceMinor,
      })),
    }));

    const finalNotes = serializeDraftMenuNotes(draft.notes, resolvedModifierGroups);
    try {
      if (draft.sku) {
        await updateProductScoped(sessionToken, {
          sku: draft.sku,
          name: draft.name.trim(),
          priceMinor: resolvedPriceMinor,
          currency,
          categoryId: categoryIdFor(draft.categoryName),
          productType: 'restaurant',
          taxRateIds: [],
          isActive: draft.isActive,
          notes: finalNotes,
        });
      } else {
        const sku = generateMenuSku();
        await createProductScoped(sessionToken, {
          sku,
          name: draft.name.trim(),
          priceMinor: resolvedPriceMinor,
          currency,
          categoryId: categoryIdFor(draft.categoryName),
          productType: 'restaurant',
          initialStock: 0,
          taxRateIds: [],
          isActive: draft.isActive,
          notes: finalNotes,
        });
      }
      invalidateCatalog(sessionToken);
      await reloadData();
      setDraft(null);
      setDirty(false);
      addToast({ message: l10n.getString('restaurant-menu-editor-save-success'), type: 'success' });
    } catch (err) {
      addToast({
        message: l10nErrorMessage(err, l10n, 'restaurant-menu-editor-error-save'),
        type: 'error',
      });
    } finally {
      savePendingRef.current = false;
      setSaving(false);
    }
  }, [draft, sessionToken, categoryIdFor, addToast, l10n, currency, reloadData]);

  const handleDeleteItem = useCallback(
    async (sku: string) => {
      if (!sessionToken) {
        // Reported, not dropped: the operator taps Delete, the item stays, and
        // nothing says why. Reachable when the session lapses while the editor is
        // open. Same repair as StockShortfallDialog (0b9e88694) and
        // RestaurantSettingsScreen; every other outcome here already toasts.
        addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
        return;
      }
      try {
        await deleteProductScoped(sessionToken, sku);
        invalidateCatalog(sessionToken);
        await reloadData();
        if (draft?.sku === sku) cancelDraft();
        addToast({ message: l10n.getString('restaurant-menu-editor-delete-success'), type: 'success' });
      } catch (err) {
        addToast({
          message: l10nErrorMessage(err, l10n, 'restaurant-menu-editor-error-delete'),
          type: 'error',
        });
      }
    },
    [sessionToken, draft, cancelDraft, addToast, l10n, reloadData],
  );

  // ── Category Actions ──────────────────────────────────────────────

  const beginCreateCategory = useCallback(() => {
    setCategoryModal({
      name: '',
      icon: randomCategoryIcon(),
      colour: randomCategoryColour(),
    });
  }, []);

  const beginEditCategory = useCallback((c: CategoryDto) => {
    setCategoryModal({
      id: c.id,
      name: c.name,
      icon: c.icon || randomCategoryIcon(),
      colour: c.colour || CATEGORY_COLOURS[0]!,
    });
  }, []);

  const handleSaveCategory = useCallback(async () => {
    if (!sessionToken) {
      // Reported, not dropped: the category modal would otherwise sit there mute.
      addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    if (!categoryModal) return;
    const trimmedName = categoryModal.name.trim();
    if (!trimmedName) return;

    // Prevent duplicate category names with immediate localized feedback
    const isDuplicate = categories.some(
      (c) => c.name.toLowerCase() === trimmedName.toLowerCase() && c.id !== categoryModal.id,
    );
    if (isDuplicate) {
      addToast({
        message:
          requiredLocalized(l10n, 'restaurant-menu-editor-category-name-exists'),
        type: 'error',
      });
      return;
    }

    // Re-entry guard, after the duplicate-name check. Edit is a same-row UPDATE, but
    // CREATE mints a fresh id and inserts -- and the only thing standing between a replay
    // and a second category row is `categories.name UNIQUE`, which REFUSES the second
    // insert and lands in the catch as restaurant-menu-editor-error-save, an error over a
    // category that was created. This screen's already-saved categories are in
    // `categories`, so the duplicate check above cannot see the one still in flight.
    if (categorySavingRef.current) return;
    categorySavingRef.current = true;
    setCategorySaving(true);
    try {
      if (categoryModal.id) {
        // Edit category
        const oldCat = categories.find((c) => c.id === categoryModal.id);
        const oldName = oldCat?.name ?? '';
        await updateCategoryScoped(sessionToken, {
          id: categoryModal.id,
          name: trimmedName,
          colour: categoryModal.colour,
          icon: categoryModal.icon,
        });
        invalidateCatalog(sessionToken);
        await reloadData();

        // Rehome products if the category name changed
        if (oldName && oldName !== trimmedName) {
          if (selectedCategoryName === oldName) setSelectedCategoryName(trimmedName);
        }

        addToast({
          message: l10n.getString('restaurant-menu-editor-category-saved'),
          type: 'success',
        });
      } else {
        // Create category
        const id = `cat-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
        await createCategoryScoped(sessionToken, {
          id,
          name: trimmedName,
          colour: categoryModal.colour,
          icon: categoryModal.icon,
        });
        invalidateCatalog(sessionToken);
        await reloadData();
        setSelectedCategoryName(trimmedName);
        addToast({
          message: l10n.getString('restaurant-menu-editor-save-success'),
          type: 'success',
        });
      }
      setCategoryModal(null);
    } catch (err) {
      addToast({
        message: l10nErrorMessage(err, l10n, 'restaurant-menu-editor-error-save'),
        type: 'error',
      });
    } finally {
      categorySavingRef.current = false;
      setCategorySaving(false);
    }
  }, [categoryModal, categories, selectedCategoryName, sessionToken, addToast, l10n, reloadData]);

  const handleDeleteCategory = useCallback(
    async (category: CategoryDto) => {
      if (!sessionToken) {
        // Same repair as handleDeleteItem above; see the note there.
        addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
        return;
      }
      try {
        const res = await deleteCategoryScoped(sessionToken, category.id);
        invalidateCatalog(sessionToken);
        await reloadData();
        if (selectedCategoryName === category.name) setSelectedCategoryName('');
        if (res?.affected_products) {
          addToast({
            message: l10n.getString('restaurant-menu-editor-category-deleted-moved', {
              count: res.affected_products,
            }),
            type: 'success',
          });
        } else {
          addToast({ message: l10n.getString('restaurant-menu-editor-delete-success'), type: 'success' });
        }
      } catch (err) {
        addToast({
          message: l10nErrorMessage(err, l10n, 'restaurant-menu-editor-error-delete'),
          type: 'error',
        });
      }
    },
    [sessionToken, selectedCategoryName, addToast, l10n, reloadData],
  );

  // ── Back Guard ────────────────────────────────────────────────────

  const handleRequestBack = useCallback(() => {
    if (dirty) {
      setShowUnsavedDialog(true);
    } else {
      onBack?.();
    }
  }, [dirty, onBack]);

  // ⚠️ CAPTURE PHASE, and that is load-bearing — not a style choice.
  //
  // This handler owns Escape for the editor, but for a long time it never got the
  // chance to run. `PosScreen` mounts its OWN Escape cascade for the restaurant
  // workspace (`PosScreen.tsx:2134`, re-measured 2026-12-24; earlier notes said :1996 and :2069), which
  // treats the menu editor as a sub-screen
  // and closes the whole thing. Both listeners were on the same bubble phase, so
  // whichever was registered first on `document` won, and that was PosScreen — this
  // editor unmounted before its handler was ever called. Measured 2026-10-17
  // (round 177) with an instrumented handler: `handler log=[]`.
  //
  // The consequence was a real defect on an UNTOUCHED item form: Escape threw the
  // operator out of the editor and back onto the sales grid, losing the form. With a
  // DIRTY form the unsaved-changes dialog happened to catch it, so the hole showed
  // exactly when someone pressed Escape to abandon a form they had decided not to
  // fill in — the common case.
  //
  // Capture fixes it at the right layer: this component is INSIDE PosScreen, so its
  // handler is by definition closer to the focused element and must get the key
  // first. The round-177 note proposed asking the editor whether it consumed the
  // key; capture is the same ordering expressed by the DOM rather than by a
  // hand-rolled handshake, and it needs no new prop.
  useEffect(() => {
    if (!onBack) return;
    const handler = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (categoryModal) {
        // ⚠️ THE CLAIM IS THE STOP, NOT THE `return`. Capture runs first, so this
        // handler sees the key BEFORE PosScreen — but the event then continues to
        // PosScreen's own Escape cascade (`PosScreen.tsx:2143`, re-measured 2026-12-26;
        // the note previously said `:2027`, and before that `:2000`), which closes the
        // whole editor. Returning without stopping means the layer below acts on a
        // key this layer already used. Measured 2026-10-17: the handler ran with
        // `onBack=true draft=true`, called `cancelDraft()`, and the editor STILL
        // disappeared — because nothing prevented the bubble phase.
        e.preventDefault();
        e.stopPropagation();
        setCategoryModal(null);
        return;
      }
      if (isInsideDialog(e.target)) return;
      // The open ITEM FORM is a plain <form>, not a dialog, so the guard above
      // cannot see it. Abandoning the form is the correct response to Escape here —
      // the operator is one layer in, and dropping the whole editor would discard
      // the list they were working on too.
      if (draft) {
        e.preventDefault();
        e.stopPropagation();
        cancelDraft();
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      handleRequestBack();
    };
    document.addEventListener('keydown', handler, true);
    return () => document.removeEventListener('keydown', handler, true);
  }, [onBack, categoryModal, handleRequestBack, draft, cancelDraft]);

  // Total counts for status pills
  const totalInCategory = useMemo(
    () =>
      restaurantItems.filter(
        (p) => !selectedCategoryName || (p.category ?? '') === selectedCategoryName,
      ).length,
    [restaurantItems, selectedCategoryName],
  );
  const availableInCategory = useMemo(
    () =>
      restaurantItems.filter(
        (p) =>
          (!selectedCategoryName || (p.category ?? '') === selectedCategoryName) &&
          p.is_active !== false,
      ).length,
    [restaurantItems, selectedCategoryName],
  );
  const hiddenInCategory = useMemo(
    () =>
      restaurantItems.filter(
        (p) =>
          (!selectedCategoryName || (p.category ?? '') === selectedCategoryName) &&
          p.is_active === false,
      ).length,
    [restaurantItems, selectedCategoryName],
  );

  return (
    <div className="restaurant-settings-screen">
      {/* ── Page Header ────────────────────────────────────────── */}
      <header className="restaurant-settings-header" data-testid="restaurant-menu-editor-header">
        <div className="restaurant-settings-header-lead">
          {onBack && (
            <button
              type="button"
              className="restaurant-settings-back-btn"
              onClick={handleRequestBack}
              aria-label={requiredLocalized(l10n, 'back')}
              data-testid="restaurant-menu-editor-back-btn"
            >
              <svg
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                width="18"
                height="18"
                aria-hidden="true"
              >
                <line x1="19" y1="12" x2="5" y2="12" />
                <polyline points="12 19 5 12 12 5" />
              </svg>
            </button>
          )}
          <div className="restaurant-settings-header-title-group">
            <span
              className="restaurant-settings-header-icon"
              data-testid="restaurant-menu-editor-icon"
              aria-hidden="true"
            >
              <svg
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                width="20"
                height="20"
                aria-hidden="true"
              >
                <path d="M4 3h11l5 5v13a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1Z" />
                <path d="M14 3v6h6" />
                <path d="M8 13h8M8 17h5" />
              </svg>
            </span>
            <Localized id="restaurant-menu-editor-title">
              <h1 className="restaurant-settings-title" data-testid="restaurant-menu-editor-title">
                Menu Editor
              </h1>
            </Localized>
          </div>
        </div>

        <div className="restaurant-settings-header-actions">
          <span
            className="restaurant-settings-header-dirty"
            style={{ color: dirty ? 'var(--color-warning)' : 'var(--color-fg-muted)' }}
          >
            {dirty ? (
              <Localized id="restaurant-unsaved-changes">Unsaved changes</Localized>
            ) : (
              <Localized id="restaurant-all-saved">All changes saved</Localized>
            )}
          </span>
          <button
            type="button"
            className="btn btn--primary btn--md"
            // ⚠️ The name is part of the gate because `handleSaveDraft` RETURNS SILENTLY on a
            // blank one (`handleSaveDraft`’s own `!draft || !sessionToken || !draft.name.trim()` return).
            // Measured 2026-10-14 before this fix: New Item opens the form with `name: ''`
            // (`EMPTY_DRAFT`, spread by `beginCreate`) and Save rendered ENABLED, and
            // clicking it produced no request, no toast and no state change — the operator
            // taps Save and the till does nothing without saying why.
            //
            // Disabled rather than validated-on-click: the field is the first thing in the form
            // and the ONLY required one, so an enabled button beside an empty required field is
            // the misleading state. `!draft.name.trim()` matches the handler's own test exactly,
            // so the button can never be armed for a save the handler would refuse.
            disabled={!draft || saving || !draft.name.trim()}
            aria-busy={saving || undefined}
            onClick={handleSaveDraft}
            data-testid="restaurant-menu-editor-save-btn"
          >
            <Localized id="save">Save Changes</Localized>
          </button>
        </div>
      </header>

      {/* ── Main Layout: Category Rail + Items View ─────────────── */}
      <div className="restaurant-settings-main">
        <div className="restaurant-menu-editor-layout">
          {/* ── Rail: Categories ── */}
          <aside className="restaurant-menu-editor-rail" aria-label={l10n.getString('restaurant-menu-editor-categories')}>
            <div className="restaurant-menu-editor-rail-head">
              <Localized id="restaurant-menu-editor-categories">
                <span>Categories</span>
              </Localized>
            </div>

            <button
              type="button"
              className="btn btn--secondary btn--sm restaurant-menu-editor-btn-add-cat"
              onClick={beginCreateCategory}
              data-testid="restaurant-menu-editor-btn-add-cat"
            >
              <span aria-hidden="true">+</span>{' '}
              <Localized id="restaurant-menu-editor-add-category">Add</Localized>
            </button>

            <ul className="restaurant-menu-editor-category-list">
              {/* All Items Option */}
              <li>
                <button
                  type="button"
                  className={`restaurant-menu-editor-category${selectedCategoryName === '' ? ' restaurant-menu-editor-category--active' : ''}`}
                  onClick={() => setSelectedCategoryName('')}
                  aria-current={selectedCategoryName === '' ? 'true' : undefined}
                >
                  <span className="restaurant-menu-editor-category-icon-box">
                    <LayersGlyph />
                  </span>
                  <span className="restaurant-menu-editor-category-name">
                    <Localized id="restaurant-menu-editor-all-categories">All Items</Localized>
                  </span>
                  <span className="restaurant-menu-editor-category-count">
                    {restaurantItems.length}
                  </span>
                </button>
              </li>

              {/* Categorised options */}
              {categories.map((c) => (
                <li key={c.id}>
                  <button
                    type="button"
                    className={`restaurant-menu-editor-category${c.name === selectedCategoryName ? ' restaurant-menu-editor-category--active' : ''}`}
                    onClick={() => setSelectedCategoryName(c.name)}
                    aria-current={c.name === selectedCategoryName ? 'true' : undefined}
                  >
                    <span
                      className="restaurant-menu-editor-category-icon-box"
                      style={c.colour ? ({ '--cat-accent': c.colour } as CSSProperties) : undefined}
                    >
                      <CategoryIconSvg icon={c.icon} size={18} />
                    </span>
                    <span className="restaurant-menu-editor-category-name">{c.name}</span>
                    <span className="restaurant-menu-editor-category-count">
                      {restaurantItems.filter((p) => (p.category ?? '') === c.name).length}
                    </span>
                  </button>

                  <div className="restaurant-menu-editor-category-row-actions">
                    <button
                      type="button"
                      className="restaurant-menu-editor-category-action-btn"
                      onClick={() => beginEditCategory(c)}
                      aria-label={l10n.getString('restaurant-menu-editor-edit-category-aria', { name: c.name })}
                      data-testid={`restaurant-menu-editor-cat-edit-${c.id}`}
                    >
                      <EditGlyph />
                    </button>
                    <button
                      type="button"
                      className="restaurant-menu-editor-category-action-btn restaurant-menu-editor-category-action-btn--delete"
                      onClick={() => setDeleteCategoryTarget(c)}
                      aria-label={l10n.getString('restaurant-menu-editor-delete-category-aria', { name: c.name })}
                      data-testid={`restaurant-menu-editor-cat-del-${c.id}`}
                    >
                      <TrashGlyph />
                    </button>
                  </div>
                </li>
              ))}
            </ul>
          </aside>

          {/* ── Pane: Items View ── */}
          <section className="restaurant-menu-editor-items">
            {/* Toolbar */}
            <div className="restaurant-menu-editor-toolbar">
              <div className="restaurant-menu-editor-toolbar-top">
                <div className="restaurant-menu-editor-toolbar-heading">
                  <h2 className="restaurant-menu-editor-view-title">
                    {selectedCategoryName || l10n.getString('restaurant-menu-editor-all-categories')}
                  </h2>
                  <span className="restaurant-menu-editor-view-badge">
                    {processedItems.length}
                  </span>
                </div>

                <div className="restaurant-menu-editor-toolbar-actions">
                  {filteredItems.length > 0 && (
                    <div className="restaurant-menu-editor-bulk-group">
                      <button
                        type="button"
                        className="btn btn--secondary btn--sm restaurant-menu-editor-btn-bulk"
                        disabled={bulkUpdating}
                        onClick={() => handleBulkSetAvailability(true)}
                        data-testid="restaurant-menu-editor-bulk-avail"
                      >
                        <Localized id="restaurant-menu-editor-bulk-available">Make all available</Localized>
                      </button>
                      <button
                        type="button"
                        className="btn btn--secondary btn--sm restaurant-menu-editor-btn-bulk"
                        disabled={bulkUpdating}
                        onClick={() => handleBulkSetAvailability(false)}
                        data-testid="restaurant-menu-editor-bulk-hide"
                      >
                        <Localized id="restaurant-menu-editor-bulk-hide">86 All (Hide)</Localized>
                      </button>
                    </div>
                  )}

                  {!draft && (
                    <button
                      type="button"
                      className="btn btn--primary btn--sm"
                      onClick={beginCreate}
                      data-testid="restaurant-menu-editor-new-item"
                    >
                      <span aria-hidden="true">+</span>{' '}
                      <Localized id="restaurant-menu-editor-new-item">Add item</Localized>
                    </button>
                  )}
                </div>
              </div>

              {/* Search & Status Filters */}
              <div className="restaurant-menu-editor-filter-row">
                <div className="restaurant-menu-editor-search-box">
                  <SearchGlyph />
                  <input
                    type="text"
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    placeholder={l10n.getString('restaurant-menu-editor-search-placeholder')}
                    aria-label={l10n.getString('restaurant-menu-editor-search-placeholder')}
                    className="restaurant-menu-editor-search-input"
                    data-testid="restaurant-menu-editor-search-input"
                  />
                  {searchQuery && (
                    <button
                      type="button"
                      className="restaurant-menu-editor-search-clear"
                      onClick={() => setSearchQuery('')}
                      aria-label={l10n.getString('restaurant-menu-editor-clear-search')}
                    >
                      &times;
                    </button>
                  )}
                </div>

                <div className="restaurant-menu-editor-status-tabs" role="tablist">
                  <button
                    type="button"
                    role="tab"
                    aria-selected={statusFilter === 'all'}
                    className={`restaurant-menu-editor-status-tab${statusFilter === 'all' ? ' restaurant-menu-editor-status-tab--active' : ''}`}
                    onClick={() => setStatusFilter('all')}
                  >
                    <Localized id="restaurant-menu-editor-filter-all">All</Localized> ({totalInCategory})
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={statusFilter === 'available'}
                    className={`restaurant-menu-editor-status-tab${statusFilter === 'available' ? ' restaurant-menu-editor-status-tab--active' : ''}`}
                    onClick={() => setStatusFilter('available')}
                  >
                    <Localized id="restaurant-menu-editor-filter-available">Available</Localized> ({availableInCategory})
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={statusFilter === 'hidden'}
                    className={`restaurant-menu-editor-status-tab${statusFilter === 'hidden' ? ' restaurant-menu-editor-status-tab--active' : ''}`}
                    onClick={() => setStatusFilter('hidden')}
                  >
                    <Localized id="restaurant-menu-editor-filter-hidden">Hidden (86)</Localized> ({hiddenInCategory})
                  </button>
                </div>

                <div className="restaurant-menu-editor-sort-select-wrapper">
                  <label htmlFor="restaurant-menu-editor-sort" className="restaurant-menu-editor-sort-label">
                    <Localized id="restaurant-menu-editor-sort-label">Sort</Localized>
                  </label>
                  <select
                    id="restaurant-menu-editor-sort"
                    className="restaurant-menu-editor-sort-select"
                    value={sortOption}
                    onChange={(e) => setSortOption(e.target.value as MenuItemSortOption)}
                    data-testid="restaurant-menu-editor-sort-select"
                  >
                    <option value="default">{l10n.getString('restaurant-menu-editor-sort-default')}</option>
                    <option value="name-asc">{l10n.getString('restaurant-menu-editor-sort-name-asc')}</option>
                    <option value="name-desc">{l10n.getString('restaurant-menu-editor-sort-name-desc')}</option>
                    <option value="price-asc">{l10n.getString('restaurant-menu-editor-sort-price-asc')}</option>
                    <option value="price-desc">{l10n.getString('restaurant-menu-editor-sort-price-desc')}</option>
                  </select>
                </div>
              </div>
            </div>

            {loading ? (
              <p className="restaurant-menu-editor-empty">
                <Localized id="restaurant-menu-editor-loading">
                  <span>Loading menu…</span>
                </Localized>
              </p>
            ) : (
              <>
                {/* ── Item Draft Form ── */}
                {draft && (
                  <form
                    ref={formRef}
                    className="restaurant-menu-editor-form"
                    onSubmit={(e) => {
                      e.preventDefault();
                      handleSaveDraft();
                    }}
                    data-testid="restaurant-menu-editor-form"
                  >
                    <div className="restaurant-menu-editor-form-header">
                      <h3 className="restaurant-menu-editor-form-title">
                        {draft.sku
                          ? l10n.getString('restaurant-menu-editor-edit-item-aria', { name: draft.name })
                          : l10n.getString('restaurant-menu-editor-new-item')}
                      </h3>
                      {draft.sku && (
                        <Localized id="restaurant-menu-editor-sku-tag" vars={{ sku: draft.sku }}>
                          <span className="restaurant-menu-editor-sku-tag">
                            {'SKU: '}{draft.sku}
                          </span>
                        </Localized>
                      )}
                    </div>

                    <div className="restaurant-menu-editor-form-grid">
                      <label htmlFor="restaurant-menu-editor-name" className="restaurant-menu-editor-field">
                        <Localized id="restaurant-menu-editor-field-name">Name</Localized>
                        <input
                          id="restaurant-menu-editor-name"
                          type="text"
                          value={draft.name}
                          required
                          onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                          data-testid="restaurant-menu-editor-name"
                        />
                      </label>

                      <label htmlFor="restaurant-menu-editor-price" className="restaurant-menu-editor-field">
                        <span>
                          <Localized id="restaurant-menu-editor-field-price">Price</Localized> ({currency})
                        </span>
                        <input
                          id="restaurant-menu-editor-price"
                          type="text"
                          inputMode="decimal"
                          value={draft.priceInput !== undefined ? draft.priceInput : formatMinorForInput(draft.priceMinor, currency)}
                          placeholder="0"
                          onChange={(e) => {
                            const text = e.target.value;
                            const minor = parsePriceToMinor(text, currency);
                            setDraft({
                              ...draft,
                              priceInput: text,
                              priceMinor: minor ?? (text.trim() === '' ? 0 : draft.priceMinor),
                            });
                          }}
                          onBlur={() => {
                            const minor = parsePriceToMinor(draft.priceInput ?? '', currency);
                            const resolved = minor ?? 0;
                            setDraft({
                              ...draft,
                              priceInput: draft.priceInput?.trim() === '' ? '' : formatMinorForInput(resolved, currency),
                              priceMinor: resolved,
                            });
                          }}
                          data-testid="restaurant-menu-editor-price"
                        />
                      </label>
                    </div>

                    <label htmlFor="restaurant-menu-editor-draft-category" className="restaurant-menu-editor-field">
                      <Localized id="restaurant-menu-editor-field-category">Category</Localized>
                      <select
                        id="restaurant-menu-editor-draft-category"
                        value={draft.categoryName}
                        onChange={(e) => setDraft({ ...draft, categoryName: e.target.value })}
                        data-testid="restaurant-menu-editor-draft-category"
                      >
                        <option value="">{l10n.getString('restaurant-menu-editor-uncategorised')}</option>
                        {categories.map((c) => (
                          <option key={c.id} value={c.name}>
                            {c.name}
                          </option>
                        ))}
                      </select>
                    </label>

                    <label htmlFor="restaurant-menu-editor-notes" className="restaurant-menu-editor-field">
                      <Localized id="restaurant-menu-editor-field-notes">Description / Notes</Localized>
                      <textarea
                        id="restaurant-menu-editor-notes"
                        rows={2}
                        value={draft.notes}
                        placeholder={l10n.getString('restaurant-menu-editor-notes-placeholder')}
                        onChange={(e) => setDraft({ ...draft, notes: e.target.value })}
                        data-testid="restaurant-menu-editor-notes"
                      />
                    </label>

                    {/* Modifier Groups & Variations Builder */}
                    <div className="restaurant-menu-editor-modifiers-section">
                      <div className="restaurant-menu-editor-modifiers-head">
                        <h4 className="restaurant-menu-editor-modifiers-title">
                          <Localized id="restaurant-menu-editor-modifiers-title">
                            Modifier Groups & Variations
                          </Localized>
                        </h4>
                        <button
                          type="button"
                          className="btn btn--secondary btn--sm"
                          onClick={handleAddModifierGroup}
                          data-testid="restaurant-menu-editor-add-group-btn"
                        >
                          + <Localized id="restaurant-menu-editor-add-modifier-group">Add Modifier Group</Localized>
                        </button>
                      </div>

                      {draft.modifierGroups.length > 0 && (
                        <div className="restaurant-menu-editor-groups-list">
                          {draft.modifierGroups.map((group, gIdx) => (
                            <div
                              key={group.id}
                              className="restaurant-menu-editor-group-card"
                              data-testid={`modifier-group-${gIdx}`}
                            >
                              <div className="restaurant-menu-editor-group-header">
                                <input
                                  type="text"
                                  className="restaurant-menu-editor-group-name-input"
                                  value={group.name}
                                  placeholder={l10n.getString('restaurant-menu-editor-group-name-placeholder')}
                                  onChange={(e) =>
                                    handleUpdateModifierGroup(group.id, { name: e.target.value })
                                  }
                                  data-testid={`modifier-group-name-${gIdx}`}
                                />
                                <div className="restaurant-menu-editor-group-presets">
                                  <button
                                    type="button"
                                    className={`restaurant-menu-editor-preset-btn${group.minSelections === 0 && group.maxSelections > 1 ? ' restaurant-menu-editor-preset-btn--active' : ''}`}
                                    onClick={() =>
                                      handleUpdateModifierGroup(group.id, {
                                        minSelections: 0,
                                        maxSelections: Math.max(2, group.options.length || 2),
                                      })
                                    }
                                    data-testid={`modifier-preset-opt-multi-${gIdx}`}
                                  >
                                    <Localized id="restaurant-menu-editor-mode-optional-multi">
                                      <span>Optional (Multi)</span>
                                    </Localized>
                                  </button>
                                  <button
                                    type="button"
                                    className={`restaurant-menu-editor-preset-btn${group.minSelections === 0 && group.maxSelections === 1 ? ' restaurant-menu-editor-preset-btn--active' : ''}`}
                                    onClick={() =>
                                      handleUpdateModifierGroup(group.id, {
                                        minSelections: 0,
                                        maxSelections: 1,
                                      })
                                    }
                                    data-testid={`modifier-preset-opt-single-${gIdx}`}
                                  >
                                    <Localized id="restaurant-menu-editor-mode-optional-single">
                                      <span>Optional (1)</span>
                                    </Localized>
                                  </button>
                                  <button
                                    type="button"
                                    className={`restaurant-menu-editor-preset-btn${group.minSelections === 1 && group.maxSelections === 1 ? ' restaurant-menu-editor-preset-btn--active' : ''}`}
                                    onClick={() =>
                                      handleUpdateModifierGroup(group.id, {
                                        minSelections: 1,
                                        maxSelections: 1,
                                      })
                                    }
                                    data-testid={`modifier-preset-req-single-${gIdx}`}
                                  >
                                    <Localized id="restaurant-menu-editor-mode-required-single">
                                      <span>Required (1)</span>
                                    </Localized>
                                  </button>
                                </div>
                                <div className="restaurant-menu-editor-group-bounds">
                                  <label className="restaurant-menu-editor-bound-label">
                                    <Localized id="restaurant-menu-editor-modifier-min">Min choices</Localized>
                                    <input
                                      type="number"
                                      min="0"
                                      max="10"
                                      value={group.minSelections}
                                      onChange={(e) =>
                                        handleUpdateModifierGroup(group.id, {
                                          minSelections: Math.max(0, parseInt(e.target.value, 10) || 0),
                                        })
                                      }
                                      className="restaurant-menu-editor-bound-input"
                                    />
                                  </label>
                                  <label className="restaurant-menu-editor-bound-label">
                                    <Localized id="restaurant-menu-editor-modifier-max">Max choices</Localized>
                                    <input
                                      type="number"
                                      min="1"
                                      max="10"
                                      value={group.maxSelections}
                                      onChange={(e) =>
                                        handleUpdateModifierGroup(group.id, {
                                          maxSelections: Math.max(1, parseInt(e.target.value, 10) || 1),
                                        })
                                      }
                                      className="restaurant-menu-editor-bound-input"
                                    />
                                  </label>
                                </div>
                                <button
                                  type="button"
                                  className="restaurant-menu-editor-btn-icon-danger"
                                  onClick={() => handleRemoveModifierGroup(group.id)}
                                  aria-label={l10n.getString('restaurant-menu-editor-remove-modifier-group-aria')}
                                  data-testid={`modifier-group-remove-${gIdx}`}
                                >
                                  <TrashGlyph />
                                </button>
                              </div>

                              <div className="restaurant-menu-editor-group-mode-hint">
                                {group.minSelections === 0 && group.maxSelections > 1 ? (
                                  <span className="restaurant-menu-editor-hint-badge restaurant-menu-editor-hint-badge--optional">
                                    <Localized id="restaurant-menu-editor-hint-optional-multi" vars={{ max: group.maxSelections }}>
                                      <span>{`Optional — customer can select up to ${group.maxSelections} choices (e.g. less sugar, less ice)`}</span>
                                    </Localized>
                                  </span>
                                ) : group.minSelections === 0 && group.maxSelections === 1 ? (
                                  <span className="restaurant-menu-editor-hint-badge restaurant-menu-editor-hint-badge--optional">
                                    <Localized id="restaurant-menu-editor-hint-optional-single">
                                      <span>Optional — customer can select at most 1 choice</span>
                                    </Localized>
                                  </span>
                                ) : group.minSelections >= 1 && group.maxSelections === 1 ? (
                                  <span className="restaurant-menu-editor-hint-badge restaurant-menu-editor-hint-badge--required">
                                    <Localized id="restaurant-menu-editor-hint-required-single">
                                      <span>Required — customer must select 1 choice</span>
                                    </Localized>
                                  </span>
                                ) : (
                                  <span className="restaurant-menu-editor-hint-badge restaurant-menu-editor-hint-badge--required">
                                    <Localized id="restaurant-menu-editor-hint-required-multi" vars={{ min: group.minSelections, max: group.maxSelections }}>
                                      <span>{`Required — customer must select between ${group.minSelections} and ${group.maxSelections} choices`}</span>
                                    </Localized>
                                  </span>
                                )}
                              </div>

                              <div className="restaurant-menu-editor-options-list">
                                {group.options.map((opt, oIdx) => (
                                  <div key={opt.id} className="restaurant-menu-editor-option-row">
                                    <input
                                      type="text"
                                      className="restaurant-menu-editor-option-name-input"
                                      value={opt.name}
                                      placeholder={l10n.getString(
                                        'restaurant-menu-editor-option-name-placeholder',
                                      )}
                                      onChange={(e) =>
                                        handleUpdateModifierOption(group.id, opt.id, {
                                          name: e.target.value,
                                        })
                                      }
                                      data-testid={`modifier-option-name-${gIdx}-${oIdx}`}
                                    />
                                    <div className="restaurant-menu-editor-option-price-box">
                                      <span className="restaurant-menu-editor-option-currency">
                                        + {currency}
                                      </span>
                                      <input
                                        type="text"
                                        inputMode="decimal"
                                        className="restaurant-menu-editor-option-price-input"
                                        value={
                                          opt.priceInput !== undefined
                                            ? opt.priceInput
                                            : opt.priceMinor === 0
                                              ? ''
                                              : formatMinorForInput(opt.priceMinor, currency)
                                        }
                                        placeholder="0"
                                        onChange={(e) => {
                                          const text = e.target.value;
                                          const minor = parsePriceToMinor(text, currency);
                                          handleUpdateModifierOption(group.id, opt.id, {
                                            priceInput: text,
                                            priceMinor: minor ?? (text.trim() === '' ? 0 : opt.priceMinor),
                                          });
                                        }}
                                        onBlur={() => {
                                          const minor = parsePriceToMinor(opt.priceInput ?? '', currency);
                                          const resolved = minor ?? 0;
                                          handleUpdateModifierOption(group.id, opt.id, {
                                            priceInput:
                                              opt.priceInput?.trim() === ''
                                                ? ''
                                                : formatMinorForInput(resolved, currency),
                                            priceMinor: resolved,
                                          });
                                        }}
                                        data-testid={`modifier-option-price-${gIdx}-${oIdx}`}
                                      />
                                    </div>
                                    <button
                                      type="button"
                                      className="restaurant-menu-editor-btn-icon-subtle"
                                      onClick={() => handleRemoveModifierOption(group.id, opt.id)}
                                      aria-label={l10n.getString('restaurant-menu-editor-remove-option-aria')}
                                      data-testid={`modifier-option-remove-${gIdx}-${oIdx}`}
                                    >
                                      <TrashGlyph />
                                    </button>
                                  </div>
                                ))}

                                <button
                                  type="button"
                                  className="restaurant-menu-editor-btn-add-opt"
                                  onClick={() => handleAddModifierOption(group.id)}
                                  data-testid={`modifier-option-add-${gIdx}`}
                                >
                                  + <Localized id="restaurant-menu-editor-add-option">Add Option</Localized>
                                </button>
                              </div>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>

                    <label className="restaurant-menu-editor-checkbox">
                      <input
                        type="checkbox"
                        checked={draft.isActive}
                        onChange={(e) => setDraft({ ...draft, isActive: e.target.checked })}
                        data-testid="restaurant-menu-editor-active"
                      />
                      <Localized id="restaurant-menu-editor-field-active">Available to sell</Localized>
                    </label>

                    <div className="restaurant-menu-editor-form-actions">
                      <button
                        type="submit"
                        className="btn btn--primary btn--sm"
                        disabled={saving || !draft.name.trim()}
                        aria-busy={saving || undefined}
                      >
                        <Localized id="save">
                          <span>Save</span>
                        </Localized>
                      </button>
                      <button type="button" className="btn btn--secondary btn--sm" onClick={cancelDraft}>
                        <Localized id="cancel">
                          <span>Cancel</span>
                        </Localized>
                      </button>
                      {draft.sku && (
                        <button
                          type="button"
                          className="btn btn--secondary btn--sm"
                          onClick={() => {
                            const matched = items.find((it) => it.sku === draft.sku);
                            setRecipeModalTarget({ id: matched?.id, sku: draft.sku!, name: draft.name });
                          }}
                          data-testid="restaurant-menu-editor-manage-recipe-btn"
                        >
                          <RecipeGlyph />
                          <Localized id="recipe-editor-manage-recipe">
                            <span>Recipe (BOM)</span>
                          </Localized>
                        </button>
                      )}
                    </div>
                  </form>
                )}

                {/* ── Item Cards List ── */}
                {processedItems.length === 0 && loadFailed && !draft ? (
                  // The list is empty because the read failed, not because the
                  // category is empty. Say so, and never offer "New Item" here.
                  <div className="restaurant-menu-editor-empty-state">
                    <p className="restaurant-menu-editor-empty" role="alert">
                      <Localized id="restaurant-menu-editor-load-failed">
                        <span>Menu could not be loaded.</span>
                      </Localized>
                    </p>
                  </div>
                ) : processedItems.length === 0 && !draft ? (
                  <div className="restaurant-menu-editor-empty-state">
                    {searchQuery ? (
                      <>
                        <p className="restaurant-menu-editor-empty">
                          <Localized id="restaurant-menu-editor-no-match">
                            <span>No items match your search.</span>
                          </Localized>
                        </p>
                        <button
                          type="button"
                          className="btn btn--secondary btn--sm"
                          onClick={() => setSearchQuery('')}
                        >
                          <Localized id="restaurant-menu-editor-clear-search">
                            <span>Clear search</span>
                          </Localized>
                        </button>
                      </>
                    ) : (
                      <p className="restaurant-menu-editor-empty">
                        <Localized id="restaurant-menu-editor-empty">
                          <span>No items in this category yet.</span>
                        </Localized>
                      </p>
                    )}
                  </div>
                ) : (
                  <div className="restaurant-menu-editor-item-grid">
                    {processedItems.map((p) => {
                      const isActive = p.is_active !== false;
                      const modGroups = parseDraftModifierGroups(p.notes);
                      return (
                        <div
                          key={p.sku}
                          className={`restaurant-menu-editor-card${isActive ? '' : ' restaurant-menu-editor-card--hidden'}`}
                          data-testid={`menu-item-card-${p.sku}`}
                        >
                          {/* Card Main Body */}
                          <button
                            type="button"
                            className="restaurant-menu-editor-card-body"
                            onClick={() => beginEdit(p)}
                            aria-label={l10n.getString('restaurant-menu-editor-edit-item-aria', { name: p.name })}
                          >
                            <div className="restaurant-menu-editor-card-header">
                              <span className="restaurant-menu-editor-card-name">{p.name}</span>
                              <span className="restaurant-menu-editor-card-price">
                                {formatMoney({ minor_units: p.price.minor_units, currency: p.price.currency })}
                              </span>
                            </div>

                            <div className="restaurant-menu-editor-card-meta">
                              {p.category && (
                                <span className="restaurant-menu-editor-badge-cat">
                                  {p.category}
                                </span>
                              )}
                              {modGroups.length > 0 && (
                                <span className="restaurant-menu-editor-badge-modifiers">
                                  {l10n.getString('restaurant-menu-editor-modifiers-badge', {
                                    count: modGroups.length,
                                  })}
                                </span>
                              )}
                              <span className="restaurant-menu-editor-badge-sku">{p.sku}</span>
                            </div>

                            {parseDraftNotes(p.notes) && (
                              <div className="restaurant-menu-editor-card-notes">
                                <NoteGlyph />
                                <span>{parseDraftNotes(p.notes)}</span>
                              </div>
                            )}
                          </button>

                          {/* Card Action Footer */}
                          <div className="restaurant-menu-editor-card-footer">
                            {/* Quick Availability Toggle */}
                            <button
                              type="button"
                              className="restaurant-menu-editor-toggle-btn"
                              onClick={() => handleToggleItemAvailability(p)}
                              aria-label={l10n.getString('restaurant-menu-editor-toggle-availability-aria', { name: p.name })}
                            >
                              <span
                                className={`restaurant-menu-editor-status-dot${isActive ? ' restaurant-menu-editor-status-dot--active' : ' restaurant-menu-editor-status-dot--hidden'}`}
                              />
                              {isActive ? (
                                <Localized id="restaurant-menu-editor-status-available">Available</Localized>
                              ) : (
                                <Localized id="restaurant-menu-editor-status-hidden">Hidden (86)</Localized>
                              )}
                            </button>

                            <div className="restaurant-menu-editor-card-actions">
                              <button
                                type="button"
                                className="restaurant-menu-editor-card-btn"
                                onClick={() => setRecipeModalTarget({ id: p.id, sku: p.sku, name: p.name })}
                                aria-label={l10n.getString('recipe-editor-manage-recipe-aria', { name: p.name })}
                                data-testid={`restaurant-menu-editor-recipe-${p.sku}`}
                              >
                                <RecipeGlyph />
                              </button>
                              <button
                                type="button"
                                className="restaurant-menu-editor-card-btn restaurant-menu-editor-card-btn--duplicate"
                                onClick={() => handleDuplicateItem(p)}
                                aria-label={l10n.getString('restaurant-menu-editor-duplicate-item-aria', { name: p.name })}
                                data-testid={`restaurant-menu-editor-dup-${p.sku}`}
                              >
                                <CopyGlyph />
                              </button>
                              <button
                                type="button"
                                className="restaurant-menu-editor-card-btn"
                                onClick={() => beginEdit(p)}
                                aria-label={l10n.getString('restaurant-menu-editor-edit-item-aria', { name: p.name })}
                                data-testid={`restaurant-menu-editor-edit-${p.sku}`}
                              >
                                <EditGlyph />
                              </button>
                              <button
                                type="button"
                                className="restaurant-menu-editor-card-btn restaurant-menu-editor-card-btn--delete"
                                onClick={() => setDeleteItemTarget(p)}
                                aria-label={l10n.getString('restaurant-menu-editor-delete-item-aria', { name: p.name })}
                                data-testid={`restaurant-menu-editor-del-${p.sku}`}
                              >
                                <TrashGlyph />
                              </button>
                            </div>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </>
            )}
          </section>
        </div>
      </div>

      {/* ── Category Modal (Create / Edit) ────────────────────── */}
      {categoryModal && (
        <div
          ref={categoryModalRef}
          className="restaurant-menu-editor-modal-overlay"
          role="dialog"
          aria-modal="true"
          aria-labelledby="restaurant-menu-editor-cat-modal-title"
        >
          <div className="restaurant-menu-editor-modal-card">
            <h3 id="restaurant-menu-editor-cat-modal-title" className="restaurant-menu-editor-modal-title">
              {categoryModal.id ? (
                <Localized id="restaurant-menu-editor-edit-category">Edit Category</Localized>
              ) : (
                <Localized id="restaurant-menu-editor-create-category">New Category</Localized>
              )}
            </h3>

            <div className="restaurant-menu-editor-modal-body">
              <label htmlFor="restaurant-menu-editor-cat-name" className="restaurant-menu-editor-field">
                <Localized id="restaurant-menu-editor-field-name">Name</Localized>
                <input
                  id="restaurant-menu-editor-cat-name"
                  type="text"
                  value={categoryModal.name}
                  required
                  placeholder={l10n.getString('restaurant-menu-editor-new-category')}
                  onChange={(e) => setCategoryModal({ ...categoryModal, name: e.target.value })}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') handleSaveCategory();
                  }}
                  data-testid="restaurant-menu-editor-cat-input-name"
                />
              </label>

              {/* Icon Picker */}
              <div className="restaurant-menu-editor-picker-section">
                <span className="restaurant-menu-editor-picker-label">
                  <Localized id="categories-icon-picker-aria">Pick an icon</Localized>
                </span>
                <div
                  className="restaurant-menu-editor-icon-picker"
                  role="radiogroup"
                  aria-label={l10n.getString('categories-icon-picker-aria')}
                >
                  {CATEGORY_ICON_OPTIONS.map((opt) => (
                    <button
                      key={opt.id}
                      type="button"
                      role="radio"
                      ref={(el) => {
                        iconRadioRefs.current[opt.id] = el;
                      }}
                      tabIndex={categoryModal.icon === opt.id ? 0 : -1}
                      aria-checked={categoryModal.icon === opt.id}
                      aria-label={l10n.getString(categoryIconLabelId(opt.id))}
                      className={
                        categoryModal.icon === opt.id
                          ? 'restaurant-menu-editor-icon-btn restaurant-menu-editor-icon-btn--selected'
                          : 'restaurant-menu-editor-icon-btn'
                      }
                      style={
                        categoryModal.icon === opt.id ? { borderColor: categoryModal.colour } : undefined
                      }
                      onClick={() => setCategoryModal({ ...categoryModal, icon: opt.id })}
                      onKeyDown={(e) => {
                        const next = nextRadioValue(CATEGORY_ICON_IDS, categoryModal.icon, e.key);
                        if (next === null) return;
                        e.preventDefault();
                        setCategoryModal({ ...categoryModal, icon: next });
                        iconRadioRefs.current[next]?.focus();
                      }}
                      data-testid={`restaurant-menu-editor-icon-${opt.id}`}
                    >
                      <CategoryIconSvg icon={opt.id} size={20} />
                    </button>
                  ))}
                </div>
              </div>

              {/* Colour Palette Swatches */}
              <div className="restaurant-menu-editor-picker-section">
                <span className="restaurant-menu-editor-picker-label">
                  <Localized id="categories-colour-picker-aria">Pick a colour</Localized>
                </span>
                <div className="restaurant-menu-editor-color-picker">
                  {CATEGORY_COLOURS.map((col) => (
                    <button
                      key={col}
                      type="button"
                      className={`restaurant-menu-editor-color-swatch${categoryModal.colour === col ? ' restaurant-menu-editor-color-swatch--selected' : ''}`}
                      style={{ backgroundColor: col }}
                      aria-label={col}
                      onClick={() => setCategoryModal({ ...categoryModal, colour: col })}
                      data-testid={`restaurant-menu-editor-color-${col}`}
                    />
                  ))}
                </div>
              </div>
            </div>

            <div className="restaurant-menu-editor-modal-actions">
              <button
                type="button"
                className="btn btn--primary btn--sm"
                disabled={categorySaving || !categoryModal.name.trim()}
                onClick={handleSaveCategory}
                data-testid="restaurant-menu-editor-cat-save"
              >
                <Localized id="save">Save</Localized>
              </button>
              <button
                type="button"
                className="btn btn--secondary btn--sm"
                onClick={() => setCategoryModal(null)}
              >
                <Localized id="cancel">Cancel</Localized>
              </button>
            </div>
          </div>
        </div>
      )}

      {/* ── Unsaved Changes Confirmation Dialog ─────────────── */}
      <UnsavedChangesDialog
        open={showUnsavedDialog}
        onCancel={() => setShowUnsavedDialog(false)}
        onDiscard={() => {
          setShowUnsavedDialog(false);
          setDraft(null);
          setDirty(false);
          onBack?.();
        }}
        onSave={async () => {
          await handleSaveDraft();
          setShowUnsavedDialog(false);
          onBack?.();
        }}
        saving={saving}
      />

      {/* ── Delete Item Confirmation Dialog ───────────────────── */}
      <ConfirmDialog
        open={Boolean(deleteItemTarget)}
        title={requiredLocalized(l10n, 'restaurant-menu-editor-delete-item-title')}
        confirmLabel={requiredLocalized(l10n, 'delete')}
        message={
          deleteItemTarget
            ? requiredLocalized(l10n, 'restaurant-menu-editor-delete-item-confirm', { name: deleteItemTarget.name })
            : ''
        }
        variant="danger"
        onCancel={() => setDeleteItemTarget(null)}
        onConfirm={() => {
          if (deleteItemTarget) {
            const sku = deleteItemTarget.sku;
            setDeleteItemTarget(null);
            void handleDeleteItem(sku);
          }
        }}
      />

      {/* ── Delete Category Confirmation Dialog ───────────────── */}
      <ConfirmDialog
        open={Boolean(deleteCategoryTarget)}
        title={requiredLocalized(l10n, 'restaurant-menu-editor-delete-category-title')}
        confirmLabel={requiredLocalized(l10n, 'delete')}
        message={
          deleteCategoryTarget
            ? requiredLocalized(l10n, 'restaurant-menu-editor-delete-category-confirm', { name: deleteCategoryTarget.name })
            : ''
        }
        variant="danger"
        onCancel={() => setDeleteCategoryTarget(null)}
        onConfirm={() => {
          if (deleteCategoryTarget) {
            const cat = deleteCategoryTarget;
            setDeleteCategoryTarget(null);
            void handleDeleteCategory(cat);
          }
        }}
      />

      {/* ── Recipe (BOM) Editor Modal ─────────────────────────── */}
      {recipeModalTarget && (
        <RecipeEditorModal
          open={Boolean(recipeModalTarget)}
          onClose={() => setRecipeModalTarget(null)}
          productId={recipeModalTarget.id}
          productSku={recipeModalTarget.sku}
          productName={recipeModalTarget.name}
          sessionToken={sessionToken}
          currency={currency}
          onSaved={reloadData}
        />
      )}
    </div>
  );
}