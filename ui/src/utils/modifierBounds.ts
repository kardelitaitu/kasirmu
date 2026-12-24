/**
 * @file modifierBounds.ts
 * @description Keep a modifier group's three numbers satisfiable.
 *
 * A modifier group carries a minimum a guest must pick, a maximum they may pick, and a
 * pool of options. The POS decides whether a dish may be added with
 * `count >= minSelections && count <= maxSelections` (ItemModifierModal.isGroupValid),
 * so a group where the minimum exceeds the maximum — or the number of options —
 * describes a selection NO click can produce: the Add button stays disabled and the dish
 * cannot be ordered at all.
 *
 * The menu editor is where those numbers are typed and where options are removed, so it
 * normalises through `clampModifierBounds` on every mutation. `modifierGroupUnsatisfiable`
 * exists for the other direction: a record written by an older build can already be
 * impossible, and the cashier-facing modal uses it to name the reason instead of showing
 * a dead control.
 */

export interface ModifierBounds {
  minSelections: number;
  maxSelections: number;
}

export interface ModifierBoundsInput extends ModifierBounds {
  optionCount: number;
}

/** Truncate to a whole number, mapping anything unreadable to `fallback`. */
function whole(value: number, fallback: number): number {
  return Number.isFinite(value) ? Math.trunc(value) : fallback;
}

/**
 * Return the nearest satisfiable pair of bounds.
 *
 * Rules, in order: a maximum is at least 1; a maximum never exceeds the options on
 * offer (a zero-option group keeps the typed maximum, which only its minimum can
 * contradict); a minimum is at least 0 and never exceeds the maximum. A negative or
 * non-finite input is repaired rather than propagated into the saved menu text.
 */
export function clampModifierBounds(input: ModifierBoundsInput): ModifierBounds {
  const optionCount = Math.max(0, whole(input.optionCount, 0));
  const rawMax = Math.max(1, whole(input.maxSelections, 1));
  const maxSelections = optionCount > 0 ? Math.min(rawMax, optionCount) : rawMax;
  const rawMin = Math.max(0, whole(input.minSelections, 0));
  // With no options on offer the only satisfiable minimum is zero: a "choose 2" group
  // over an empty pool is exactly the unorderable dish this module exists to prevent.
  const minSelections = optionCount > 0 ? Math.min(rawMin, maxSelections) : 0;
  return { minSelections, maxSelections };
}

/**
 * True when no selection can satisfy the group: the computed range `[min, max]` holds
 * no count the option pool can reach. Used by the POS to explain a group saved by an
 * older build; the editor prevents creating one.
 */
export function modifierGroupUnsatisfiable(input: ModifierBoundsInput): boolean {
  const optionCount = Math.max(0, whole(input.optionCount, 0));
  const min = whole(input.minSelections, 0);
  const max = whole(input.maxSelections, 0);
  if (min > max) return true;
  return min > optionCount;
}
