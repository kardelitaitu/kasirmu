import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor, fireEvent, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import { BrandProvider } from '@/contexts/BrandContext';
import StaffLoginScreen from '@/features/auth/StaffLoginScreen';
import { rememberPinLength, rememberedPinLength } from '@/utils/pin-length-memo';
import staffFtl from '@/locales/staff.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

// ── StaffLoginScreen: the session, lockout and quick-login machinery ─────────
//
// The four existing suites pin the two-step flow, the error surfaces and the
// device flows. What none of them can reach is the auth STATE transitions: their
// AuthContext mock answers constants, so the session effect, the error/lockout
// effect and the auto-unlock timer never run. This suite owns a REACTIVE auth
// store instead - the same shape a real provider has - so a case can fail a PIN,
// lock the pad and let the lockout elapse.

const mocks = vi.hoisted(() => {
  const box: { s: { session: unknown; error: string | null; loading: boolean }; subs: Set<() => void> } = {
    s: { session: null, error: null, loading: false },
    subs: new Set(),
  };
  return {
    box,
    set(patch: Partial<{ session: unknown; error: string | null; loading: boolean }>) {
      box.s = { ...box.s, ...patch };
      box.subs.forEach((fn) => fn());
    },
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    checkUsername: vi.fn(),
  };
});

vi.mock('@/api/staff', () => ({
  checkUsername: (...args: unknown[]) => mocks.checkUsername(...args),
}));

vi.mock('@/contexts/AuthContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useAuth: () => {
      useSyncExternalStore(
        (cb: () => void) => {
          mocks.box.subs.add(cb);
          return () => mocks.box.subs.delete(cb);
        },
        () => mocks.box.s,
      );
      return {
        ...mocks.box.s,
        login: mocks.login,
        logout: mocks.logout,
        clearError: mocks.clearError,
        isManager: false,
        isOwner: false,
      };
    },
  };
});

vi.mock('@/api/branding', () => ({
  getBrandSettings: () => Promise.resolve({
    primary_colour: '#147EFB',
    logo_path: null,
    store_name: 'kasir.mu',
  }),
}));

function renderScreen() {
  const bundle = new FluentBundle('en-US');
  bundle.addResource(new FluentResource(staffFtl));
  bundle.addResource(new FluentResource(sharedFtl));
  const l10n = new ReactLocalization([bundle]);
  return render(
    <BrandProvider>
      <LocalizationProvider l10n={l10n}>
        <ToastProvider><StaffLoginScreen /></ToastProvider>
      </LocalizationProvider>
    </BrandProvider>,
  );
}

const dotCount = () => document.querySelectorAll('.staff-login-pin-dot').length;
const filledDots = () => document.querySelectorAll('.staff-login-pin-dot--filled').length;
const digit = (d: string) => screen.getByRole('button', { name: d });
const pad = () => screen.getByRole('group', { name: 'Numeric keypad' });

async function toPinStep(user: ReturnType<typeof userEvent.setup>, name = 'sari') {
  await user.type(screen.getByLabelText('Username'), name);
  await user.click(screen.getByRole('button', { name: /next/i }));
  await screen.findByRole('group', { name: 'Numeric keypad' });
}

/** fireEvent twin for the fake-timer cases: no userEvent internal clock. */
async function toPinStepSync() {
  fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'sari' } });
  fireEvent.click(screen.getByRole('button', { name: /next/i }));
  await act(async () => {
    await Promise.resolve();
  });
  expect(pad()).toBeInTheDocument();
}

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  mocks.box.s = { session: null, error: null, loading: false };
  mocks.checkUsername.mockResolvedValue({ proceed: true });
});

afterEach(() => {
  vi.useRealTimers();
});

