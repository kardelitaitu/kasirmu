/**
 * @vitest-environment node
 *
 * Course inference and serialized modifier parsing (types/domain.ts).
 *
 * Both helpers were measured with NO test of their own: a grep for
 * inferCourseForProduct across ui/src finds only PosScreen and the module, and
 * the object-form branch of getProductModifierGroups had never executed.
 * Course inference decides which kitchen station a new product fires to, so the
 * ORDER of the keyword ladders is the contract worth pinning.
 */
import { describe, expect, it } from 'vitest';
import {
  getProductModifierGroups,
  inferCourseForProduct,
  resolveCourseFromCategory,
  type Product,
} from '@/types/domain';

function product(over: Record<string, unknown>): Product {
  return { id: 'p1', sku: 'SKU-1', name: 'Item', category: '', ...over } as unknown as Product;
}

const group = {
  id: 'g1',
  name: 'Spice level',
  required: false,
  maxSelections: 1,
  modifiers: [
    { id: 'm1', name: 'Mild', priceDeltaMinor: 0 },
    { id: 'm2', name: 'Hot', priceDeltaMinor: 0 },
  ],
};

describe('resolveCourseFromCategory', () => {
  it('maps the catalog vocabulary, including the Indonesian words', () => {
    expect(resolveCourseFromCategory('Appetizer')).toBe('appetizer');
    expect(resolveCourseFromCategory('Pembuka')).toBe('appetizer');
    expect(resolveCourseFromCategory('main course')).toBe('main');
    expect(resolveCourseFromCategory('Makanan Utama')).toBe('main');
    expect(resolveCourseFromCategory('Side dish')).toBe('side');
    expect(resolveCourseFromCategory('Pelengkap')).toBe('side');
    expect(resolveCourseFromCategory('Dessert')).toBe('dessert');
    expect(resolveCourseFromCategory('Pencuci Mulut')).toBe('dessert');
    expect(resolveCourseFromCategory('Minuman')).toBe('beverage');
  });

  it('returns null for an unknown or absent category', () => {
    expect(resolveCourseFromCategory('')).toBeNull();
    expect(resolveCourseFromCategory(null)).toBeNull();
    expect(resolveCourseFromCategory(undefined)).toBeNull();
    expect(resolveCourseFromCategory('Merchandise')).toBeNull();
  });
});

describe('inferCourseForProduct', () => {
  it('lets the CATEGORY win over a contradicting name', () => {
    // A drink filed under a drink category fires to the bar even when its name
    // carries a food keyword — the category is the merchant's explicit answer.
    expect(inferCourseForProduct({ category: 'Minuman', name: 'Nasi Goreng Spesial' })).toBe('beverage');
  });

  it('infers each course from the name when the category is silent', () => {
    expect(inferCourseForProduct({ category: '', name: 'Kopi Susu' })).toBe('beverage');
    expect(inferCourseForProduct({ category: '', name: 'Jus Alpukat' })).toBe('beverage');
    expect(inferCourseForProduct({ category: '', name: 'Nasi Goreng' })).toBe('main');
    expect(inferCourseForProduct({ category: '', name: 'Ayam Bakar' })).toBe('main');
    expect(inferCourseForProduct({ category: '', name: 'Caesar Salad' })).toBe('appetizer');
    // 'roti tawar', not 'roti bakar': the main ladder owns 'bakar' and runs first.
    expect(inferCourseForProduct({ category: '', name: 'Roti Tawar' })).toBe('appetizer');
    expect(inferCourseForProduct({ category: '', name: 'Ice Cream' })).toBe('dessert');
    expect(inferCourseForProduct({ category: '', name: 'Pancake' })).toBe('dessert');
    expect(inferCourseForProduct({ category: '', name: 'Kentang' })).toBe('side');
    expect(inferCourseForProduct({ category: '', name: 'Kerupuk' })).toBe('side');
  });

  it('resolves the ladder ORDER, not the best match', () => {
    // 'kentang goreng' carries a side keyword AND a main keyword. The main
    // ladder runs first, so the product fires to the kitchen. Pinning this stops
    // a future reorder from silently moving fries to the side station.
    expect(inferCourseForProduct({ category: '', name: 'Kentang Goreng' })).toBe('main');
  });

  it('lower-cases the name and falls back to null when nothing matches', () => {
    expect(inferCourseForProduct({ category: '', name: 'KOPI TUBRUK' })).toBe('beverage');
    expect(inferCourseForProduct({ category: '', name: 'Gift Card' })).toBeNull();
    expect(inferCourseForProduct({ category: '', name: '' })).toBeNull();
  });
});

describe('getProductModifierGroups', () => {
  it('prefers the structured field over the serialized notes', () => {
    const p = product({ modifierGroups: [group], notes: JSON.stringify({ modifierGroups: [] }) });
    expect(getProductModifierGroups(p)).toHaveLength(1);
    expect(getProductModifierGroups(p)[0]!.id).toBe('g1');
  });

  it('reads the ARRAY form out of notes', () => {
    const p = product({ notes: JSON.stringify([group]) });
    expect(getProductModifierGroups(p)[0]!.modifiers).toHaveLength(2);
  });

  it('reads the OBJECT form out of notes, under either key', () => {
    const wrapped = product({ notes: JSON.stringify({ modifierGroups: [group] }) });
    expect(getProductModifierGroups(wrapped)[0]!.name).toBe('Spice level');

    // Older rows serialized the bare list under 'modifiers'.
    const bare = product({ notes: JSON.stringify({ modifiers: [group] }) });
    expect(getProductModifierGroups(bare)[0]!.name).toBe('Spice level');
  });

  it('rejects a groups list whose entries carry no modifiers', () => {
    const p = product({ notes: JSON.stringify({ modifierGroups: [{ id: 'g9', name: 'Empty' }] }) });
    expect(getProductModifierGroups(p)).toEqual([]);
  });

  it('degrades to an empty list on malformed or non-list notes', () => {
    expect(getProductModifierGroups(product({ notes: '{"modifierGroups": [' }))).toEqual([]);
    expect(getProductModifierGroups(product({ notes: '{"modifierGroups": 5}' }))).toEqual([]);
    expect(getProductModifierGroups(product({ notes: '"just a string"' }))).toEqual([]);
    expect(getProductModifierGroups(product({ notes: 'plain text' }))).toEqual([]);
    expect(getProductModifierGroups(product({ notes: '   ' }))).toEqual([]);
    expect(getProductModifierGroups(product({ notes: null }))).toEqual([]);
  });

  it('falls through to the notes when the structured field is an empty list', () => {
    const p = product({ modifierGroups: [], notes: JSON.stringify([group]) });
    expect(getProductModifierGroups(p)).toHaveLength(1);
  });
});
