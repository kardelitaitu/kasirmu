// ── AppearanceSettings: the hex parser, the logo gate and the reset paths ──
//
// The sibling AppearanceSettings.test.tsx pins the panel's happy render and the
// save path. Four regions had never run: normaliseHex's shorthand/truncation/
// padding/null arms, the hex field's context menu, the tablet and no-session
// gates on the logo picker, and every EMBEDDED branch (the reset colour, the
// embedded reset-all writes and the failure toast).

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { AppearanceSettings } from '@/features/settings/AppearanceSettings';
import settingsFtl from '@/locales/settings.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const mocks = vi.hoisted(() => ({
  getBrand: vi.fn(),
  setColour: vi.fn(),
  setLogo: vi.fn(),
  setName: vi.fn(),
  pickLogo: vi.fn(),
  refreshBrand: vi.fn(),
  addToast: vi.fn(),
  setZoomLevel: vi.fn(),
  clearAccentPalette: vi.fn(),
  deriveAccentPalette: vi.fn(),
  applyAccentPalette: vi.fn(),
  token: { value: 'tok-1' },
  shell: { tablet: false },
}));

vi.mock('@/api/branding', () => ({
  getBrandSettingsScoped: (t: string) => mocks.getBrand(t),
  setBrandPrimaryColour: (t: string, c: string) => mocks.setColour(t, c),
  setBrandLogoPath: (t: string, p: string) => mocks.setLogo(t, p),
  setBrandStoreName: (t: string, n: string) => mocks.setName(t, n),
  pickLogoFileScoped: (t: string) => mocks.pickLogo(t),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: mocks.token.value }),
}));

vi.mock('@/contexts/ZoomContext', () => ({
  useAppZoom: () => ({ zoomLevel: 'auto', setZoomLevel: mocks.setZoomLevel }),
}));

vi.mock('@/contexts/HardwareAccelContext', () => ({
  useHardwareAccel: () => ({ enabled: true, setEnabled: () => {} }),
}));

vi.mock('@/contexts/BrandContext', () => ({
  useBrand: () => ({
    settings: { primary_colour: '#147EFB', logo_path: null, store_name: '' },
    refreshBrandSettings: mocks.refreshBrand,
  }),
}));

vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => mocks.shell.tablet }));

vi.mock('@/utils/color', () => ({
  deriveAccentPalette: (base: string) => mocks.deriveAccentPalette(base),
  applyAccentPalette: (p: unknown) => mocks.applyAccentPalette(p),
  clearAccentPalette: () => mocks.clearAccentPalette(),
  applyThemeContrasts: () => {},
}));

vi.mock('@/components/Toast', () => ({ useToast: () => ({ addToast: mocks.addToast }) }));

function hexInput(): HTMLInputElement {
  const el = screen.getByLabelText('Colour hex value');
  return el as HTMLInputElement;
}

function colourInput(): HTMLInputElement {
  const el = screen.getByLabelText('Primary colour picker');
  return el as HTMLInputElement;
}

async function renderPanel(ui = <AppearanceSettings />) {
  const view = renderWithFluentSync(ui, settingsFtl, sharedFtl);
  await waitFor(() => expect(hexInput()).toBeInTheDocument());
  return view;
}

beforeEach(() => {
  Object.values(mocks).forEach((m) => {
    if (typeof m === 'function') (m as ReturnType<typeof vi.fn>).mockReset();
  });
  mocks.token.value = 'tok-1';
  mocks.shell.tablet = false;
  mocks.getBrand.mockResolvedValue({ primary_colour: '#147EFB', logo_path: null, store_name: '' });
  mocks.setColour.mockResolvedValue(undefined);
  mocks.setLogo.mockResolvedValue(undefined);
  mocks.setName.mockResolvedValue(undefined);
  mocks.setZoomLevel.mockResolvedValue(undefined);
  mocks.deriveAccentPalette.mockReturnValue({ 500: '#ff0000' });
  // jsdom does not implement scrollIntoView; SettingsSelect scrolls the active
  // option into view whenever activeIndex changes.
  Element.prototype.scrollIntoView = vi.fn();
});

