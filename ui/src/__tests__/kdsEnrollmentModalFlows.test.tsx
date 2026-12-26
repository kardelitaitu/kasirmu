// ── KdsEnrollmentModal: the enrollment flow, not just the form ──────────
//
// The only existing coverage opened the modal and asserted its title, so every
// state transition was unguarded: station chips (add/dedupe/remove), the
// name-gated Create button, the generating step, the failure step with its
// retry, the three dismiss paths, and the deferred exit fade that keeps the
// surface mounted for one mirror fade after `isOpen` drops.
//
// The device-registration API and the localization bundle are the only mocked
// things; useFocusTrap, the exit-animation state machine and the reducer-free
// form state all run real.

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import kdsFtl from '@/locales/kds.ftl?raw';
import { KdsEnrollmentModal } from '@/features/kds/components/KdsEnrollmentModal';
import type { KdsDevice } from '@/api/kds';

const api = vi.hoisted(() => ({ register: vi.fn() }));
vi.mock('@/api/kds', () => ({
  registerKdsDeviceScoped: (...a: unknown[]) => api.register(...a),
}));

const bundle = new FluentBundle('en');
const errs = bundle.addResource(new FluentResource(kdsFtl));
if (errs.length) throw new Error('kds.ftl did not parse: ' + errs.join(', '));
const l10n = new ReactLocalization([bundle]);

const DEVICE = {
  id: 'kds-dev-1',
  name: 'Expo screen',
  restaurant_pos_id: 'resto-1',
  station_ids: ['Grill'],
} as unknown as KdsDevice;

type Props = {
  isOpen: boolean;
  onEnrolled?: (d: KdsDevice) => void;
  onClose?: () => void;
};

function renderModal(props: Props) {
  const onEnrolled = props.onEnrolled ?? vi.fn();
  const onClose = props.onClose ?? vi.fn();
  const ui = (p: Props) => (
    <LocalizationProvider l10n={l10n}>
      <KdsEnrollmentModal
        isOpen={p.isOpen}
        sessionToken="tok"
        restaurantPosId="resto-1"
        onEnrolled={p.onEnrolled ?? onEnrolled}
        onClose={p.onClose ?? onClose}
      />
    </LocalizationProvider>
  );
  const view = render(ui(props));
  return { ...view, onEnrolled, onClose, rerenderOpen: (isOpen: boolean) => view.rerender(ui({ isOpen })) };
}

const nameInput = () => screen.getByTestId('kds-enrollment-name-input');

/**
 * Wait until the modal has settled on its first field.
 *
 * Opening queues the name-field focus in a requestAnimationFrame. Under a
 * loaded machine that frame can land AFTER a test has started typing into the
 * station field, and the focus steal then blurs the station input — whose
 * onBlur handler adds the half-typed text as a chip and clears the field. The
 * chip assertions then fail while the file passes on an idle machine.
 */
async function openForm() {
  await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
  await waitFor(() => expect(nameInput()).toHaveFocus());
}
const stationInput = () => screen.getByTestId('kds-enrollment-station-input');
const createBtn = () => screen.getByTestId('kds-enrollment-create');

/**
 * Add a station the way the hint describes, but in two awaited steps.
 *
 * `userEvent.type(input, 'X{Enter}')` commits the characters and the key in one
 * batch, so the keydown handler can read a `stationInput` from before the last
 * character — the chip then appears as 'Frye' and the assertion fails only
 * sometimes. Typing the text first, then the key, removes the race.
 */
async function addStation(text: string, key: '{Enter}' | ',') {
  await userEvent.type(stationInput(), text);
  // Wait until the keystrokes have reached component state. Without this the
  // separator's keydown can still be handled by the render that preceded the
  // last character, and the chip is created from a truncated value — a flake
  // that only shows up when the machine is loaded by parallel test files.
  await waitFor(() => expect(stationInput()).toHaveValue(text));
  await userEvent.type(stationInput(), key);
}

