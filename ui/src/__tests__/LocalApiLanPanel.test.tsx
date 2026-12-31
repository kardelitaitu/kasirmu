// ── LocalApiLanPanel load/refresh failure tests ────────────────────
//
// A failed or denied status refresh is NOT the last snapshot: the
// panel must not keep presenting a stale enabled/running state, base
// URL, fingerprint or exported PEM, nor editable controls acting on
// unverified state (the LocalApiSection precedent, 46ef28980). The
// API client is mocked; the Rust doors are covered backend-side.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import type { ReactNode, ReactElement } from 'react';
import LocalApiLanPanel from '@/features/settings/sections/LocalApiLanPanel';
import type { LocalApiLanStatusDto } from '@/api/localApi';

const apiMocks = vi.hoisted(() => ({
  getLocalApiLanStatusScoped: vi.fn(),
  updateLocalApiLanConfigScoped: vi.fn(),
  rotateLocalApiLanIdentityScoped: vi.fn(),
  exportLocalApiLanCertScoped: vi.fn(),
}));
vi.mock('@/api/localApi', () => apiMocks);

const shellBox = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => shellBox.tablet }));

const addToast = vi.hoisted(() => vi.fn());
vi.mock('@/components/Toast', () => ({ useToast: () => ({ addToast }) }));

vi.mock('@/components/Button', () => ({
  Button: ({
    children, onClick, disabled, variant, loading, ...rest
  }: {
    children: ReactNode; onClick?: () => void; disabled?: boolean;
    variant?: string; loading?: boolean; [key: string]: unknown;
  }) => (
    <button
      onClick={onClick}
      disabled={disabled || loading}
      data-variant={variant}
      data-loading={loading ? 'true' : 'false'}
      aria-label={typeof rest['aria-label'] === 'string' ? rest['aria-label'] : undefined}
    >
      {loading ? 'Loading…' : children}
    </button>
  ),
}));

// Fluent stub: dictionary echo with {var} substitution (the
// LocalApiSection / LocalApiWebhooksPanel precedent). Values mirror
// shared-ui/locales/settings.ftl + shared.ftl.
const STRINGS: Record<string, string> = {
  'settings-local-api-lan-title': 'LAN access',
  'settings-local-api-lan-intro': 'Keys only on the shop network. Tokens are never accepted here.',
  'settings-local-api-lan-enabled': 'Enable LAN access',
  'settings-local-api-lan-bind': 'LAN address',
  'settings-local-api-lan-bind-hint': 'The private IP address of this machine on the shop network.',
  'settings-local-api-lan-suggested': 'Suggested address: {bind}',
  'settings-local-api-lan-use-suggested': 'Use suggested address',
  'settings-local-api-lan-bind-required': 'Enter the LAN address, or confirm the suggested address, before enabling LAN access.',
  'settings-local-api-lan-port': 'LAN port',
  'settings-local-api-lan-save': 'Save LAN settings',
  'settings-local-api-lan-saved': 'LAN settings saved.',
  'settings-local-api-lan-save-failed': 'Could not save the LAN settings.',
  'settings-local-api-lan-load-failed': 'Could not load the LAN status.',
  'settings-local-api-lan-not-running': 'LAN access is on but not running: {error}',
  'settings-local-api-lan-not-running-remedy': 'If this machine got a new address from the router, update the LAN address above and save.',
  'settings-local-api-lan-fingerprint': 'Certificate fingerprint',
  'settings-local-api-lan-copy-fingerprint': 'Copy fingerprint',
  'settings-local-api-lan-fingerprint-copied': 'Fingerprint copied.',
  'settings-local-api-lan-cert-expires': 'Certificate expires {date}',
  'settings-local-api-lan-expiry-warning-90': 'The LAN certificate expires within 90 days. Rotate it soon.',
  'settings-local-api-lan-expiry-warning-30': 'The LAN certificate expires within 30 days. Rotate it now.',
  'settings-local-api-lan-expiry-expired': 'The LAN certificate has expired. Rotate it to restart LAN access.',
  'settings-local-api-lan-identity-error': 'The LAN certificate could not be loaded: {error}',
  'settings-local-api-lan-identity-remedy': 'Rotate the certificate below to create a new one; LAN clients will need to pair again.',
  'settings-local-api-lan-cert-export': 'Show certificate (PEM)',
  'settings-local-api-lan-cert-copy': 'Copy PEM',
  'settings-local-api-lan-cert-copied': 'Certificate PEM copied.',
  'settings-local-api-lan-cert-download': 'Download PEM',
  'settings-local-api-lan-cert-failed': 'Could not export the LAN certificate.',
  'settings-local-api-lan-rotate': 'Rotate certificate',
  'settings-local-api-lan-rotate-warning': 'Rotating creates a new certificate. Every LAN client must pair again with the new fingerprint or PEM.',
  'settings-local-api-lan-rotate-confirm': 'Confirm rotate certificate',
  'settings-local-api-lan-rotate-cancel': 'Cancel',
  'settings-local-api-lan-rotate-done': 'LAN certificate rotated.',
  'settings-local-api-lan-rotate-failed': 'Could not rotate the LAN certificate.',
  'settings-local-api-lan-tier-free': 'LAN access needs a paid plan.',
  'settings-local-api-lan-tier-readonly': 'Your plan includes LAN reads. LAN writes need the Pro plan or above.',
  'settings-local-api-lan-firewall-title': 'If clients cannot connect',
  'settings-local-api-lan-firewall-windows': 'Windows: allow this app on private networks in the firewall prompt.',
  'settings-local-api-lan-firewall-macos': 'macOS: allow Local Network access for this app in system settings.',
  'settings-local-api-lan-firewall-linux': 'Linux: no prompt is expected; check your firewall allows the LAN port.',
  'settings-local-api-lan-discovery-enabled': 'Advertise on the shop network (discovery)',
  'settings-local-api-lan-discovery-hint': 'Broadcasts only the service name and a short fingerprint prefix so integrations can find this register. It never broadcasts the store name, and discovery is not authentication — clients still need a named API key and must verify the full fingerprint. This is separate from LAN access: it advertises only while LAN access is running.',
  'settings-local-api-lan-discovery-running': 'Discovery is advertising on the shop network.',
  'settings-local-api-lan-discovery-not-advertising': 'Discovery is on but not advertising: it advertises only while LAN access is running.',
  'settings-local-api-lan-discovery-error': 'Discovery could not advertise: {error}. LAN access itself is unaffected.',
  'settings-local-api-copy-url': 'Copy URL',
  'permission-denied-title': 'Access Denied',
  'settings-retry': 'Retry',
  'pos-toast-auth-required': 'Please sign in again to continue',
  'settings-local-api-port-invalid': 'Port must be between 1024 and 65535.',
};

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string, vars?: Record<string, string | number>) => {
    let result = STRINGS[id] ?? id;
    if (vars) {
      for (const [key, val] of Object.entries(vars)) {
        result = result.replace(`{${key}}`, String(val));
      }
    }
    return result;
  },
  reportError: () => undefined,
  getBundle: () => null,
  getChildren: (str: string) => str,
};