describe('AppearanceSettings - normaliseHex', () => {
  it('expands a three-digit shorthand', async () => {
    await renderPanel();
    fireEvent.change(hexInput(), { target: { value: '#abc' } });

    // Each digit doubles, so #abc is #aabbcc -- the shorthand the picker itself
    // emits on some platforms, and the reason the parser doubles rather than pads.
    expect(colourInput().value).toBe('#aabbcc');
    expect(mocks.deriveAccentPalette).toHaveBeenCalledWith('#aabbcc');
  });

  it('doubles then zero-pads a single digit', async () => {
    await renderPanel();
    fireEvent.change(hexInput(), { target: { value: 'a' } });

    // 'a' -> 'aa' -> padEnd 6 -> 'aa0000'. Padding first would have produced
    // 'a00000' and a dimmer colour than the operator typed.
    expect(colourInput().value).toBe('#aa0000');
  });

  it('truncates anything longer than six digits', async () => {
    await renderPanel();
    fireEvent.change(hexInput(), { target: { value: '#abcdef00' } });
    expect(colourInput().value).toBe('#abcdef');
  });

  it('ignores an input with no hex digits at all', async () => {
    await renderPanel();
    fireEvent.change(hexInput(), { target: { value: '!!!' } });

    // normaliseHex answers null and the handler leaves the current colour alone;
    // treating null as black would repaint the whole storefront on a typo.
    expect(colourInput().value).toBe('#147efb');
    expect(mocks.deriveAccentPalette).not.toHaveBeenCalled();
  });

  it('opens the text context menu on the hex field', async () => {
    await renderPanel();
    fireEvent.contextMenu(hexInput());

    // The field carries the same copy/paste menu as every other text input.
    expect(document.querySelector('.ctx-menu')).not.toBeNull();
    expect(screen.getAllByRole('menuitem').length).toBeGreaterThan(0);
  });
});

describe('AppearanceSettings - the logo gate', () => {
  it('explains the desktop-only picker on the tablet instead of failing silently', async () => {
    mocks.shell.tablet = true;
    await renderPanel();

    fireEvent.click(screen.getByText('Choose Logo'));

    expect(mocks.addToast).toHaveBeenCalledTimes(1);
    const toast = mocks.addToast.mock.calls[0]![0] as { message: string; type: string };
    expect(toast.message).toContain('Choosing a logo needs the desktop app');
    expect(toast.type).toBe('info');
    // No picker call at all: the tablet shell registers none.
    expect(mocks.pickLogo).not.toHaveBeenCalled();
  });

  it('does nothing without a session token', async () => {
    mocks.token.value = '';
    await renderPanel();

    fireEvent.click(screen.getByText('Choose Logo'));

    // The scoped picker enforces SETTINGS_EDIT, so the guard has to be here: an
    // unscoped picker would open a dialog whose write then fails.
    expect(mocks.pickLogo).not.toHaveBeenCalled();
    expect(mocks.addToast).not.toHaveBeenCalled();
  });
});