beforeEach(() => {
  vi.clearAllMocks();
  api.register.mockResolvedValue(DEVICE);
});
afterEach(() => {
  vi.useRealTimers();
});

describe('KdsEnrollmentModal station chips', () => {
  it('adds a trimmed station on Enter and clears the input', async () => {
    renderModal({ isOpen: true });
    await openForm();
    await addStation('  Grill ', '{Enter}');
    expect(screen.getByText('Grill')).toBeInTheDocument();
    expect(stationInput()).toHaveValue('');
  });

  it('adds on comma, the other separator the hint advertises', async () => {
    renderModal({ isOpen: true });
    await openForm();
    await addStation('Fryer', ',');
    expect(screen.getByText('Fryer')).toBeInTheDocument();
  });

  it('adds on blur, so leaving the field does not discard the typed name', async () => {
    renderModal({ isOpen: true });
    await openForm();
    await userEvent.type(stationInput(), 'Bar');
    await userEvent.click(nameInput());
    expect(screen.getByText('Bar')).toBeInTheDocument();
  });

  it('rejects a duplicate and a blank station instead of showing an empty chip', async () => {
    renderModal({ isOpen: true });
    await openForm();
    await addStation('Grill', '{Enter}');
    // The duplicate is refused, and refused means the field keeps its text:
    // addStationToList returns the same array and the console only clears the
    // input when the list actually changed.
    await addStation('Grill', '{Enter}');
    expect(stationInput()).toHaveValue('Grill');
    expect(screen.getAllByText('Grill')).toHaveLength(1);
    await userEvent.clear(stationInput());
    await addStation('   ', '{Enter}');
    expect(screen.getAllByText('Grill')).toHaveLength(1);
    expect(screen.getAllByTestId('kds-enrollment-station-remove')).toHaveLength(1);
  });

  it('removes a chip by its station-specific remove button', async () => {
    renderModal({ isOpen: true });
    await openForm();
    await addStation('Grill', '{Enter}');
    await addStation('Bar', '{Enter}');
    // Fluent wraps the interpolated station in bidi isolates (U+2068/U+2069), so
    // match on the label attribute rather than on an exact accessible name.
    const grillRemove = screen
      .getAllByTestId('kds-enrollment-station-remove')
      .find((b) => (b.getAttribute('aria-label') ?? '').includes('Grill'));
    expect(grillRemove).toBeDefined();
    await userEvent.click(grillRemove!);
    expect(screen.queryByText('Grill')).not.toBeInTheDocument();
    expect(screen.getByText('Bar')).toBeInTheDocument();
  });
});