describe('StaffLoginScreen — session, lockout and quick login', () => {
  it('records the last login, the remembered PIN length and the cashier once a session exists', async () => {
    const user = userEvent.setup();
    const view = renderScreen();
    await screen.findByTestId('staff-login-screen');
    await toPinStep(user);
    for (const d of ['1', '2', '3', '4']) await user.click(digit(d));
    await act(async () => {
      mocks.set({ session: { display_name: 'Sari' } });
    });
    await waitFor(() => expect(localStorage.getItem('oz-last-login')).not.toBeNull());
    const recent = JSON.parse(localStorage.getItem('kasirmu-recent-cashiers') ?? '[]');
    expect(recent[0]).toMatchObject({ username: 'sari', displayName: 'Sari' });
    await waitFor(() => expect(rememberedPinLength('sari')).toBe(4));
    view.unmount();
  });

  it('toasts a PIN failure once, shakes the card and drops the remembered length', async () => {
    rememberPinLength('sari', 6);
    const user = userEvent.setup();
    renderScreen();
    await toPinStep(user);
    expect(dotCount()).toBe(6);
    for (const d of ['1', '2', '3', '4']) await user.click(digit(d));
    await act(async () => {
      mocks.set({ error: 'Invalid PIN' });
    });
    await waitFor(() => expect(document.querySelector('.staff-login-card--shake')).not.toBeNull());
    expect(document.querySelectorAll('.toast__message')).toHaveLength(1);
    // The hint is dropped: a six-dot pad falls back to the minimum until the
    // operator types past it, and the entry itself is cleared.
    expect(dotCount()).toBe(4);
    await act(async () => {
      await new Promise((r) => setTimeout(r, 450));
    });
    expect(document.querySelector('.staff-login-card--shake')).toBeNull();
  });

  it('follows the server retry window and re-enables the pad when it elapses', async () => {
    vi.useFakeTimers();
    renderScreen();
    await toPinStepSync();
    fireEvent.click(digit('1'));
    await act(async () => {
      mocks.set({ error: 'Too many attempts. Try again in 8s' });
    });
    expect(pad().getAttribute('aria-disabled')).toBe('true');
    expect((digit('7') as HTMLButtonElement).disabled).toBe(true);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(8_100);
    });
    expect(pad().getAttribute('aria-disabled')).toBeNull();
    expect((digit('7') as HTMLButtonElement).disabled).toBe(false);
  });

  it('locks itself for thirty seconds after three refused attempts', async () => {
    vi.useFakeTimers();
    renderScreen();
    await toPinStepSync();
    for (let attempt = 0; attempt < 3; attempt += 1) {
      for (const d of ['1', '2', '3', '4']) fireEvent.click(digit(d));
      // The pin surface owns the Enter arm: the pad has no submit button.
      fireEvent.keyDown(pad(), { key: 'Enter' });
      expect(mocks.login).toHaveBeenCalledTimes(attempt + 1);
      await act(async () => {
        mocks.set({ error: 'Invalid PIN ' + attempt });
      });
      await act(async () => {
        mocks.set({ error: null });
      });
    }
    expect((digit('5') as HTMLButtonElement).disabled).toBe(true);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(30_100);
    });
    expect((digit('5') as HTMLButtonElement).disabled).toBe(false);
  });

  it('opens the PIN step for a quick-login chip and removes a chip without selecting it', async () => {
    localStorage.setItem('kasirmu-recent-cashiers', JSON.stringify([
      { username: 'owner', displayName: 'Owner' },
      { username: 'sari', displayName: 'Sari' },
    ]));
    const user = userEvent.setup();
    const view = renderScreen();
    const chips = await screen.findAllByRole('button', { name: /Sari/i });
    const chip = chips.find((b) => b.classList.contains('staff-login-chip-btn'));
    expect(chip).toBeTruthy();
    await user.click(chip as HTMLButtonElement);
    await waitFor(() => expect(mocks.checkUsername).toHaveBeenCalledWith({ username: 'sari' }));
    await screen.findByRole('group', { name: 'Numeric keypad' });
    view.unmount();
    mocks.checkUsername.mockClear();
    renderScreen();
    const ownerRow = Array.from(document.querySelectorAll('.staff-login-chip')).find((row) => row.textContent?.includes('Owner'));
    const remove = ownerRow?.querySelector('.staff-login-chip-remove') as HTMLButtonElement | null;
    expect(remove).not.toBeNull();
    await user.click(remove as HTMLButtonElement);
    await waitFor(() => {
      const recent = JSON.parse(localStorage.getItem('kasirmu-recent-cashiers') ?? '[]');
      expect(recent.map((c: { username: string }) => c.username)).toEqual(['sari']);
    });
    // stopPropagation: the remove press must not also choose that cashier.
    expect(mocks.checkUsername).not.toHaveBeenCalled();
    expect(document.querySelector('.staff-login-input')).not.toBeNull();
  });

  it('submits itself at the remembered PIN length and only once', async () => {
    rememberPinLength('sari', 4);
    const user = userEvent.setup();
    renderScreen();
    await toPinStep(user);
    expect(dotCount()).toBe(4);
    for (const d of ['1', '2', '3', '4']) await user.click(digit(d));
    await waitFor(() => expect(mocks.login).toHaveBeenCalledTimes(1));
    expect(mocks.login.mock.calls[0]).toEqual(['sari', '1234']);
    for (const d of ['5', '6']) await user.click(digit(d));
    expect(mocks.login).toHaveBeenCalledTimes(1);
  });

  it('refocuses the username step when the card itself takes Space', async () => {
    renderScreen();
    const card = document.querySelector('.staff-login-card') as HTMLElement;
    (document.activeElement as HTMLElement | null)?.blur();
    fireEvent.keyDown(card, { key: ' ', target: card });
    await waitFor(() => expect(document.activeElement).toBe(screen.getByLabelText('Username')));
  });

  it('accepts a zero from the pad like any other digit', async () => {
    const user = userEvent.setup();
    renderScreen();
    await toPinStep(user);
    await user.click(digit('0'));
    expect(filledDots()).toBe(1);
  });

  it('swallows hardware digits and backspaces while the pad is locked', async () => {
    vi.useFakeTimers();
    renderScreen();
    await toPinStepSync();
    for (let attempt = 0; attempt < 3; attempt += 1) {
      for (const d of ['1', '2', '3', '4']) fireEvent.click(digit(d));
      fireEvent.keyDown(pad(), { key: 'Enter' });
      await act(async () => {
        mocks.set({ error: 'Invalid PIN ' + attempt });
      });
      await act(async () => {
        mocks.set({ error: null });
      });
    }
    expect((digit('5') as HTMLButtonElement).disabled).toBe(true);
    // The pad buttons are disabled, but the hardware handler is still bound: both
    // mutators must refuse on `isLocked` rather than let the key through.
    // Re-query between the two events: the pad re-renders as the lock state settles,
    // and a captured node would be detached from React's tree for the second one.
    fireEvent.keyDown(document.getElementById('staff-login-pin-pad') as HTMLElement, { key: '5' });
    fireEvent.keyDown(document.getElementById('staff-login-pin-pad') as HTMLElement, { key: 'Backspace' });
    expect(filledDots()).toBe(0);
    // Escape is the third mutator: clear-then-back must also refuse, and the back
    // step still runs, so the operator lands on the username field.
    fireEvent.keyDown(document.getElementById('staff-login-pin-pad') as HTMLElement, { key: 'Escape' });
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.getByLabelText('Username')).toBeInTheDocument();
    expect(document.getElementById('staff-login-pin-pad')).toBeNull();
  });

  it('clears the lockout at once when the server window has already elapsed', async () => {
    const user = userEvent.setup();
    renderScreen();
    await toPinStep(user);
    await act(async () => {
      mocks.set({ error: 'Too many attempts. Try again in 0s' });
    });
    // `remaining <= 0` is the no-timer arm: the effect must reset the attempt
    // counter and unlock without waiting for a timeout that would never fire.
    await waitFor(() => expect(pad().getAttribute('aria-disabled')).toBeNull());
    expect((digit('7') as HTMLButtonElement).disabled).toBe(false);
  });

  it('forwards a hardware digit typed onto the card itself', async () => {
    const user = userEvent.setup();
    renderScreen();
    await toPinStep(user);
    const card = document.querySelector('.staff-login-card') as HTMLElement;
    // The card carries its own keydown handler for the case where focus sits on the
    // card rather than the pad; it must hand the key to the PIN handler.
    fireEvent.keyDown(card, { key: '3' });
    expect(filledDots()).toBe(1);
  });


});
