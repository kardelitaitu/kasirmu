// ── Staff login: the device-local flows ───────────────────────────
//
// StaffLoginScreen.test.tsx drives the happy path (username → PIN → login) and
// StaffLoginErrorState.test.tsx drives the failed-PIN affordance. Neither
// touches the half of this screen that is about this DEVICE rather than this
// login: the quick-login chips, the remembered PIN length, the lockout clock,
// and the last-login line. Measured on the full-UI run of 2026-12-26 the screen
// sat at 66.41% lines with 101 statements unexecuted, almost all of them in
// those blocks — the handlers exist and are wired, no suite had ever pressed
// them.
//
// The auth state is a LIVE store (same shape as StaffLoginErrorState) rather
// than a frozen literal: the session-activation effect and the lockout clock
// are effects on state the screen cannot reach from outside, so the tests need
// a way to move it. localStorage is the other input and is seeded directly.

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor, fireEvent, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import { useState, type ReactNode } from 'react';
import { ToastProvider } from '@/components/Toast';
import StaffLoginScreen from '@/features/auth/StaffLoginScreen';
import { BrandProvider } from '@/contexts/BrandContext';
import { PIN_LENGTHS_KEY } from '@/utils/pin-length-memo';

const h = vi.hoisted(() => ({
  auth: {
    session: null as unknown,
    loading: false,
    error: null as string | null,
  },
  brand: { logo_path: null as string | null, store_name: 'kasir.mu' },
  login: vi.fn(),
  clearError: vi.fn(),
  checkUsername: vi.fn(() => Promise.resolve({ proceed: true })),
  force: (() => {}) as () => void,
  images: [] as { onload: (() => void) | null; onerror: (() => void) | null }[],
}));

vi.mock('@/api/staff', () => ({
  checkUsername: h.checkUsername,
}));

vi.mock('@/api/branding', () => ({
  getBrandSettings: () =>
    Promise.resolve({
      primary_colour: '#147EFB',
      logo_path: h.brand.logo_path,
      store_name: h.brand.store_name,
    }),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => {
    const [, bump] = useState(0);
    h.force = () => bump((n: number) => n + 1);
    return {
      session: h.auth.session,
      loading: h.auth.loading,
      error: h.auth.error,
      login: h.login,
      logout: vi.fn(),
      clearError: h.clearError,
      isManager: false,
      isOwner: false,
    };
  },
}));

const BUNDLE = `
staff-login-title = kasir.mu
staff-login-progress-aria =
    .aria-label = Login progress
staff-login-username-placeholder =
    .placeholder = Username
staff-login-username-aria =
    .aria-label = Username
staff-login-next-aria =
    .aria-label = Next
staff-login-pin-section-aria = PIN entry
staff-login-pin-aria =
    .aria-label = PIN entry: { $length } of { $max } digits
staff-login-keypad-aria = Numeric keypad
staff-login-digit-aria =
    .aria-label = { $digit }
staff-login-clear-aria =
    .aria-label = Clear
staff-login-clear = Clear
staff-login-backspace-aria =
    .aria-label = Backspace
staff-login-close-aria = Close
staff-login-recent-label = Quick Login
staff-login-recent-aria = Recent staff accounts
staff-login-recent-remove-aria = Remove { $user } from quick login
staff-login-last-login-title = Last login timestamp for this device
staff-login-last-login = Last login: { $time }
staff-login-error-connection = Could not verify username. Check your connection.
staff-login-copyright = © 2026 kasir.mu. All rights reserved.
pin-confirm = Confirm
`;

function withProviders(children: ReactNode) {
  const bundle = new FluentBundle('en-US');
  bundle.addResource(new FluentResource(BUNDLE));
  const l10n = new ReactLocalization([bundle]);
  return (
    <BrandProvider>
      <LocalizationProvider l10n={l10n}>
        <ToastProvider>{children}</ToastProvider>
      </LocalizationProvider>
    </BrandProvider>
  );
}

const mount = () => render(withProviders(<StaffLoginScreen />));

const RECENT_KEY = 'kasirmu-recent-cashiers';
const LAST_LOGIN_KEY = 'oz-last-login';