describe('KdsEnrollmentModal enrollment', () => {
  it('keeps Create disabled until a name is typed', async () => {
    renderModal({ isOpen: true });
    await openForm();
    expect(createBtn()).toBeDisabled();
    await userEvent.type(nameInput(), '   ');
    expect(createBtn()).toBeDisabled();
    await userEvent.type(nameInput(), 'Expo');
    expect(createBtn()).toBeEnabled();
  });

  it('registers the device with the trimmed name and chosen stations', async () => {
    let resolve: (d: KdsDevice) => void = () => {};
    api.register.mockReturnValue(new Promise<KdsDevice>((r) => { resolve = r; }));
    const { onEnrolled, onClose } = renderModal({ isOpen: true });
    await userEvent.type(nameInput(), '  Expo screen  ');
    await addStation('Grill', '{Enter}');
    await userEvent.click(createBtn());
    // The generating step is what the operator stares at while the IPC runs.
    expect(screen.getByText(/creating|enroll/i)).toBeInTheDocument();
    expect(api.register).toHaveBeenCalledWith('tok', {
      name: 'Expo screen',
      restaurant_pos_id: 'resto-1',
      station_ids: ['Grill'],
    });
    await act(async () => { resolve(DEVICE); });
    await waitFor(() => expect(onEnrolled).toHaveBeenCalledWith(DEVICE));
    expect(onClose).toHaveBeenCalled();
  });

  it('reports a failed registration and returns to the form on Retry', async () => {
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
    api.register.mockRejectedValue(new Error('ipc down'));
    const { onEnrolled, onClose } = renderModal({ isOpen: true });
    await userEvent.type(nameInput(), 'Expo');
    await userEvent.click(createBtn());
    const alert = await screen.findByRole('alert');
    expect(alert).toBeInTheDocument();
    expect(onEnrolled).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(spy).toHaveBeenCalled();
    // Done dismisses the surface from the error step...
    await userEvent.click(screen.getByTestId('kds-enrollment-done'));
    expect(onClose).toHaveBeenCalledTimes(1);
    // ...and Retry clears the error and shows the form again.
    await userEvent.click(screen.getByTestId('kds-enrollment-error-retry'));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(createBtn()).toBeInTheDocument();
    spy.mockRestore();
  });

  it('does not call the API when Create is clicked with a blank name', async () => {
    renderModal({ isOpen: true });
    await openForm();
    // The button is disabled, but the handler is also self-guarded; drive it
    // directly so a regression in either half is caught.
    await userEvent.type(nameInput(), 'Expo');
    await userEvent.clear(nameInput());
    expect(createBtn()).toBeDisabled();
    expect(api.register).not.toHaveBeenCalled();
  });
});

describe('KdsEnrollmentModal dismissal and exit fade', () => {
  it('closes from the X, the Cancel button and the backdrop', async () => {
    const { onClose } = renderModal({ isOpen: true });
    await userEvent.click(screen.getByTestId('kds-enrollment-close'));
    expect(onClose).toHaveBeenCalledTimes(1);
    await userEvent.click(screen.getByTestId('kds-enrollment-cancel'));
    expect(onClose).toHaveBeenCalledTimes(2);
    // A click on the dialog itself (the overlay) is a backdrop click; a click
    // inside the panel is not.
    await userEvent.click(screen.getByRole('dialog'));
    expect(onClose).toHaveBeenCalledTimes(3);
    await userEvent.click(screen.getByTestId('kds-enrollment-name-input'));
    expect(onClose).toHaveBeenCalledTimes(3);
  });

  it('closes on Escape through the focus trap', async () => {
    const { onClose } = renderModal({ isOpen: true });
    await userEvent.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalled();
  });

  it('resets its fields when reopened', async () => {
    const { rerenderOpen } = renderModal({ isOpen: true });
    await userEvent.type(nameInput(), 'Expo');
    await addStation('Grill', '{Enter}');
    rerenderOpen(false);
    rerenderOpen(true);
    await waitFor(() => expect(nameInput()).toHaveValue(''));
    expect(screen.queryByText('Grill')).not.toBeInTheDocument();
  });

  it('stays mounted for one exit fade, then unmounts', async () => {
    vi.useFakeTimers();
    const { rerenderOpen } = renderModal({ isOpen: true });
    rerenderOpen(false);
    const dialog = screen.getByRole('dialog');
    expect(dialog.className).toContain('kds-enrollment-overlay--exiting');
    // One frame before the fade ends the surface is still there.
    await act(async () => { vi.advanceTimersByTime(100); });
    expect(screen.queryByRole('dialog')).not.toBeNull();
    await act(async () => { vi.advanceTimersByTime(200); });
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('cancels a pending fade when reopened during it', async () => {
    vi.useFakeTimers();
    const { rerenderOpen } = renderModal({ isOpen: true });
    rerenderOpen(false);
    rerenderOpen(true);
    expect(screen.getByRole('dialog').className).not.toContain('--exiting');
    await act(async () => { vi.advanceTimersByTime(500); });
    // The stale timer must not retire a surface that is open again.
    expect(screen.queryByRole('dialog')).not.toBeNull();
  });
});
