/**
 * @file modifierGroupBounds.test.ts
 * @description A modifier group carries three numbers that must agree: the minimum a
 * customer must pick, the maximum they may pick, and how many options exist. The menu
 * editor let all three drift independently, and `ItemModifierModal` decides whether the
 * dish can be ordered with `count >= min && count <= max` — so `min > max`, or `min`
 * above the available option count, describes a group NO selection can satisfy and the
 * dish becomes unorderable with a permanently disabled Add button.
 */
import { describe, it, expect } from 'vitest';
import {
  clampModifierBounds,
  modifierGroupUnsatisfiable,
} from '@/utils/modifierBounds';

describe('clampModifierBounds', () => {
  it('leaves a satisfiable pair alone', () => {
    expect(clampModifierBounds({ minSelections: 1, maxSelections: 3, optionCount: 4 })).toEqual({
      minSelections: 1,
      maxSelections: 3,
    });
  });

  it('lowers a minimum that exceeds the maximum', () => {
    // The measured shape: 'Required (1)' preset (max 1) then the operator types 3.
    expect(clampModifierBounds({ minSelections: 3, maxSelections: 1, optionCount: 5 })).toEqual({
      minSelections: 1,
      maxSelections: 1,
    });
  });

  it('lowers a minimum that exceeds the options on offer', () => {
    // Immaterial whether max allowed it: with two options a party can never pick three.
    expect(clampModifierBounds({ minSelections: 3, maxSelections: 5, optionCount: 2 })).toEqual({
      minSelections: 2,
      maxSelections: 2,
    });
  });

  it('lowers a maximum that exceeds the options on offer', () => {
    expect(clampModifierBounds({ minSelections: 0, maxSelections: 4, optionCount: 2 })).toEqual({
      minSelections: 0,
      maxSelections: 2,
    });
  });

  it('keeps a zero-option group selectable-at-zero rather than inventing a bound', () => {
    expect(clampModifierBounds({ minSelections: 0, maxSelections: 1, optionCount: 0 })).toEqual({
      minSelections: 0,
      maxSelections: 1,
    });
    expect(clampModifierBounds({ minSelections: 2, maxSelections: 1, optionCount: 0 })).toEqual({
      minSelections: 0,
      maxSelections: 1,
    });
  });

  it('repairs non-finite and negative input instead of propagating it', () => {
    expect(clampModifierBounds({ minSelections: -4, maxSelections: Number.NaN, optionCount: 3 })).toEqual({
      minSelections: 0,
      maxSelections: 1,
    });
  });
});

describe('modifierGroupUnsatisfiable', () => {
  it('flags a minimum above the maximum', () => {
    expect(modifierGroupUnsatisfiable({ minSelections: 2, maxSelections: 1, optionCount: 5 })).toBe(true);
  });

  it('flags a minimum above the available options', () => {
    expect(modifierGroupUnsatisfiable({ minSelections: 2, maxSelections: 2, optionCount: 1 })).toBe(true);
  });

  it('passes a satisfiable group, including an optional one', () => {
    expect(modifierGroupUnsatisfiable({ minSelections: 1, maxSelections: 2, optionCount: 2 })).toBe(false);
    expect(modifierGroupUnsatisfiable({ minSelections: 0, maxSelections: 1, optionCount: 0 })).toBe(false);
  });
});