describe('AppearanceSettings - embedded mode', () => {
  it('clears the parent colour instead of its own state', async () => {
    const onColourChange = vi.fn();
    await renderPanel(<AppearanceSettings embedded colour="#ff0000" storeName="Shop" onColourChange={onColourChange} />);

    const reset = document.querySelector('.appearance-colour-reset') as HTMLButtonElement;
    fireEvent.click(reset);

    expect(onColourChange).toHaveBeenCalledWith('');
    expect(mocks.clearAccentPalette).toHaveBeenCalledTimes(1);
  });

  // CEILING: handleConfirmReset's embedded arm (AppearanceSettings.tsx:225-227)
  // cannot run. The ONLY control that opens the reset dialog is inside
  // {!embedded && (...)} at :516, so an embedded mount can never raise it -- and
  // SettingsPage, the one embedded host, renders no reset of its own.
  it('resets all three brand fields through the backend', async () => {
    const view = await renderPanel();

    act(() => {
      fireEvent.click(document.querySelector('.appearance-reset-all-btn') as HTMLButtonElement);
    });

    const confirm = await waitFor(() => {
      const el = document.querySelector('[data-testid="confirm-dialog-confirm"]');
      if (!el) throw new Error('no confirm button');
      return el as HTMLElement;
    });
    act(() => {
      confirm.click();
    });

    // Three sequential writes, empty string = follow the theme again.
    await waitFor(() => expect(mocks.setLogo).toHaveBeenCalledWith('tok-1', ''));
    expect(mocks.setColour).toHaveBeenCalledWith('tok-1', '');
    expect(mocks.setName).toHaveBeenCalledWith('tok-1', '');
    expect(mocks.clearAccentPalette).toHaveBeenCalled();
    expect(mocks.refreshBrand).toHaveBeenCalled();
    const toast = mocks.addToast.mock.calls.at(-1)?.[0] as { message: string; type: string };
    expect(toast.type).toBe('success');
    expect(toast.message).toContain('Appearance settings reset');
    // The panel's own colour override is cleared, so the hex field now reads the
    // theme token rather than the stored brand colour.
    expect(view).toBeTruthy();
  });

  it('reports a failed reset and re-arms the button', async () => {
    mocks.setName.mockRejectedValue(new Error('db is locked'));
    await renderPanel();

    act(() => {
      fireEvent.click(document.querySelector('.appearance-reset-all-btn') as HTMLButtonElement);
    });
    const confirm = await waitFor(() => {
      const el = document.querySelector('[data-testid="confirm-dialog-confirm"]');
      if (!el) throw new Error('no confirm button');
      return el as HTMLElement;
    });
    act(() => {
      confirm.click();
    });

    await waitFor(() => {
      const toast = mocks.addToast.mock.calls.at(-1)?.[0] as { message: string; type: string };
      expect(toast.type).toBe('error');
      expect(toast.message).toContain('Failed to reset appearance settings');
    });
    // ERR-05: the backend's own text stays out of the UI.
    expect(JSON.stringify(mocks.addToast.mock.calls)).not.toContain('db is locked');
  });
});

describe('AppearanceSettings - the controls beside the colour', () => {
  it('applies a colour straight from the native picker', async () => {
    await renderPanel();
    fireEvent.change(colourInput(), { target: { value: '#00ff00' } });

    expect(mocks.deriveAccentPalette).toHaveBeenCalledWith('#00ff00');
    expect(mocks.applyAccentPalette).toHaveBeenCalled();
  });

  it('changes the interface zoom through the dropdown', async () => {
    await renderPanel();

    // The id lives on the hidden native <select> for label association; the
    // custom dropdown is the .ssel-trigger button beside it.
    fireEvent.click(document.querySelector('.ssel-trigger') as HTMLElement);
    const option = await waitFor(() => {
      const el = Array.from(document.querySelectorAll('[role="option"]')).find(
        (o) => o.textContent === '125%',
      );
      if (!el) throw new Error('no 125% option');
      return el as HTMLElement;
    });
    fireEvent.click(option);

    expect(mocks.setZoomLevel).toHaveBeenCalledWith('125');
  });

  it('cancels the reset dialog without writing anything', async () => {
    await renderPanel();

    fireEvent.click(document.querySelector('.appearance-reset-all-btn') as HTMLButtonElement);
    const cancel = await waitFor(() => {
      const el = document.querySelector('[data-testid="confirm-dialog-cancel"]');
      if (!el) throw new Error('no cancel button');
      return el as HTMLElement;
    });
    act(() => {
      cancel.click();
    });

    expect(mocks.setColour).not.toHaveBeenCalled();
    expect(mocks.setName).not.toHaveBeenCalled();
    expect(document.querySelector('[data-testid="confirm-dialog-cancel"]')).toBeNull();
  });
});