// skipcq: JS-0067 -- ES module scope, not the global scope
function Wrapper({ children }: { children: ReactNode }) {
  return (
    <LocalizationProvider l10n={testL10n as unknown as React.ComponentProps<typeof LocalizationProvider>['l10n']}>
      {children}
    </LocalizationProvider>
  );
}

const LAN_FINGERPRINT = 'AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99';
const LAN_OFF: LocalApiLanStatusDto = {
  enabled: false, running: false, discoveryEnabled: false,
  discoveryRunning: false, discoveryError: null, bind: null, port: 3100,
  suggestedBind: '192.168.1.50', baseUrl: null, storeId: 'default',
  fingerprint: null, fingerprintSha256: null, certExpiresAt: null,
  certExpiryState: 'none', identityError: null, lastError: null,
  tier: 'pro', tierAccess: 'read_write', tierRefusal: null,
};
const LAN_RUNNING: LocalApiLanStatusDto = {
  ...LAN_OFF, enabled: true, running: true, bind: '192.168.1.50',
  baseUrl: 'https://192.168.1.50:3100/api/v1',
  fingerprint: LAN_FINGERPRINT, fingerprintSha256: 'aabbcc',
  certExpiresAt: '2031-01-01T00:00:00Z', certExpiryState: 'ok',
};

function renderPanel() {
  return render(
    <Wrapper>
      <LocalApiLanPanel sessionToken="test-token" onCopy={vi.fn()} />
    </Wrapper>,
  );
}

beforeEach(() => {
  shellBox.tablet = false;
  apiMocks.getLocalApiLanStatusScoped.mockResolvedValue(LAN_OFF);
  apiMocks.updateLocalApiLanConfigScoped.mockResolvedValue(LAN_RUNNING);
  apiMocks.rotateLocalApiLanIdentityScoped.mockResolvedValue(LAN_RUNNING);
  apiMocks.exportLocalApiLanCertScoped.mockResolvedValue({
    certPem: '-----BEGIN CERTIFICATE-----\nMOCK\n-----END CERTIFICATE-----\n',
    fingerprint: LAN_FINGERPRINT, fingerprintSha256: 'aabbcc',
    certExpiresAt: '2031-01-01T00:00:00Z',
  });
});

