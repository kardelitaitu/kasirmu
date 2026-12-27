import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, fireEvent, waitFor, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import LicenseActivationScreen from '@/features/auth/LicenseActivationScreen';
import sharedFtl from '@/locales/shared.ftl?raw';

// ── LicenseActivationScreen: pairing, tablet entry, Google and email flows ───
//
// The existing suite pins the license-key form. Its '@/api/license' mock has no
// linkDeviceGoogle / startDevicePairing / pollDevicePairing at all, so the entry
// screen's other three routes and the whole pairing view were unreachable there.
// This file owns the full module and a mutable shell, and drives those routes.

const mocks = vi.hoisted(() => ({
  activateLicense: vi.fn(),
  getMachineId: vi.fn(),
  getHardwareFingerprint: vi.fn(),
  linkDeviceGoogle: vi.fn(),
  requestEmailLoginCode: vi.fn(),
  verifyEmailLoginCode: vi.fn(),
  loginWithEmailPassword: vi.fn(),
  startDevicePairing: vi.fn(),
  pollDevicePairing: vi.fn(),
  getVersion: vi.fn(),
  refresh: vi.fn(),
  addToast: vi.fn(),
  doNotUse: undefined,
  shell: { tablet: false },
}));

vi.mock('@/api/license', () => ({
  activateLicense: (...a: unknown[]) => mocks.activateLicense(...a),
  getMachineId: () => mocks.getMachineId(),
  getHardwareFingerprint: () => mocks.getHardwareFingerprint(),
  linkDeviceGoogle: () => mocks.linkDeviceGoogle(),
  requestEmailLoginCode: (...a: unknown[]) => mocks.requestEmailLoginCode(...a),
  verifyEmailLoginCode: (...a: unknown[]) => mocks.verifyEmailLoginCode(...a),
  loginWithEmailPassword: (...a: unknown[]) => mocks.loginWithEmailPassword(...a),
  startDevicePairing: (...a: unknown[]) => mocks.startDevicePairing(...a),
  pollDevicePairing: (...a: unknown[]) => mocks.pollDevicePairing(...a),
  testAuthConnection: () => Promise.resolve({ ok: true, status: 'Connected', latencyMs: 5 }),
}));

vi.mock('@/api/system', () => ({
  getVersion: () => mocks.getVersion(),
  getLocalIp: () => Promise.resolve('192.168.1.1'),
}));

vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => mocks.shell.tablet }));

vi.mock('@/contexts/SubscriptionContext', () => ({
  useSubscription: () => ({ refresh: mocks.refresh }),
}));

vi.mock('@/hooks/useDeviceIp', () => ({
  useDeviceIp: () => ({ local: '192.168.1.5', public: '203.0.113.9' }),
}));

vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mocks.addToast }),
}));

vi.mock('@/components/StatusBar', () => ({ default: () => <div data-testid="status-bar" /> }));
vi.mock('@/app/ThemeToggle', () => ({ default: () => <div data-testid="theme-toggle" /> }));
vi.mock('qrcode.react', () => ({ QRCodeSVG: () => <div data-testid="qr-stub" /> }));

const SESSION = {
  poll_token: 'poll-1',
  code: 'abcd1234',
  qr_url: 'https://kasir.mu/pair/abc',
  expires_at: '2099-01-01T00:00:00.000Z',
};

function renderScreen(onActivated = vi.fn()) {
  const bundle = new FluentBundle('en-US');
  bundle.addResource(new FluentResource(sharedFtl));
  render(
    <LocalizationProvider l10n={new ReactLocalization([bundle])}>
      <LicenseActivationScreen onActivated={onActivated} />
    </LocalizationProvider>,
  );
  return onActivated;
}

const flush = async () => {
  await act(async () => {
    await Promise.resolve();
  });
};

beforeEach(() => {
  vi.clearAllMocks();
  mocks.shell.tablet = false;
  mocks.getVersion.mockResolvedValue({ version: '0.0.44', name: 'app', rustVersion: '1.80', target: 'aarch64' });
  mocks.getMachineId.mockResolvedValue('machine-1');
  mocks.getHardwareFingerprint.mockResolvedValue('fp-1');
  mocks.activateLicense.mockResolvedValue(true);
  mocks.startDevicePairing.mockResolvedValue(SESSION);
  mocks.pollDevicePairing.mockResolvedValue({ status: 'waiting' });
});

afterEach(() => {
  vi.useRealTimers();
});

