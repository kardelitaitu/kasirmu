import { describe, expect, it, vi } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import settingsFtl from '@/locales/settings.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

//! The Settings top bar had no suite of its own. It was extracted from
//! SettingsPage.tsx verbatim (see its header) and the page's suite only ever
//! asserted the search INPUT; the three behaviours the extraction moved IN were
//! never fired: the right-click menu on the search field, the back button's
//! navigation, and the clear button. All three are wiring with a failure mode
//! that is invisible to a rendering assertion:
//!   - the search field relies on the custom menu for copy/paste, because the
//!     page root suppresses the native one for the whole subtree;
//!   - the back button is the only route to the workspace picker from Settings;
//!   - the clear button is the only reset for a filter that hides nav items.

const { goToWorkspacePicker } = vi.hoisted(() => ({ goToWorkspacePicker: vi.fn() }));
vi.mock('@/hooks/useWorkspaceNav', () => ({ useWorkspaceNav: () => ({ goToWorkspacePicker }) }));

import { SettingsTopbar } from '@/features/settings/components/SettingsTopbar';

function renderTopbar(overrides: Record<string, unknown> = {}) {
  const props = {
    activeSection: 'general',
    searchQuery: '',
    onSearchChange: vi.fn(),
    isDirty: false,
    saving: false,
    saved: false,
    onRevert: vi.fn(),
    onSave: vi.fn(),
    ...overrides,
  };
  renderWithFluentSync(<SettingsTopbar {...props} />, settingsFtl, sharedFtl);
  return props;
}

describe('SettingsTopbar — the extracted behaviours', () => {
  it('opens the custom copy/paste menu on right-click, suppressing the native one', () => {
    renderTopbar();

    const input = document.getElementById('settings-search-input')!;
    // fireEvent returns false when the handler called preventDefault, which is
    // the half that matters: the page root suppresses the native menu, so an
    // unprevented contextmenu here would leave the field with NO menu at all.
    const notPrevented = fireEvent.contextMenu(input);
    expect(notPrevented).toBe(false);
    expect(screen.getByRole('menu')).toBeInTheDocument();
  });

  it('sends the back button to the workspace picker', () => {
    renderTopbar();
    fireEvent.click(screen.getByRole('button', { name: 'Go back' }));
    expect(goToWorkspacePicker).toHaveBeenCalledTimes(1);
  });

  it('clears the search from the clear button, and only shows it while filtering', () => {
    const props = renderTopbar({ searchQuery: 'loyal' });

    const clear = screen.getByRole('button', { name: 'Clear search' });
    fireEvent.click(clear);
    expect(props.onSearchChange).toHaveBeenCalledWith('');
  });

  it('renders no clear button on an empty query', () => {
    renderTopbar({ searchQuery: '' });
    expect(screen.queryByRole('button', { name: 'Clear search' })).toBeNull();
  });
});