afterEach(() => {
  vi.resetAllMocks() // drain any unconsumed Once queue between tests;
});

describe('LocalApiLanPanel load failure', () => {
  it('a denied refresh drops the stale running state, fingerprint and PEM; retry recovers', async () => {
    apiMocks.getLocalApiLanStatusScoped
      .mockResolvedValueOnce(LAN_RUNNING) // initial load
      .mockResolvedValueOnce(LAN_RUNNING) // refresh after cert export
      .mockRejectedValueOnce({
        kind: 'permissionDenied',
        message: 'served store is not your store (internal detail)',
      }) // refresh after the failed save below
      .mockResolvedValueOnce(LAN_RUNNING); // retry
    apiMocks.updateLocalApiLanConfigScoped.mockRejectedValueOnce(new Error('boom'));
    renderPanel();
    expect(await screen.findByTestId('local-api-lan-status-row')).toHaveTextContent(
      'https://192.168.1.50:3100/api/v1',
    );
    expect(screen.getByTestId('local-api-lan-fingerprint')).toHaveTextContent(LAN_FINGERPRINT);
    // Export the PEM so a stale pairing artifact is on screen too.
    fireEvent.click(screen.getByRole('button', { name: 'Show certificate (PEM)' }));
    expect(await screen.findByTestId('local-api-lan-cert-pem')).toBeInTheDocument();

    // Toggling off fails and its refetch is denied: nothing from the
    // previously running snapshot may keep presenting as current.
    fireEvent.click(screen.getByRole('switch', { name: /enable lan access/i }));
    expect(await screen.findByTestId('local-api-lan-load-failed')).toHaveTextContent(
      'Access Denied',
    );
    expect(screen.queryByText(/internal detail/)).toBeNull();
    expect(screen.queryByTestId('local-api-lan-status-row')).toBeNull();
    expect(screen.queryByTestId('local-api-lan-fingerprint')).toBeNull();
    expect(screen.queryByTestId('local-api-lan-cert-pem')).toBeNull();
    expect(screen.queryByRole('switch', { name: /enable lan access/i })).toBeNull();
    expect(screen.queryByLabelText('LAN address')).toBeNull();
    expect(screen.queryByLabelText('LAN port')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Rotate certificate' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Show certificate (PEM)' })).toBeNull();

    // Retry re-reads status; once the door answers, controls return
    // (the dropped PEM does not — it must be exported again).
    fireEvent.click(screen.getByRole('button', { name: /retry — lan access/i }));
    await waitFor(() => expect(screen.queryByTestId('local-api-lan-load-failed')).toBeNull());
    expect(screen.getByTestId('local-api-lan-fingerprint')).toHaveTextContent(LAN_FINGERPRINT);
    expect(screen.queryByTestId('local-api-lan-cert-pem')).toBeNull();
    const toggle = screen.getByRole('switch', { name: /enable lan access/i }) as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    expect(toggle.disabled).toBe(false);
  });

  it('a missing status answer is a failed load, not a disabled LAN', async () => {
    apiMocks.getLocalApiLanStatusScoped
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce(LAN_OFF);
    renderPanel();
    expect(await screen.findByTestId('local-api-lan-load-failed')).toHaveTextContent(
      'Could not load the LAN status.',
    );
    expect(screen.queryByRole('switch', { name: /enable lan access/i })).toBeNull();
    expect(screen.queryByTestId('local-api-lan-suggestion')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /retry — lan access/i }));
    await waitFor(() => expect(screen.queryByTestId('local-api-lan-load-failed')).toBeNull());
    const toggle = screen.getByRole('switch', { name: /enable lan access/i }) as HTMLInputElement;
    expect(toggle.checked).toBe(false);
  });

  it('a generic load failure keeps the generic copy and offers no controls', async () => {
    apiMocks.getLocalApiLanStatusScoped.mockRejectedValue(new Error('boom internals'));
    renderPanel();
    expect(await screen.findByTestId('local-api-lan-load-failed')).toHaveTextContent(
      'Could not load the LAN status.',
    );
    expect(screen.queryByText(/boom internals/)).toBeNull();
    expect(screen.queryByRole('switch', { name: /enable lan access/i })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Rotate certificate' })).toBeNull();
  });
});

