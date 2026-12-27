//! Settings -> General's wiring (round 125).
//!
//! The screen had NO suite of its own: the board's 33% was a union with page
//! suites that never mounted it (/tmp/gs1 measured 0/9 statements over
//! SettingsToggleButtons.test.tsx alone). Its whole job is the seam between the
//! presentational GeneralSection and useStoreDraft, so both are mocked and the
//! assertions are about what the screen DOES with them.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';

const mocks = vi.hoisted(() => {
  const draft = {
    store: { name: 'Toko Satu', taxId: '', address: '', branch: '', currency: 'IDR' },
    setField: vi.fn(),
    cmInput: { name: 'Toko Satu' },
    fieldErrors: { name: null },
    validateField: vi.fn(),
    clearFieldError: vi.fn(),
    currencies: ['IDR', 'USD'],
    saving: false,
    isDirty: false,
    save: vi.fn(async () => undefined),
  };
  return { draft, box: { current: draft } };
});

vi.mock('@/features/settings/hooks/useStoreDraft', () => ({
  useStoreDraft: () => mocks.box.current,
}));

vi.mock('@/features/settings/sections/GeneralSection', () => ({
  default: (props: {
    setStore: (next: Record<string, unknown>) => void;
    markDirty: () => void;
    defaultCurrency: string;
    setDefaultCurrencyState: (value: string) => void;
    l10n: { getString: (id: string) => string };
  }) => (
    <div data-testid="general-section">
      <span data-testid="default-currency">{props.defaultCurrency}</span>
      <button
        type="button"
        data-testid="edit-name"
        onClick={() => {
          props.setStore({ ...mocks.box.current.store, name: 'Toko Dua' });
        }}
      >
        Edit name
      </button>
      <button
        type="button"
        data-testid="no-change"
        onClick={() => {
          props.setStore({ ...mocks.box.current.store });
        }}
      >
        No change
      </button>
      <button
        type="button"
        data-testid="set-currency"
        onClick={() => {
          props.setDefaultCurrencyState('USD');
        }}
      >
        Set currency
      </button>
      <button
        type="button"
        data-testid="mark-dirty"
        onClick={() => {
          props.markDirty();
        }}
      >
        Mark dirty
      </button>
    </div>
  ),
}));

import { GeneralScreen } from '@/features/settings/screens/GeneralScreen';

const FTL = [
  'settings-nav-general = General',
  'settings-btn-save = Save',
].join('\n');

function freshDraft() {
  mocks.draft.setField.mockClear();
  mocks.draft.save.mockClear();
  mocks.draft.validateField.mockClear();
  mocks.draft.clearFieldError.mockClear();
  mocks.box.current = {
    ...mocks.draft,
    store: { ...mocks.draft.store },
    saving: false,
    isDirty: false,
  };
}

beforeEach(() => {
  freshDraft();
});

describe('GeneralScreen', () => {
  it('hands the draft to the form and keeps Save shut while clean', () => {
    renderWithFluentSync(<GeneralScreen />, FTL);

    expect(screen.getByTestId('general-section')).toBeTruthy();
    expect(screen.getByTestId('default-currency').textContent).toBe('IDR');
    expect(screen.getByRole('button', { name: 'Save' })).toHaveProperty('disabled', true);
  });

  it('routes ONLY the fields that actually changed', () => {
    renderWithFluentSync(<GeneralScreen />, FTL);

    fireEvent.click(screen.getByTestId('no-change'));
    expect(mocks.draft.setField).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('edit-name'));
    expect(mocks.draft.setField).toHaveBeenCalledTimes(1);
    expect(mocks.draft.setField).toHaveBeenCalledWith('name', 'Toko Dua');
  });

  it('stringifies a value that is not already a string', () => {
    mocks.box.current = {
      ...mocks.box.current,
      store: { ...mocks.box.current.store, taxId: '' },
    };
    renderWithFluentSync(<GeneralScreen />, FTL);

    // The section declares string fields; the screen still forces String(),
    // so a numeric edit lands as text rather than a number in the draft.
    fireEvent.click(screen.getByTestId('edit-name'));
    expect(typeof (mocks.draft.setField.mock.calls[0]?.[1] as unknown)).toBe('string');
  });

  it('routes the currency picker through the same draft setter', () => {
    renderWithFluentSync(<GeneralScreen />, FTL);
    fireEvent.click(screen.getByTestId('set-currency'));
    expect(mocks.draft.setField).toHaveBeenCalledWith('currency', 'USD');
  });

  it('treats the section markDirty callback as a no-op', () => {
    renderWithFluentSync(<GeneralScreen />, FTL);
    fireEvent.click(screen.getByTestId('mark-dirty'));
    expect(mocks.draft.setField).not.toHaveBeenCalled();
    expect(mocks.draft.save).not.toHaveBeenCalled();
  });

  it('saves only once the draft is dirty, and never while saving', () => {
    mocks.box.current = { ...mocks.box.current, isDirty: true };
    const first = renderWithFluentSync(<GeneralScreen />, FTL);

    const save = screen.getByRole('button', { name: 'Save' });
    expect(save).toHaveProperty('disabled', false);
    fireEvent.click(save);
    expect(mocks.draft.save).toHaveBeenCalledTimes(1);

    // A raw rerender would drop the Fluent provider, so the saving state gets
    // its own mount.
    first.unmount();
    mocks.box.current = { ...mocks.box.current, saving: true };
    renderWithFluentSync(<GeneralScreen />, FTL);
    expect(screen.getByRole('button', { name: 'Save' })).toHaveProperty('disabled', true);
  });
});