/** Advance to the PIN step through the typed form (the chip path has its own case). */
async function toPinStep(user: ReturnType<typeof userEvent.setup>, name = 'alice') {
  await user.type(await screen.findByRole('textbox', { name: /username/i }), name);
  await user.click(screen.getByRole('button', { name: /next/i }));
  await screen.findByRole('application', { name: /pin entry/i });
}

const pinEntry = () => screen.getByRole('application', { name: /pin entry/i });

async function typePin(user: ReturnType<typeof userEvent.setup>, digits: string) {
  for (const d of digits) {
    await user.click(screen.getByRole('button', { name: d }));
  }
}

beforeEach(() => {
  localStorage.clear();
  h.auth.session = null;
  h.auth.loading = false;
  h.auth.error = null;
  h.brand.logo_path = null;
  h.brand.store_name = 'kasir.mu';
  h.login.mockReset();
  h.clearError.mockReset();
  h.checkUsername.mockReset();
  h.checkUsername.mockImplementation(() => Promise.resolve({ proceed: true }));
  h.images.length = 0;
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('StaffLoginScreen — the quick-login chips', () => {
  it('normalizes every saved shape and drops the entries that name no account', async () => {
    // The key outlives the code that wrote it: an older build stored strings, a
    // newer one stores objects, and a hand-edited value can hold anything. Each
    // shape has its own branch in normalizeCashier, and none of them had run.
    localStorage.setItem(
      RECENT_KEY,
      JSON.stringify([
        'bob',
        { username: 'carol', displayName: 'Carol W' },
        { username: 'dave' },
        { username: '   ' },
        { username: 42 },
        7,
        { displayName: 'Nobody' },
      ]),
    );
    mount();

    const region = await screen.findByRole('region', { name: /recent staff accounts/i });
    expect(region).toHaveTextContent('bob');
    expect(region).toHaveTextContent('Carol W');
    // A username with no displayName falls back to the username itself.
    expect(region).toHaveTextContent('dave');
    expect(region).not.toHaveTextContent('Nobody');
    expect(screen.getAllByRole('button', { name: /remove .* from quick login/i })).toHaveLength(3);
  });

  it('falls back to the owner chip when storage is empty or unusable', async () => {
    localStorage.setItem(RECENT_KEY, '{"not":"an array"}');
    mount();
    const region = await screen.findByRole('region', { name: /recent staff accounts/i });
    expect(region).toHaveTextContent('Owner');
  });

  it('removes a chip and persists the shortened list', async () => {
    const user = userEvent.setup();
    localStorage.setItem(
      RECENT_KEY,
      JSON.stringify([{ username: 'carol', displayName: 'Carol W' }, { username: 'dave' }]),
    );
    mount();
    // Fluent wraps an interpolated variable in bidi isolation marks, so the
    // accessible name reads "Remove <FSI>carol<PDI> from quick login".
    await user.click(await screen.findByRole('button', { name: /remove .*carol.* from quick login/i }));

    expect(screen.queryByText('Carol W')).toBeNull();
    expect(screen.getByText('dave')).toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]')).toEqual([
      { username: 'dave', displayName: 'dave' },
    ]);
  });

  it('opens the PIN step for the chip user and inherits that user remembered length', async () => {
    // The chip must bind the step to the account it NAMES, including the PIN
    // length this device learned for that account — a chip that opened the pad
    // against the half-typed input would auto-submit at the wrong length.
    const user = userEvent.setup();
    localStorage.setItem(RECENT_KEY, JSON.stringify(['alice']));
    localStorage.setItem(PIN_LENGTHS_KEY, JSON.stringify({ alice: 6 }));
    mount();

    await user.click(await screen.findByRole('button', { name: /^alice$/i }));
    expect(h.checkUsername).toHaveBeenCalledWith({ username: 'alice' });
    const wrap = await screen.findByRole('application', { name: /pin entry/i });
    expect(wrap).toBeInTheDocument();
    expect(screen.getByText('alice')).toBeInTheDocument();

    // Six dots, and the sixth digit submits without pressing Confirm.
    expect(document.querySelectorAll('.staff-login-pin-dot')).toHaveLength(6);
    await typePin(user, '123456');
    await waitFor(() => expect(h.login).toHaveBeenCalledWith('alice', '123456'));
  });

  it('reports a refused pre-check from a chip instead of advancing', async () => {
    h.checkUsername.mockRejectedValueOnce(new Error('ipc down'));
    const user = userEvent.setup();
    localStorage.setItem(RECENT_KEY, JSON.stringify(['alice']));
    mount();

    await user.click(await screen.findByRole('button', { name: /^alice$/i }));
    expect(await screen.findByText(/could not verify username/i)).toBeInTheDocument();
    expect(screen.queryByRole('application', { name: /pin entry/i })).toBeNull();
    expect(screen.getByRole('textbox', { name: /username/i })).toHaveValue('alice');
  });
});