describe('LocalApiLanPanel discovery (ADR-88 slice 7)', () => {
  it('discovery toggle is independent: intent-only while LAN off, LAN enable does not flip it', async () => {
    apiMocks.updateLocalApiLanConfigScoped.mockResolvedValueOnce({
      ...LAN_OFF, discoveryEnabled: true,
    });
    renderPanel();
    const discovery = await screen.findByRole('switch', { name: /advertise on the shop network/i }) as HTMLInputElement;
    expect(discovery.checked).toBe(false);
    expect(discovery.disabled).toBe(false);
    expect(screen.getByTestId('local-api-lan-panel')).toHaveTextContent(/service name and a short fingerprint prefix/);
    expect(screen.getByTestId('local-api-lan-panel')).toHaveTextContent(/never broadcasts the store name/);
    expect(screen.getByTestId('local-api-lan-panel')).toHaveTextContent(/discovery is not authentication/);
    expect(screen.queryByTestId('local-api-lan-discovery-not-advertising')).toBeNull();

    // Setting discovery while LAN is off saves intent only, against
    // the persisted bind/port — an unsaved draft neither rides
    // along nor is reset by the save.
    fireEvent.change(screen.getByLabelText('LAN address'), { target: { value: '10.0.0.9' } });
    fireEvent.click(discovery);
    await waitFor(() =>
      expect(apiMocks.updateLocalApiLanConfigScoped).toHaveBeenCalledWith('test-token', {
        enabled: false, bind: null, port: 3100, discoveryEnabled: true,
      }),
    );
    expect(await screen.findByTestId('local-api-lan-discovery-not-advertising'))
      .toHaveTextContent(/only while LAN access is running/);
    expect(screen.queryByTestId('local-api-lan-discovery-running')).toBeNull();
    expect((screen.getByRole('switch', { name: /advertise on the shop network/i }) as HTMLInputElement).checked).toBe(true);
    expect((screen.getByRole('switch', { name: /enable lan access/i }) as HTMLInputElement).checked).toBe(false);
    expect((screen.getByLabelText('LAN address') as HTMLInputElement).value).toBe('10.0.0.9');

    // Enabling LAN passes null (keep persisted discovery), never a flip.
    apiMocks.updateLocalApiLanConfigScoped.mockResolvedValueOnce(LAN_RUNNING);
    fireEvent.click(screen.getByRole('button', { name: 'Use suggested address' }));
    fireEvent.click(screen.getByRole('switch', { name: /enable lan access/i }));
    await waitFor(() =>
      expect(apiMocks.updateLocalApiLanConfigScoped).toHaveBeenLastCalledWith('test-token', {
        enabled: true, bind: '192.168.1.50', port: 3100, discoveryEnabled: null,
      }),
    );
    expect(await screen.findByTestId('local-api-lan-status-row')).toBeInTheDocument();
    expect((screen.getByRole('switch', { name: /advertise on the shop network/i }) as HTMLInputElement).checked).toBe(false);
  });

  it('shows the advertising indicator only from discoveryRunning', async () => {
    apiMocks.getLocalApiLanStatusScoped.mockResolvedValue({
      ...LAN_RUNNING, discoveryEnabled: true, discoveryRunning: true,
    });
    renderPanel();
    expect(await screen.findByTestId('local-api-lan-discovery-running'))
      .toHaveTextContent('Discovery is advertising on the shop network.');
    expect(screen.queryByTestId('local-api-lan-discovery-not-advertising')).toBeNull();
    expect(screen.queryByTestId('local-api-lan-discovery-error')).toBeNull();
  });

  it('discoveryError renders non-fatally beside the running LAN status', async () => {
    apiMocks.getLocalApiLanStatusScoped.mockResolvedValue({
      ...LAN_RUNNING, discoveryEnabled: true, discoveryRunning: false,
      discoveryError: 'mDNS registration refused',
    });
    renderPanel();
    const box = await screen.findByTestId('local-api-lan-discovery-error');
    expect(box).toHaveTextContent(/mDNS registration refused/);
    expect(box).toHaveTextContent(/LAN access itself is unaffected/);
    expect(box.getAttribute('role')).not.toBe('alert');
    expect(screen.getByTestId('local-api-lan-status-row')).toBeInTheDocument();
    expect(screen.queryByTestId('local-api-lan-discovery-running')).toBeNull();
    expect(screen.queryByTestId('local-api-lan-discovery-not-advertising')).toBeNull();
    const lan = screen.getByRole('switch', { name: /enable lan access/i }) as HTMLInputElement;
    expect(lan.checked).toBe(true);
    expect(lan.disabled).toBe(false);
  });
});