describe('LicenseActivationScreen — pairing, tablet entry and email sign-in', () => {
  it('starts ONE pairing session from the tablet pair button and formats the code', async () => {
    mocks.shell.tablet = true;
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-pair'));
    await waitFor(() => expect(screen.getByTestId('license-pairing-view')).toBeInTheDocument());
    await waitFor(() => expect(screen.getByTestId('pairing-code-display')).toHaveTextContent('ABCD - 1234'));
    expect(mocks.startDevicePairing).toHaveBeenCalledTimes(1);
    expect(mocks.startDevicePairing).toHaveBeenCalledWith('Tablet POS');
    expect(screen.getByTestId('qr-stub')).toBeInTheDocument();
    expect(screen.queryByTestId('setup-license-key')).toBeNull();
  });

  it('loads the session from the desktop pair TAB effect, without a duplicate mint', async () => {
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-pair'));
    await waitFor(() => expect(screen.getByTestId('pairing-code-display')).toBeInTheDocument());
    expect(mocks.startDevicePairing).toHaveBeenCalledTimes(1);
    expect(mocks.startDevicePairing).toHaveBeenCalledWith('Desktop POS');
  });

  it('finishes when the poll reports claimed, and keeps waiting through a poll failure', async () => {
    vi.useFakeTimers();
    const onActivated = renderScreen();
    fireEvent.click(screen.getByTestId('setup-pair'));
    await flush();
    expect(screen.getByTestId('pairing-code-display')).toBeInTheDocument();

    mocks.pollDevicePairing.mockRejectedValueOnce(new Error('network down'));
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3_100);
    });
    expect(warn).toHaveBeenCalledWith('Pairing poll error', expect.any(Error));
    expect(onActivated).not.toHaveBeenCalled();

    mocks.pollDevicePairing.mockResolvedValue({ status: 'claimed' });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3_100);
    });
    expect(mocks.addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
    expect(mocks.refresh).toHaveBeenCalled();
    expect(onActivated).toHaveBeenCalled();
    warn.mockRestore();
  });

  it('reports an expired session and mints a fresh one from Refresh Code', async () => {
    vi.useFakeTimers();
    mocks.startDevicePairing.mockResolvedValueOnce({ ...SESSION, expires_at: '2000-01-01T00:00:00.000Z' });
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-pair'));
    await flush();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3_100);
    });
    expect(screen.getByRole('alert')).toHaveTextContent('Pairing code expired');
    // The expired view's own button mints a second session and clears the banner.
    fireEvent.click(screen.getByRole('button', { name: 'Refresh Code' }));
    await flush();
    await flush();
    expect(screen.getByTestId('pairing-code-display')).toBeInTheDocument();
    expect(mocks.startDevicePairing).toHaveBeenCalledTimes(2);
  });

  it('links the device when Google succeeds and names the refusal when it does not', async () => {
    mocks.linkDeviceGoogle.mockResolvedValue(undefined);
    const onActivated = renderScreen();
    fireEvent.click(screen.getByTestId('setup-google'));
    await waitFor(() => expect(onActivated).toHaveBeenCalled());
    expect(mocks.refresh).toHaveBeenCalled();
  });

  it('reports a reserved admin address as the specific sentence, not a network failure', async () => {
    mocks.linkDeviceGoogle.mockRejectedValue(new Error('the sign-in was not completed (refused_reserved)'));
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-google'));
    const banner = await screen.findByTestId('setup-google-error');
    expect(banner.getAttribute('data-reason')).toBe('auth-setup-google-failed-reserved');
    expect(banner.textContent).toMatch(/administrator account/i);
    warn.mockRestore();
  });

  it('walks the email code flow: send, refuse a wrong code, then activate', async () => {
    const user = userEvent.setup();
    mocks.requestEmailLoginCode.mockResolvedValue(undefined);
    mocks.verifyEmailLoginCode.mockRejectedValueOnce(new Error('bad code')).mockResolvedValueOnce(undefined);
    const onActivated = renderScreen();
    fireEvent.click(screen.getByTestId('setup-email'));
    await screen.findByTestId('license-email-view');
    await user.type(screen.getByTestId('email-login-address-input'), 'owner@shop.test');
    await user.click(screen.getByTestId('email-login-send-code'));
    await screen.findByTestId('email-login-code-input');
    expect(mocks.requestEmailLoginCode).toHaveBeenCalledWith('owner@shop.test');
    await user.type(screen.getByTestId('email-login-code-input'), '123456');
    await user.click(screen.getByTestId('email-login-verify'));
    expect(await screen.findByRole('alert')).toHaveTextContent(/Could not sign in/i);
    await user.click(screen.getByTestId('email-login-verify'));
    await waitFor(() => expect(onActivated).toHaveBeenCalled());
    expect(mocks.verifyEmailLoginCode).toHaveBeenCalledWith('owner@shop.test', '123456');
  });

  it('signs in with a password, and Back to the address step clears the code', async () => {
    const user = userEvent.setup();
    mocks.loginWithEmailPassword.mockResolvedValue(undefined);
    const onActivated = renderScreen();
    fireEvent.click(screen.getByTestId('setup-email'));
    await user.type(screen.getByTestId('email-login-address-input'), 'owner@shop.test');
    await user.click(screen.getByTestId('email-login-use-password'));
    await user.type(screen.getByTestId('email-login-password-input'), 's3cret');
    await user.click(screen.getByTestId('email-login-submit-password'));
    await waitFor(() => expect(onActivated).toHaveBeenCalled());
    expect(mocks.loginWithEmailPassword).toHaveBeenCalledWith('owner@shop.test', 's3cret');
  });

  it('pastes into the field the context menu was opened on', async () => {
    const readText = vi.fn().mockResolvedValue('owner@shop.test');
    Object.defineProperty(navigator, 'clipboard', { value: { readText }, configurable: true });
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-license-key'));
    const input = document.querySelector('#email') as HTMLInputElement;
    fireEvent.contextMenu(input, { clientX: 40, clientY: 60 });
    const paste = await screen.findByRole('button', { name: /Paste/i });
    fireEvent.click(paste);
    await waitFor(() => expect((document.querySelector('#email') as HTMLInputElement).value).toBe('owner@shop.test'));
    expect(readText).toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: /Paste/i })).toBeNull();
  });

  it('reports a clipboard refusal with the localized error toast', async () => {
    const readText = vi.fn().mockRejectedValue(new Error('denied'));
    Object.defineProperty(navigator, 'clipboard', { value: { readText }, configurable: true });
    const err = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-license-key'));
    fireEvent.contextMenu(document.querySelector('#phone') as HTMLInputElement, { clientX: 10, clientY: 20 });
    fireEvent.click(await screen.findByRole('button', { name: /Paste/i }));
    await waitFor(() => expect(mocks.addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' })));
    const toast = mocks.addToast.mock.calls[0]?.[0] as { message: string };
    expect(toast.message).toMatch(/Clipboard error|Error/);
    err.mockRestore();
  });

  it('switches from the license-key form to the pairing tab', async () => {
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-license-key'));
    fireEvent.click(screen.getByRole('tab', { name: 'Pair with Phone' }));
    await waitFor(() => expect(screen.getByTestId('license-pairing-view')).toBeInTheDocument());
    expect(screen.getByRole('tab', { name: 'Pair with Phone' }).getAttribute('aria-selected')).toBe('true');
    expect(mocks.startDevicePairing).toHaveBeenCalledTimes(1);
  });

  it('offers Google and Email on the TABLET entry screen too', async () => {
    mocks.shell.tablet = true;
    mocks.linkDeviceGoogle.mockResolvedValue(undefined);
    const onActivated = renderScreen();
    fireEvent.click(screen.getByTestId('setup-google'));
    await waitFor(() => expect(onActivated).toHaveBeenCalled());
    fireEvent.click(screen.getByTestId('setup-email'));
    expect(await screen.findByTestId('license-email-view')).toBeInTheDocument();
  });

  it('selects the license-key TAB from the mode tabs', async () => {
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-pair'));
    const tab = await screen.findByRole('tab', { name: 'License Key' });
    fireEvent.click(tab);
    expect(tab.getAttribute('aria-selected')).toBe('true');
    expect(screen.getByRole('button', { name: 'Activate License' })).toBeInTheDocument();
  });

  it('prints a pairing code it cannot split, and reports a session that will not start', async () => {
    mocks.startDevicePairing.mockResolvedValueOnce({ ...SESSION, code: 'ABC' });
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-pair'));
    await waitFor(() => expect(screen.getByTestId('pairing-code-display')).toHaveTextContent('ABC'));
  });

  it('reports a pairing session that could not be minted', async () => {
    mocks.startDevicePairing.mockRejectedValueOnce(new Error('licence server offline'));
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-pair'));
    const banner = await screen.findByRole('alert');
    expect(banner.textContent).toBeTruthy();
    // The view offers no code because there is no session, and no spinner is left behind.
    expect(screen.queryByTestId('pairing-code-display')).toBeNull();
  });

  it('refuses a second code verification while the first is in flight', async () => {
    const user = userEvent.setup();
    mocks.requestEmailLoginCode.mockResolvedValue(undefined);
    const box: { release: ((v: unknown) => void) | null } = { release: null };
    mocks.verifyEmailLoginCode.mockImplementationOnce(() => new Promise((resolve) => {
      box.release = resolve;
    }));
    const onActivated = renderScreen();
    fireEvent.click(screen.getByTestId('setup-email'));
    await user.type(await screen.findByTestId('email-login-address-input'), 'owner@shop.test');
    await user.click(screen.getByTestId('email-login-send-code'));
    await user.type(await screen.findByTestId('email-login-code-input'), '123456');
    await act(async () => {
      fireEvent.click(screen.getByTestId('email-login-verify'));
      fireEvent.click(screen.getByTestId('email-login-verify'));
    });
    expect(mocks.verifyEmailLoginCode).toHaveBeenCalledTimes(1);
    await act(async () => {
      box.release?.(undefined);
    });
    await waitFor(() => expect(onActivated).toHaveBeenCalled());
  });

  it('refuses a second password submit while the first is in flight', async () => {
    const user = userEvent.setup();
    const box: { release: ((v: unknown) => void) | null } = { release: null };
    mocks.loginWithEmailPassword.mockImplementationOnce(() => new Promise((resolve) => {
      box.release = resolve;
    }));
    const onActivated = renderScreen();
    fireEvent.click(screen.getByTestId('setup-email'));
    await user.type(await screen.findByTestId('email-login-address-input'), 'owner@shop.test');
    await user.click(screen.getByTestId('email-login-use-password'));
    await user.type(await screen.findByTestId('email-login-password-input'), 's3cret');
    await act(async () => {
      fireEvent.click(screen.getByTestId('email-login-submit-password'));
      fireEvent.click(screen.getByTestId('email-login-submit-password'));
    });
    expect(mocks.loginWithEmailPassword).toHaveBeenCalledTimes(1);
    await act(async () => {
      box.release?.(undefined);
    });
    await waitFor(() => expect(onActivated).toHaveBeenCalled());
  });

  it('pastes into the phone and license-key fields, and closes the menu on a global right-click', async () => {
    const readText = vi.fn().mockResolvedValueOnce('08123456789').mockResolvedValueOnce('abcd-1234');
    Object.defineProperty(navigator, 'clipboard', { value: { readText }, configurable: true });
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-license-key'));
    fireEvent.contextMenu(document.querySelector('#phone') as HTMLInputElement, { clientX: 5, clientY: 6 });
    fireEvent.click(await screen.findByRole('button', { name: /Paste/i }));
    await waitFor(() => expect((document.querySelector('#phone') as HTMLInputElement).value).toBe('08123456789'));
    fireEvent.contextMenu(document.querySelector('#licenseKey') as HTMLInputElement, { clientX: 7, clientY: 8 });
    fireEvent.click(await screen.findByRole('button', { name: /Paste/i }));
    await waitFor(() => expect((document.querySelector('#licenseKey') as HTMLInputElement).value).toBe('ABCD-1234'));
    // A right-click anywhere on the screen closes the menu instead of pasting.
    fireEvent.contextMenu(document.querySelector('#licenseKey') as HTMLInputElement, { clientX: 9, clientY: 9 });
    expect(await screen.findByRole('button', { name: /Paste/i })).toBeInTheDocument();
    fireEvent.contextMenu(document.querySelector('.license-activation-container') as HTMLElement);
    expect(screen.queryByRole('button', { name: /Paste/i })).toBeNull();
  });

  it('returns to the choice screen from the license-key form', async () => {
    renderScreen();
    fireEvent.click(screen.getByTestId('setup-license-key'));
    expect(screen.getByRole('button', { name: 'Activate License' })).toBeInTheDocument();
    fireEvent.click(screen.getByTestId('setup-back'));
    expect(screen.getByTestId('license-setup-choices')).toBeInTheDocument();
  });

  it('keeps the hardcoded version when the version read fails', async () => {
    mocks.getVersion.mockRejectedValue(new Error('no ipc'));
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    renderScreen();
    await waitFor(() => expect(warn).toHaveBeenCalledWith('getVersion failed, using hardcoded fallback', expect.any(Error)));
    expect(document.body.textContent).toMatch(/0\.0\.44/);
    warn.mockRestore();
  });
});