describe('StaffLoginScreen — what this device remembers', () => {
  it('shows the last login it saved and ignores a value it cannot parse', async () => {
    localStorage.setItem(LAST_LOGIN_KEY, '2026-12-24T09:30:00.000Z');
    const first = mount();
    expect(await screen.findByText(/last login:/i)).toBeInTheDocument();
    first.unmount();

    localStorage.setItem(LAST_LOGIN_KEY, 'not-a-timestamp');
    mount();
    await screen.findByRole('textbox', { name: /username/i });
    expect(screen.queryByText(/last login:/i)).toBeNull();
  });

  it('records last login, appends the cashier, and remembers the PIN length when a session exists', async () => {
    const user = userEvent.setup();
    localStorage.setItem(RECENT_KEY, JSON.stringify([{ username: 'bob', displayName: 'Bob B' }]));
    mount();
    await toPinStep(user);
    // Four digits with NO remembered length: the pad must not submit itself.
    await typePin(user, '1234');
    expect(h.login).not.toHaveBeenCalled();

    // The real provider sets the session after a verified PIN; the store stands in for it.
    h.auth.session = { display_name: 'Alice A' };
    await act(async () => {
      h.force();
    });

    await waitFor(() => {
      expect(JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]')).toEqual([
        { username: 'alice', displayName: 'Alice A' },
        { username: 'bob', displayName: 'Bob B' },
      ]);
    });
    expect(localStorage.getItem(LAST_LOGIN_KEY)).not.toBeNull();
    expect(JSON.parse(localStorage.getItem(PIN_LENGTHS_KEY) ?? '{}')).toMatchObject({ alice: 4 });
  });
});

describe('StaffLoginScreen — lockout and the hardware keyboard', () => {
  it('locks the pad after three rejected PINs without a backend timer', async () => {
    const user = userEvent.setup();
    mount();
    await toPinStep(user);

    for (let attempt = 1; attempt <= 3; attempt += 1) {
      await typePin(user, '1234');
      // Enter is the submit: four digits with no remembered length is exactly the
      // case the pad refuses to guess, so each attempt costs an explicit action.
      fireEvent.keyDown(pinEntry(), { key: 'Enter' });
      // Each submission needs a distinct error string: the toast gate compares
      // against the last one it showed, so a repeated string is silent.
      h.auth.error = `Invalid PIN attempt ${attempt}`;
      await act(async () => {
        h.force();
      });
      if (attempt < 3) {
        // The failed attempt clears the dots; wait for that before typing again.
        await waitFor(() =>
          expect(document.querySelectorAll('.staff-login-pin-dot--filled')).toHaveLength(0),
        );
      }
    }

    await waitFor(() => {
      expect(screen.getByRole('group', { name: /numeric keypad/i })).toHaveAttribute(
        'aria-disabled',
        'true',
      );
    });
    expect(screen.getByRole('button', { name: '7' })).toBeDisabled();

    // Locked means the handlers themselves are inert, not merely the buttons.
    fireEvent.keyDown(pinEntry(), { key: '5' });
    expect(document.querySelectorAll('.staff-login-pin-dot--filled')).toHaveLength(0);
  });

  it('unlocks when the backend timer it was told about elapses', async () => {
    const user = userEvent.setup();
    mount();
    await toPinStep(user);
    await typePin(user, '1234');
    h.auth.error = 'Too many attempts. Try again in 1s';
    await act(async () => {
      h.force();
    });

    await waitFor(() =>
      expect(screen.getByRole('group', { name: /numeric keypad/i })).toHaveAttribute(
        'aria-disabled',
        'true',
      ),
    );
    await waitFor(
      () =>
        expect(screen.getByRole('group', { name: /numeric keypad/i })).not.toHaveAttribute(
          'aria-disabled',
          'true',
        ),
      { timeout: 3000 },
    );
  });

  it('ignores hardware digits while the login is in flight', async () => {
    const user = userEvent.setup();
    mount();
    await toPinStep(user);
    await typePin(user, '12');

    h.auth.loading = true;
    await act(async () => {
      h.force();
    });
    fireEvent.keyDown(pinEntry(), { key: '3' });
    expect(document.querySelectorAll('.staff-login-pin-dot--filled')).toHaveLength(2);
  });

  it('submits on Enter at a sufficient length and goes back on Escape', async () => {
    const user = userEvent.setup();
    mount();
    await toPinStep(user);
    await typePin(user, '1234');

    fireEvent.keyDown(pinEntry(), { key: 'Enter' });
    await waitFor(() => expect(h.login).toHaveBeenCalledWith('alice', '1234'));

    fireEvent.keyDown(pinEntry(), { key: 'Escape' });
    await waitFor(() =>
      expect(screen.getByRole('textbox', { name: /username/i })).toBeInTheDocument(),
    );
  });

  it('never submits a PIN shorter than the bridge minimum', async () => {
    const user = userEvent.setup();
    mount();
    await toPinStep(user);
    await typePin(user, '12');

    // The confirm button exists as soon as a digit is typed, armed only at four.
    const confirm = screen.getByTestId('staff-login-confirm');
    expect(confirm).toBeDisabled();
    fireEvent.click(confirm);
    // Enter is gated on the same length, so neither path sends two digits.
    fireEvent.keyDown(pinEntry(), { key: 'Enter' });
    expect(h.login).not.toHaveBeenCalled();
  });

  it('ignores a submit of the username form with nothing typed', async () => {
    mount();
    const input = await screen.findByRole('textbox', { name: /username/i });
    const form = input.closest('form');
    expect(form).not.toBeNull();
    fireEvent.submit(form!);
    expect(h.checkUsername).not.toHaveBeenCalled();
    expect(screen.getByRole('textbox', { name: /username/i })).toBeInTheDocument();
  });
});

describe('StaffLoginScreen — the logo pipeline', () => {
  it('resizes the configured logo and falls back when every image fails', async () => {
    // jsdom implements neither Image loading nor canvas: both are stubbed so the
    // resize effect, its catch, and the two-stage fallback can be observed.
    h.brand.logo_path = '/var/logos/store.png';
    const drawImage = vi.fn();
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
      imageSmoothingEnabled: false,
      imageSmoothingQuality: 'low',
      drawImage,
    } as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockReturnValue('data:image/png;base64,RESIZED');

    class FakeImage {
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      crossOrigin = '';
      set src(_value: string) {
        h.images.push(this as unknown as { onload: (() => void) | null; onerror: (() => void) | null });
      }
      get src() {
        return '';
      }
    }
    vi.stubGlobal('Image', FakeImage);

    mount();
    await waitFor(() => expect(h.images.length).toBeGreaterThan(0));

    await act(async () => {
      h.images[0]!.onload?.();
    });
    await waitFor(() => {
      expect(document.querySelector('.staff-login-logo-img')).toHaveAttribute(
        'src',
        'data:image/png;base64,RESIZED',
      );
    });
    expect(drawImage).toHaveBeenCalled();

    // A failed resize shows the shipped mark; a failed mark shows the icon.
    await act(async () => {
      h.images[0]!.onerror?.();
    });
    const fallback = document.querySelector('.staff-login-logo-img');
    expect(fallback).toHaveAttribute('src', '/branding/logo-mark.svg');
    fireEvent.error(fallback!);
    await waitFor(() => expect(document.querySelector('.staff-login-logo-img')).toBeNull());
  });
});
