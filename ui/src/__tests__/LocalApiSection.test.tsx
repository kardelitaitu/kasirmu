// ── LocalApiSection tests ──────────────────────────────────────────
//
// Covers: status fetch on mount (stopped vs running), enable/disable
// toggle wiring, port validation + apply, token minting display, and
// toast feedback on failures. The API client is mocked; the Rust side
// is covered by local_api_tests.rs.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, render, screen, fireEvent, waitFor } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import type { ReactNode, ReactElement } from 'react';
import LocalApiSection from '@/features/settings/sections/LocalApiSection';
import type { LocalApiStatusDto, LocalApiLanStatusDto } from '@/api/localApi';

// ── API + context mocks ────────────────────────────────────────────

const localApiMocks = vi.hoisted(() => ({
  getLocalApiStatusScoped: vi.fn(),
  setLocalApiEnabledScoped: vi.fn(),
  setLocalApiPortScoped: vi.fn(),
  setLocalApiStoreScoped: vi.fn(),
  rotateLocalApiSecretScoped: vi.fn(),
  mintLocalApiTokenScoped: vi.fn(),
  createLocalApiKeyScoped: vi.fn(),
  listLocalApiKeysScoped: vi.fn(),
  revokeLocalApiKeyScoped: vi.fn(),
  revokeAllLocalApiKeysScoped: vi.fn(),
  getLocalApiLanStatusScoped: vi.fn(),
  updateLocalApiLanConfigScoped: vi.fn(),
  rotateLocalApiLanIdentityScoped: vi.fn(),
  exportLocalApiLanCertScoped: vi.fn(),
  createLocalApiWebhookScoped: vi.fn(),
  listLocalApiWebhooksScoped: vi.fn(),
  updateLocalApiWebhookScoped: vi.fn(),
  setLocalApiWebhookActiveScoped: vi.fn(),
  rotateLocalApiWebhookSecretScoped: vi.fn(),
  deleteLocalApiWebhookScoped: vi.fn(),
  pingLocalApiWebhookScoped: vi.fn(),
  listLocalApiWebhookDeliveriesScoped: vi.fn(),
  requeueLocalApiWebhookDeliveryScoped: vi.fn(),
}));
vi.mock('@/api/localApi', () => localApiMocks);

const storesApi = vi.hoisted(() => ({
  listLocationsScoped: vi.fn(),
}));

const wsBox = vi.hoisted(() => ({ token: 'test-token' as string | null }));

const shellBox = vi.hoisted(() => ({ tablet: false }));

vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => shellBox.tablet }));
vi.mock('@/api/locations', () => storesApi);

const addToast = vi.hoisted(() => vi.fn());
vi.mock('@/components/Toast', () => ({ useToast: () => ({ addToast }) }));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsBox.token }),
}));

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

vi.mock('@/components/Card', () => ({
  Card: ({ children, header }: { children: ReactNode; header?: ReactNode }) => (
    <div className="card">{header}{children}</div>
  ),
}));

// ── Fluent test l10n ───────────────────────────────────────────────

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string, vars?: Record<string, string | number>) => {
    const defaults: Record<string, string> = {
      'settings-section-local-api': 'Local API',
      'settings-local-api-intro': 'Run your own scripts.',
      'settings-local-api-enabled': 'Enable Local API',
      'settings-local-api-port': 'Port',
      'settings-local-api-port-apply': 'Apply',
      'settings-local-api-port-invalid': 'Port must be between 1024 and 65535.',
      'settings-local-api-port-applied': 'Port updated.',
      'settings-local-api-port-failed': 'Could not change the port.',
      'settings-local-api-store': 'Served store',
      'settings-local-api-store-primary': 'primary',
      'settings-local-api-store-hint': 'Scripts see exactly one store.',
      'settings-local-api-store-changed': 'Now serving the selected store.',
      'settings-local-api-store-failed': 'Could not switch the served store.',
      'settings-local-api-start-failed': 'Could not start the local API server.',
      'settings-local-api-toggle-failed': 'Could not change the Local API setting.',
      'settings-local-api-stopped': 'The local API is stopped.',
      'settings-local-api-token-label': 'Script name',
      'settings-local-api-token-label-placeholder': 'my-integration',
      'settings-local-api-generate': 'Generate Token',
      'settings-local-api-token': 'API token',
      'settings-local-api-token-hint': 'Tokens last at most 24 hours and are limited to the access you choose.',
      'settings-local-api-token-expires': 'Expires {expires}',
      'settings-local-api-copy-url': 'Copy URL',
      'settings-local-api-copy-token': 'Copy',
      'settings-local-api-url-copied': 'Base URL copied.',
      'settings-local-api-token-copied': 'Token copied.',
      'settings-local-api-copy-failed': 'Copy failed.',
      'settings-local-api-mint-failed': 'Could not generate a token.',
      'settings-local-api-rotate': 'Rotate secret',
      'settings-local-api-rotate-warning': 'Rotating invalidates every minted token, revokes ALL API keys, and changes the operator key.',
      'settings-local-api-rotate-confirm': 'Confirm rotate',
      'settings-local-api-rotate-cancel': 'Cancel',
      'settings-local-api-rotate-done': 'Signing secret rotated.',
      'settings-local-api-rotate-failed': 'Could not rotate the signing secret.',
      'settings-local-api-token-preset': 'Token access',
      'settings-local-api-token-full-access': 'Full access',
      'settings-local-api-token-full-access-warning': 'Full access can read and write everything on this machine. Prefer a scoped preset or an API key.',
      'settings-local-api-token-full-access-ack': 'I understand this token can read and write everything on this machine.',
      'settings-local-api-secret-shown-once': 'Copy this secret now — it is shown only once and cannot be shown again.',
      'settings-local-api-secret-dismiss': 'Dismiss',
      'settings-local-api-rotate-done-keys': 'Signing secret rotated. {count} API keys were revoked.',
      'settings-local-api-keys-title': 'API keys',
      'settings-local-api-keys-intro': 'Named keys for integrations.',
      'settings-local-api-keys-store': 'Keys for {store}',
      'settings-local-api-keys-empty': 'No API keys for this store yet.',
      'settings-local-api-keys-load-failed': 'Could not load API keys.',
      'settings-local-api-keys-name': 'Key name',
      'settings-local-api-keys-name-placeholder': 'accounting-export',
      'settings-local-api-keys-preset': 'Access preset',
      'settings-local-api-keys-preset-choose': 'Choose a preset…',
      'settings-local-api-keys-expiry': 'Expires',
      'settings-local-api-keys-expiry-90': 'After 90 days',
      'settings-local-api-keys-expiry-365': 'After 365 days',
      'settings-local-api-keys-expiry-never': 'Never expires',
      'settings-local-api-keys-expiry-never-warning': 'A key that never expires stays valid until you revoke it.',
      'settings-local-api-keys-create': 'Create API key',
      'settings-local-api-keys-create-failed': 'Could not create the API key.',
      'settings-local-api-keys-copy': 'Copy key',
      'settings-local-api-keys-copied': 'API key copied.',
      'settings-local-api-keys-revoke': 'Revoke',
      'settings-local-api-keys-revoke-warning': 'Revoke this key? Integrations using it will stop working immediately.',
      'settings-local-api-keys-revoke-confirm': 'Confirm revoke',
      'settings-local-api-keys-cancel': 'Cancel',
      'settings-local-api-keys-revoked': 'Revoked',
      'settings-local-api-keys-revoke-done': 'API key revoked.',
      'settings-local-api-keys-revoke-failed': 'Could not revoke the API key.',
      'settings-local-api-keys-revoke-all': 'Revoke all keys',
      'settings-local-api-keys-revoke-all-warning': 'Revoke every live API key for this store?',
      'settings-local-api-keys-revoke-all-confirm': 'Confirm revoke all',
      'settings-local-api-keys-revoke-all-done': '{count} API keys revoked.',
      'settings-local-api-keys-revoke-all-failed': 'Could not revoke all API keys.',
      'settings-local-api-keys-created': 'Created {date}',
      'settings-local-api-keys-expires': 'Expires {date}',
      'settings-local-api-keys-last-used': 'Last used {date}',
      'settings-local-api-keys-never-used': 'Never used',
      'settings-local-api-preset-accounting': 'Accounting',
      'settings-local-api-preset-accounting-desc': 'Read sales including customer references, stock and reports.',
      'settings-local-api-preset-inventory-sync': 'Inventory sync',
      'settings-local-api-preset-inventory-sync-desc': 'Read products and stock, and adjust stock. Can change stock.',
      'settings-local-api-preset-catalog-sync': 'Catalog sync',
      'settings-local-api-preset-catalog-sync-desc': 'Read products, categories and reference data; create products and upload images.',
      'settings-local-api-preset-ecommerce-sync': 'E-commerce sync',
      'settings-local-api-preset-ecommerce-sync-desc': 'Read products and stock, adjust stock, create products, update sale status. Cannot read sales.',
      'settings-local-api-preset-dashboard': 'Dashboard',
      'settings-local-api-preset-dashboard-desc': 'Read products, stock, reports and analytics.',
      'settings-local-api-preset-audit': 'Audit',
      'settings-local-api-preset-audit-desc': 'Read the audit log and reports.',
      'settings-local-api-preset-terminal': 'Terminal',
      'settings-local-api-preset-terminal-desc': 'Read products, categories, reference data and plan info; upload product images.',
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
      'settings-local-api-lan-discovery-enabled': 'Advertise on the shop network (discovery)',
      'settings-local-api-lan-discovery-hint': 'Broadcasts only the service name and a short fingerprint prefix so integrations can find this register. It never broadcasts the store name, and discovery is not authentication — clients still need a named API key and must verify the full fingerprint. This is separate from LAN access: it advertises only while LAN access is running.',
      'settings-local-api-lan-discovery-running': 'Discovery is advertising on the shop network.',
      'settings-local-api-lan-discovery-not-advertising': 'Discovery is on but not advertising: it advertises only while LAN access is running.',
      'settings-local-api-lan-discovery-error': 'Discovery could not advertise: {error}. LAN access itself is unaffected.',
      'settings-local-api-lan-firewall-title': 'If clients cannot connect',
      'settings-local-api-lan-firewall-windows': 'Windows: allow this app on private networks in the firewall prompt.',
      'settings-local-api-lan-firewall-macos': 'macOS: allow Local Network access for this app in system settings.',
      'settings-local-api-lan-firewall-linux': 'Linux: no prompt is expected; check your firewall allows the LAN port.',
      'settings-local-api-webhooks-title': 'Webhooks',
      'settings-local-api-webhooks-intro': 'Send sale and refund events to your own server.',
      'settings-local-api-webhooks-store': 'Webhooks for {store}',
      'settings-local-api-webhooks-empty': 'No webhook endpoints for this store yet.',
      'settings-local-api-webhooks-tier-note': 'Webhooks need Pro or above.',
      'settings-local-api-webhooks-install-rotate-note': 'Rotating the install secret does not rotate webhook secrets.',
      'settings-local-api-webhooks-name': 'Endpoint name',
      'settings-local-api-webhooks-url': 'Destination URL',
      'settings-local-api-webhooks-class': 'Destination class',
      'settings-local-api-webhooks-class-public': 'Public HTTPS',
      'settings-local-api-webhooks-class-private': 'Private network (LAN)',
      'settings-local-api-webhooks-consent': 'Creating this endpoint sends the selected events ({class}) as a minimised summary.',
      'settings-local-api-webhooks-events': 'Events',
      'settings-local-api-webhooks-event-sale-completed': 'Sale completed (sale.completed)',
      'settings-local-api-webhooks-event-sale-voided': 'Sale voided (sale.voided)',
      'settings-local-api-webhooks-event-refund-created': 'Refund created (refund.created)',
      'settings-local-api-webhooks-create': 'Create webhook',
      'settings-local-api-webhooks-deliveries-title': 'Delivery log',
      'settings-local-api-webhooks-deliveries-empty': 'No deliveries yet.',
      'settings-local-api-webhooks-deliveries-refresh': 'Refresh deliveries',
      'toggle': 'Toggle',
      'permission-denied-title': 'Access Denied',
      'settings-load-failed': 'Failed to load settings',
      'settings-retry': 'Retry',
      // settings.ftl:997. Hole-free, so the FTL text is also this stub's brace form.
      'settings-local-api-desktop-only': 'The Local API server runs on the desktop app.',
      'pos-toast-auth-required': 'Please sign in again to continue',
      'settings-local-api-webhooks-active': 'Active',
      'settings-local-api-webhooks-active-failed': 'Could not change the webhook endpoint state.',
      'settings-local-api-webhooks-cancel': 'Cancel',
      'settings-local-api-webhooks-class-private-warning': 'Private destinations may use plain HTTP on your local network: event summaries and signatures travel unencrypted and anyone on that network can read or replay them. Prefer HTTPS where the receiver supports it.',
      'settings-local-api-webhooks-dead-letters': '{count} consecutive dead letters',
      'settings-local-api-webhooks-delete': 'Delete',
      'settings-local-api-webhooks-delete-confirm': 'Confirm delete',
      'settings-local-api-webhooks-delete-done': 'Webhook endpoint deleted.',
      'settings-local-api-webhooks-delete-failed': 'Could not delete the webhook endpoint.',
      'settings-local-api-webhooks-delete-warning': 'Delete this endpoint? Pending deliveries for it will stop and cannot be resumed.',
      'settings-local-api-webhooks-deliveries-load-failed': 'Could not load the delivery log.',
      'settings-local-api-webhooks-delivery-attempts': '{count} attempts',
      'settings-local-api-webhooks-delivery-cancelled': 'Cancelled',
      'settings-local-api-webhooks-delivery-dead-letter': 'Dead letter',
      'settings-local-api-webhooks-delivery-delivered': 'Delivered',
      'settings-local-api-webhooks-delivery-delivering': 'Delivering',
      'settings-local-api-webhooks-delivery-error': 'Last error: {code}',
      'settings-local-api-webhooks-delivery-next-retry': 'Next retry {date}',
      'settings-local-api-webhooks-delivery-pending': 'Pending',
      'settings-local-api-webhooks-edit': 'Edit',
      'settings-local-api-webhooks-last-failure': 'Last failure {date}',
      'settings-local-api-webhooks-last-success': 'Last success {date}',
      'settings-local-api-webhooks-load-failed': 'Could not load webhook endpoints.',
      'settings-local-api-webhooks-name-placeholder': 'accounting-sync',
      'settings-local-api-webhooks-never': 'never',
      'settings-local-api-webhooks-paused': 'Paused',
      'settings-local-api-webhooks-paused-http-410': 'Paused — the receiver answered 410 Gone, so this subscription was disabled. Fix the receiver, then enable it again.',
      'settings-local-api-webhooks-paused-licence': 'Paused — the licence has lapsed past its grace period. Endpoints are paused, never deleted; delivery resumes after renewal for events still inside their retry window.',
      'settings-local-api-webhooks-paused-reason': 'Paused ({reason})',
      'settings-local-api-webhooks-paused-tier': 'Paused — the current plan does not include this endpoint. It is kept, not deleted; upgrade or disable another endpoint, then enable it.',
      'settings-local-api-webhooks-ping': 'Send test ping',
      'settings-local-api-webhooks-ping-delivered': 'Test ping delivered.',
      'settings-local-api-webhooks-ping-failed': 'Could not send the test ping.',
      'settings-local-api-webhooks-ping-not-delivered': 'Test ping was not delivered ({reason}).',
      'settings-local-api-webhooks-requeue': 'Requeue',
      'settings-local-api-webhooks-requeue-done': 'Delivery requeued.',
      'settings-local-api-webhooks-requeue-failed': 'Could not requeue the delivery.',
      'settings-local-api-webhooks-rotate': 'Rotate secret',
      'settings-local-api-webhooks-rotate-confirm': 'Confirm rotate',
      'settings-local-api-webhooks-rotate-failed': 'Could not rotate the webhook secret.',
      'settings-local-api-webhooks-rotate-warning': 'Rotating replaces the signing secret immediately with no grace period: the receiver must be updated with the new secret or every delivery will fail signature checks.',
      'settings-local-api-webhooks-url-placeholder': 'https://example.com/hooks/kasirmu',
    };
    let result = defaults[id] ?? id;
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

const STOPPED: LocalApiStatusDto = {
  enabled: false,
  running: false,
  port: 3099,
  baseUrl: null,
  storeId: 'default',
};

const RUNNING: LocalApiStatusDto = {
  enabled: true,
  running: true,
  port: 3099,
  baseUrl: 'http://127.0.0.1:3099/api/v1',
  storeId: 'default',
};

const STORE_DEFAULT = {
  id: 'default', name: 'Main', address: '', tax_id: '', currency: 'USD',
  timezone: 'UTC', is_primary: true, created_at: '', updated_at: '',
};
const STORE_B = {
  id: 'store-b', name: 'Beach Club', address: '', tax_id: '', currency: 'USD',
  timezone: 'UTC', is_primary: false, created_at: '', updated_at: '',
};

const KEY_ACCOUNTING = {
  id: 'key-1', name: 'accounting-export', storeId: 'default', keyPrefix: 'kasir_ab12',
  permissions: ['sales:view', 'inventory:view', 'reports:view'],
  createdAt: '2026-01-15T10:00:00Z', expiresAt: '2027-01-15T10:00:00Z',
  revokedAt: null, lastUsedAt: '2026-02-01T10:00:00Z', createdBy: 'owner-1',
};
const KEY_CUSTOM_REVOKED = {
  id: 'key-2', name: 'legacy-thing', storeId: 'default', keyPrefix: 'kasir_cd34',
  permissions: ['products:read', 'sales:view'],
  createdAt: '2025-06-01T10:00:00Z', expiresAt: null,
  revokedAt: '2026-03-01T10:00:00Z', lastUsedAt: null, createdBy: 'owner-1',
};
const CREATED_KEY = {
  key: { ...KEY_ACCOUNTING, id: 'key-9', name: 'new-key', keyPrefix: 'kasir_zz99' },
  plaintext: 'kasir_zz99supersecretplaintext',
};


const LAN_FINGERPRINT = 'AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99';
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

beforeEach(() => {
  wsBox.token = 'test-token';
  shellBox.tablet = false;
  localApiMocks.getLocalApiStatusScoped.mockResolvedValue(STOPPED);
  localApiMocks.setLocalApiEnabledScoped.mockResolvedValue(RUNNING);
  localApiMocks.setLocalApiPortScoped.mockResolvedValue({ ...RUNNING, port: 4010 });
  localApiMocks.setLocalApiStoreScoped.mockResolvedValue({ ...RUNNING, storeId: 'store-b' });
  localApiMocks.rotateLocalApiSecretScoped.mockResolvedValue({ status: RUNNING, revokedApiKeys: 0 });
  localApiMocks.mintLocalApiTokenScoped.mockResolvedValue({
    token: 'jwt.abc.def',
    expires_at: '2026-10-01T00:00:00Z',
    token_id: 'tid-1',
  });
  storesApi.listLocationsScoped.mockResolvedValue([STORE_DEFAULT]);
  localApiMocks.listLocalApiKeysScoped.mockResolvedValue([]);
  localApiMocks.listLocalApiWebhooksScoped.mockResolvedValue([]);
  localApiMocks.listLocalApiWebhookDeliveriesScoped.mockResolvedValue([]);
  localApiMocks.createLocalApiKeyScoped.mockResolvedValue(CREATED_KEY);
  localApiMocks.revokeLocalApiKeyScoped.mockResolvedValue(true);
  localApiMocks.revokeAllLocalApiKeysScoped.mockResolvedValue(2);
  localApiMocks.getLocalApiLanStatusScoped.mockResolvedValue(LAN_OFF);
  localApiMocks.updateLocalApiLanConfigScoped.mockResolvedValue(LAN_RUNNING);
  localApiMocks.rotateLocalApiLanIdentityScoped.mockResolvedValue({
    ...LAN_RUNNING, fingerprint: '11:22:33:44',
  });
  localApiMocks.exportLocalApiLanCertScoped.mockResolvedValue({
    certPem: '-----BEGIN CERTIFICATE-----\nMOCK\n-----END CERTIFICATE-----\n',
    fingerprint: LAN_FINGERPRINT, fingerprintSha256: 'aabbcc',
    certExpiresAt: '2031-01-01T00:00:00Z',
  });
});

afterEach(() => {
  vi.clearAllMocks();
});

describe('LocalApiSection', () => {
  it('fetches status on mount and renders the stopped state', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalledWith('test-token'));
    const toggle = screen.getByRole('switch', { name: /toggle/i }) as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    expect(screen.getByTestId('local-api-stopped-hint')).toBeInTheDocument();
    expect(screen.queryByTestId('local-api-status-row')).not.toBeInTheDocument();
  });

  it('renders the running state with base URL and token controls', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    expect(screen.getByText('http://127.0.0.1:3099/api/v1')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: /toggle/i })).toBeChecked();
    expect(screen.getByText('Generate Token')).toBeInTheDocument();
  });

  it('enabling calls the scoped command and updates status', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    await waitFor(() => expect(localApiMocks.setLocalApiEnabledScoped).toHaveBeenCalledWith('test-token', true));
    // Running row appears from the command response.
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
  });

  it('toggle failure surfaces an error toast and refetches', async () => {
    localApiMocks.setLocalApiEnabledScoped.mockRejectedValueOnce(new Error('boom'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' })),
    );
    // Refetch after failure (initial + refetch).
    await waitFor(() => expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalledTimes(2));
  });

  it('applying a valid port calls the command and toasts success', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Port'), { target: { value: '4010' } });
    fireEvent.click(screen.getByText('Apply'));
    await waitFor(() => expect(localApiMocks.setLocalApiPortScoped).toHaveBeenCalledWith('test-token', 4010));
    expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
  });

  it('rejects an out-of-range port without calling the command', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Port'), { target: { value: '80' } });
    fireEvent.click(screen.getByText('Apply'));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' })),
    );
    expect(localApiMocks.setLocalApiPortScoped).not.toHaveBeenCalled();
  });

  it('mints a token and shows it with expiry', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Script name'), { target: { value: 'stock-sync' } });
    fireEvent.click(screen.getByText('Generate Token'));
    await waitFor(() =>
      expect(localApiMocks.mintLocalApiTokenScoped).toHaveBeenCalledWith('test-token', 'stock-sync', { preset: 'dashboard' }),
    );
    await waitFor(() => expect(screen.getByTestId('local-api-token-row')).toBeInTheDocument());
    expect(screen.getByDisplayValue('jwt.abc.def')).toBeInTheDocument();
    expect(screen.getByText(/2026-10-01/)).toBeInTheDocument();
  });

  it('mint failure surfaces an error toast', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    localApiMocks.mintLocalApiTokenScoped.mockRejectedValueOnce(new Error('nope'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Generate Token'));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' })),
    );
    expect(screen.queryByTestId('local-api-token-row')).not.toBeInTheDocument();
  });

  it('rotate needs an explicit confirm and clears the minted token', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    // Mint a token first so we can assert rotation drops it.
    fireEvent.click(screen.getByText('Generate Token'));
    await waitFor(() => expect(screen.getByTestId('local-api-token-row')).toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: 'Rotate secret' }));
    // Confirmation step shows the warning; nothing called yet.
    expect(screen.getByTestId('local-api-rotate-warning')).toBeInTheDocument();
    expect(localApiMocks.rotateLocalApiSecretScoped).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: 'Confirm rotate' }));
    await waitFor(() => expect(localApiMocks.rotateLocalApiSecretScoped).toHaveBeenCalledWith('test-token'));
    await waitFor(() => expect(screen.queryByTestId('local-api-token-row')).not.toBeInTheDocument());
    expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
  });

  it('rotate cancel returns to the idle row without calling the command', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-rotate-row')).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Rotate secret' }));
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(localApiMocks.rotateLocalApiSecretScoped).not.toHaveBeenCalled();
    expect(screen.queryByTestId('local-api-rotate-warning')).not.toBeInTheDocument();
  });

  it('rotate row is hidden while the API is disabled', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalled());
    expect(screen.queryByTestId('local-api-rotate-row')).not.toBeInTheDocument();
  });

  it('rotate failure surfaces an error toast and keeps the confirm step', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    localApiMocks.rotateLocalApiSecretScoped.mockRejectedValueOnce(new Error('boom'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-rotate-row')).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Rotate secret' }));
    fireEvent.click(screen.getByRole('button', { name: 'Confirm rotate' }));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' })),
    );
    expect(screen.getByTestId('local-api-rotate-warning')).toBeInTheDocument();
  });

  it('disabling clears a minted token (survives re-enable)', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    localApiMocks.setLocalApiEnabledScoped.mockResolvedValueOnce(STOPPED).mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Generate Token'));
    await waitFor(() => expect(screen.getByTestId('local-api-token-row')).toBeInTheDocument());
    // Disable → re-enable: the token row area is back, but the stale
    // token must NOT still be shown (it was cleared on disable).
    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    await waitFor(() => expect(screen.queryByTestId('local-api-status-row')).not.toBeInTheDocument());
    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    expect(screen.queryByTestId('local-api-token-row')).not.toBeInTheDocument();
  });

  it('store selector stays hidden on single-store installs', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    await waitFor(() => expect(storesApi.listLocationsScoped).toHaveBeenCalledWith('test-token'));
    expect(screen.queryByTestId('local-api-store-row')).not.toBeInTheDocument();
  });

  it('store selector appears with multiple stores and switches', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    storesApi.listLocationsScoped.mockResolvedValue([STORE_DEFAULT, STORE_B]);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-store-row')).toBeInTheDocument());
    const select = screen.getByLabelText('Served store') as HTMLSelectElement;
    expect(select.value).toBe('default');
    fireEvent.change(select, { target: { value: 'store-b' } });
    await waitFor(() =>
      expect(localApiMocks.setLocalApiStoreScoped).toHaveBeenCalledWith('test-token', 'store-b'),
    );
    expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
    // The switched status keeps the server running.
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
  });

  it('store switch failure surfaces an error toast and refetches', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    storesApi.listLocationsScoped.mockResolvedValue([STORE_DEFAULT, STORE_B]);
    localApiMocks.setLocalApiStoreScoped.mockRejectedValueOnce(new Error('boom'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-store-row')).toBeInTheDocument());
    const callsBefore = localApiMocks.getLocalApiStatusScoped.mock.calls.length;
    fireEvent.change(screen.getByLabelText('Served store'), { target: { value: 'store-b' } });
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' })),
    );
    await waitFor(() =>
      expect(localApiMocks.getLocalApiStatusScoped.mock.calls.length).toBeGreaterThan(callsBefore),
    );
  });

  it('polls status while enabled but not running', async () => {
    vi.useFakeTimers();
    try {
      localApiMocks.getLocalApiStatusScoped.mockResolvedValue({ ...RUNNING, running: false, baseUrl: null });
      render(<Wrapper><LocalApiSection /></Wrapper>);
      // act flushes the fetch resolution so the poll interval arms before
      // the fake clock advances (React 19 does not flush it for us here).
      await act(async () => { await Promise.resolve(); });
      expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalledTimes(1);
      await act(async () => { await vi.advanceTimersByTimeAsync(2000); });
      expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalledTimes(2);
      // Converged to running → polling stops.
      localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
      await act(async () => { await vi.advanceTimersByTimeAsync(2000); });
      expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalledTimes(3);
      await act(async () => { await vi.advanceTimersByTimeAsync(6000); });
      expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalledTimes(3);
    } finally {
      vi.useRealTimers();
    }
  });

  it('tells a tablet why there is nothing to configure and never reads status', async () => {
    shellBox.tablet = true;
    try {
      render(<Wrapper><LocalApiSection /></Wrapper>);
      expect(await screen.findByTestId('settings-local-api-desktop-only')).toBeInTheDocument();
      expect(screen.queryByRole('switch')).toBeNull();
      expect(localApiMocks.getLocalApiStatusScoped).not.toHaveBeenCalled();
      expect(localApiMocks.listLocalApiKeysScoped).not.toHaveBeenCalled();
      expect(screen.queryByTestId('local-api-keys-panel')).not.toBeInTheDocument();
    } finally {
      shellBox.tablet = false;
    }
  });

  it('issues no status read while there is no session', async () => {
    wsBox.token = null;
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await act(async () => {
      await Promise.resolve();
    });
    expect(localApiMocks.getLocalApiStatusScoped).not.toHaveBeenCalled();
  });

  it('warns when the setting is on but no server came up', async () => {
    localApiMocks.setLocalApiEnabledScoped.mockResolvedValue({ ...RUNNING, running: false, baseUrl: null });
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(localApiMocks.getLocalApiStatusScoped).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Could not start the local API server.', type: 'error' }),
      ),
    );
  });

  it('reports a refused port change and re-reads the status', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    localApiMocks.setLocalApiPortScoped.mockRejectedValueOnce(new Error('EADDRINUSE'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Port'), { target: { value: '4010' } });
    fireEvent.click(screen.getByText('Apply'));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Could not change the port.', type: 'error' }),
      ),
    );
    await waitFor(() => expect(localApiMocks.getLocalApiStatusScoped.mock.calls.length).toBeGreaterThan(1));
  });

  it('copies the base URL and the token, and reports a refused clipboard', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Copy URL'));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('http://127.0.0.1:3099/api/v1'));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Base URL copied.', type: 'success' }),
      ),
    );

    fireEvent.click(screen.getByText('Generate Token'));
    await waitFor(() => expect(screen.getByTestId('local-api-token-row')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Copy'));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('jwt.abc.def'));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Token copied.', type: 'success' }),
      ),
    );

    writeText.mockRejectedValueOnce(new Error('denied'));
    addToast.mockClear();
    fireEvent.click(screen.getByText('Copy'));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Copy failed.', type: 'error' }),
      ),
    );
  });

  it('selects the whole token when its field takes focus', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Generate Token'));
    const input = await screen.findByDisplayValue('jwt.abc.def');
    fireEvent.focus(input);
    expect((input as HTMLInputElement).selectionStart).toBe(0);
    expect((input as HTMLInputElement).selectionEnd).toBe('jwt.abc.def'.length);
  });

  it('every handler refuses to touch the bridge once the session has lapsed', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    storesApi.listLocationsScoped.mockResolvedValue([STORE_DEFAULT, STORE_B]);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-store-row')).toBeInTheDocument());
    wsBox.token = null;
    // One edit re-renders so every callback closes over the null token.
    fireEvent.change(screen.getByLabelText('Port'), { target: { value: '4010' } });
    addToast.mockClear();
    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    fireEvent.click(screen.getByText('Apply'));
    fireEvent.change(screen.getByLabelText('Served store'), { target: { value: 'store-b' } });
    fireEvent.click(screen.getByText('Generate Token'));
    fireEvent.click(screen.getByRole('button', { name: 'Rotate secret' }));
    fireEvent.click(screen.getByRole('button', { name: 'Confirm rotate' }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(localApiMocks.setLocalApiEnabledScoped).not.toHaveBeenCalled();
    expect(localApiMocks.setLocalApiPortScoped).not.toHaveBeenCalled();
    expect(localApiMocks.setLocalApiStoreScoped).not.toHaveBeenCalled();
    expect(localApiMocks.mintLocalApiTokenScoped).not.toHaveBeenCalled();
    expect(localApiMocks.rotateLocalApiSecretScoped).not.toHaveBeenCalled();
    expect(localApiMocks.createLocalApiKeyScoped).not.toHaveBeenCalled();
    expect(localApiMocks.revokeLocalApiKeyScoped).not.toHaveBeenCalled();
    expect(localApiMocks.revokeAllLocalApiKeysScoped).not.toHaveBeenCalled();
    expect(addToast).not.toHaveBeenCalled();
  });

  it('a missing status answer is unavailable, not a stopped server', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(undefined);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    expect(await screen.findByTestId('local-api-load-failed')).toHaveTextContent(
      'Failed to load settings',
    );
    const toggle = screen.getByRole('switch', { name: /toggle/i }) as HTMLInputElement;
    expect(toggle.disabled).toBe(true);
    expect((screen.getByLabelText('Port') as HTMLInputElement).disabled).toBe(true);
    expect(screen.queryByTestId('local-api-status-row')).toBeNull();
    expect(screen.queryByTestId('local-api-stopped-hint')).toBeNull();
    expect(screen.queryByTestId('local-api-keys-panel')).toBeNull();
  });

  it('permission-denied status shows denied, offers no lifecycle actions, and retry recovers', async () => {
    // Branch-scoped settings:read holder whose session store is not the
    // served store: the status door refuses, and so does the LAN door.
    localApiMocks.getLocalApiStatusScoped.mockRejectedValue({
      kind: 'permissionDenied',
      message: 'served store is not your store (internal detail)',
    });
    localApiMocks.getLocalApiLanStatusScoped.mockRejectedValue({
      kind: 'permissionDenied',
      message: 'served store is not your store (internal detail)',
    });
    render(<Wrapper><LocalApiSection /></Wrapper>);
    expect(await screen.findByTestId('local-api-load-failed')).toHaveTextContent('Access Denied');
    // LAN panel gates its own controls behind its failed load too.
    expect(await screen.findByTestId('local-api-lan-load-failed')).toBeInTheDocument();
    expect(screen.queryByText(/internal detail/)).toBeNull();
    expect(screen.queryByTestId('local-api-stopped-hint')).toBeNull();
    expect(screen.queryByTestId('local-api-status-row')).toBeNull();
    expect(screen.queryByTestId('local-api-keys-panel')).toBeNull();
    expect(screen.queryByText('Generate Token')).toBeNull();
    const toggle = screen.getByRole('switch', { name: /toggle/i }) as HTMLInputElement;
    expect(toggle.disabled).toBe(true);
    expect((screen.getByLabelText('Port') as HTMLInputElement).disabled).toBe(true);
    expect(localApiMocks.setLocalApiEnabledScoped).not.toHaveBeenCalled();
    expect(localApiMocks.mintLocalApiTokenScoped).not.toHaveBeenCalled();

    // Retry re-reads status; once the door answers, controls return.
    localApiMocks.getLocalApiStatusScoped.mockResolvedValueOnce(STOPPED);
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(screen.queryByTestId('local-api-load-failed')).toBeNull());
    expect(screen.getByTestId('local-api-stopped-hint')).toBeInTheDocument();
    expect(toggle.disabled).toBe(false);
  });

  it('a failed refresh drops the stale running state instead of offering mint', async () => {
    localApiMocks.getLocalApiStatusScoped
      .mockResolvedValueOnce(RUNNING)
      .mockRejectedValueOnce(new Error('boom internals'));
    localApiMocks.setLocalApiEnabledScoped.mockRejectedValueOnce(new Error('boom'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    expect(screen.getByText('Generate Token')).toBeInTheDocument();
    // Toggle fails, its refetch fails too: the previously running
    // snapshot must not keep presenting a base URL / mint / keys.
    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    expect(await screen.findByTestId('local-api-load-failed')).toHaveTextContent(
      'Failed to load settings',
    );
    expect(screen.queryByText(/boom internals/)).toBeNull();
    expect(screen.queryByTestId('local-api-status-row')).toBeNull();
    expect(screen.queryByText('Generate Token')).toBeNull();
    expect(screen.queryByTestId('local-api-keys-panel')).toBeNull();
    expect(screen.queryByTestId('local-api-stopped-hint')).toBeNull();
    const toggle = screen.getByRole('switch', { name: /toggle/i }) as HTMLInputElement;
    expect(toggle.disabled).toBe(true);
  });

  // ── API keys panel (ADR-87 slice 6) ──────────────────────────────

  it('shows the keys panel while stopped, with empty state and store name', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-keys-panel')).toBeInTheDocument());
    expect(localApiMocks.listLocalApiKeysScoped).toHaveBeenCalledWith('test-token', 'default');
    expect(screen.getByText('No API keys for this store yet.')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByText('Keys for Main')).toBeInTheDocument());
    // No live keys → no revoke-all.
    expect(screen.queryByRole('button', { name: 'Revoke all keys' })).not.toBeInTheDocument();
  });

  it('lists keys with preset summary, custom permissions, dates and revoked state', async () => {
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([KEY_ACCOUNTING, KEY_CUSTOM_REVOKED]);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByText('accounting-export')).toBeInTheDocument());
    expect(screen.getByText(/kasir_ab12…/)).toBeInTheDocument();
    // Exact preset set → preset name, not the raw permission list.
    expect(screen.getAllByTestId('local-api-key-row')[0]?.textContent).toContain('Accounting');
    expect(screen.queryByText(/sales:view, inventory:view/)).not.toBeInTheDocument();
    expect(screen.getByText(/Created 2026-01-15/)).toBeInTheDocument();
    expect(screen.getByText(/Expires 2027-01-15/)).toBeInTheDocument();
    expect(screen.getByText(/Last used 2026-02-01/)).toBeInTheDocument();
    // Custom set → raw permissions; never-expire + never-used + revoked badge.
    expect(screen.getByText('legacy-thing')).toBeInTheDocument();
    expect(screen.getByText(/products:read, sales:view/)).toBeInTheDocument();
    const revokedRow = screen.getAllByTestId('local-api-key-row')[1]?.textContent ?? '';
    expect(revokedRow).toContain('Never expires');
    expect(revokedRow).toContain('Never used');
    expect(screen.getByText('Revoked')).toBeInTheDocument();
    // Only the live key offers revoke.
    expect(screen.getAllByRole('button', { name: 'Revoke' })).toHaveLength(1);
  });

  it('keys load failure toasts generically and keeps the panel', async () => {
    localApiMocks.listLocalApiKeysScoped.mockRejectedValueOnce(new Error('db exploded internals'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Could not load API keys.', type: 'error' }),
      ),
    );
    expect(screen.getByTestId('local-api-keys-panel')).toBeInTheDocument();
    expect(screen.queryByText(/db exploded/)).not.toBeInTheDocument();
  });

  it('create requires an explicit name and preset, then shows the secret once', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-keys-panel')).toBeInTheDocument());
    const create = screen.getByRole('button', { name: 'Create API key' });
    expect(create).toBeDisabled();
    fireEvent.change(screen.getByLabelText('Key name'), { target: { value: '  new-key  ' } });
    expect(create).toBeDisabled(); // preset still unselected (ADR D9)
    fireEvent.change(screen.getByLabelText('Access preset'), { target: { value: 'accounting' } });
    // PII-bearing description is visible before creating.
    expect(screen.getByText(/customer references/)).toBeInTheDocument();
    expect(create).not.toBeDisabled();
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([CREATED_KEY.key]);
    fireEvent.click(create);
    await waitFor(() =>
      expect(localApiMocks.createLocalApiKeyScoped).toHaveBeenCalledWith('test-token', {
        name: 'new-key', storeId: 'default', preset: 'accounting', expiresInDays: 365,
      }),
    );
    const secret = await screen.findByDisplayValue('kasir_zz99supersecretplaintext');
    expect(screen.getByText(/Copy this secret now/)).toBeInTheDocument();
    expect(document.activeElement).toBe(secret);
    // List refreshed and shows prefix only.
    await waitFor(() => expect(screen.getByText(/kasir_zz99…/)).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(screen.queryByDisplayValue('kasir_zz99supersecretplaintext')).not.toBeInTheDocument();
    expect(screen.getByText(/kasir_zz99…/)).toBeInTheDocument();
  });

  it('create honours 90-day and never-expire choices, warning on never', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-keys-panel')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Key name'), { target: { value: 'k90' } });
    fireEvent.change(screen.getByLabelText('Access preset'), { target: { value: 'dashboard' } });
    fireEvent.change(screen.getByLabelText('Expires'), { target: { value: '90' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create API key' }));
    await waitFor(() =>
      expect(localApiMocks.createLocalApiKeyScoped).toHaveBeenCalledWith('test-token', {
        name: 'k90', storeId: 'default', preset: 'dashboard', expiresInDays: 90,
      }),
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Dismiss' }));
    fireEvent.change(screen.getByLabelText('Key name'), { target: { value: 'knever' } });
    fireEvent.change(screen.getByLabelText('Access preset'), { target: { value: 'audit' } });
    fireEvent.change(screen.getByLabelText('Expires'), { target: { value: 'never' } });
    expect(screen.getByText(/stays valid until you revoke it/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Create API key' }));
    await waitFor(() =>
      expect(localApiMocks.createLocalApiKeyScoped).toHaveBeenLastCalledWith('test-token', {
        name: 'knever', storeId: 'default', preset: 'audit', neverExpires: true,
      }),
    );
  });

  it('create failure toasts generically without leaking internals', async () => {
    localApiMocks.createLocalApiKeyScoped.mockRejectedValueOnce(new Error('sqlx: constraint xyz'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-keys-panel')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Key name'), { target: { value: 'x' } });
    fireEvent.change(screen.getByLabelText('Access preset'), { target: { value: 'terminal' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create API key' }));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Could not create the API key.', type: 'error' }),
      ),
    );
    expect(screen.queryByText(/sqlx/)).not.toBeInTheDocument();
  });

  it('Escape dismisses the shown-once key secret', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-keys-panel')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Key name'), { target: { value: 'esc-key' } });
    fireEvent.change(screen.getByLabelText('Access preset'), { target: { value: 'dashboard' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create API key' }));
    const secret = await screen.findByDisplayValue('kasir_zz99supersecretplaintext');
    fireEvent.keyDown(secret, { key: 'Escape' });
    expect(screen.queryByDisplayValue('kasir_zz99supersecretplaintext')).not.toBeInTheDocument();
  });

  it('revoke needs inline confirm, then refreshes and toasts', async () => {
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([KEY_ACCOUNTING]);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByText('accounting-export')).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Revoke' }));
    expect(screen.getByText(/Integrations using it will stop working/)).toBeInTheDocument();
    expect(localApiMocks.revokeLocalApiKeyScoped).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(localApiMocks.revokeLocalApiKeyScoped).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Revoke' }));
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([
      { ...KEY_ACCOUNTING, revokedAt: '2026-04-01T10:00:00Z' },
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'Confirm revoke' }));
    await waitFor(() =>
      expect(localApiMocks.revokeLocalApiKeyScoped).toHaveBeenCalledWith('test-token', 'key-1'),
    );
    await waitFor(() => expect(screen.getByText('Revoked')).toBeInTheDocument());
    expect(addToast).toHaveBeenCalledWith(
      expect.objectContaining({ message: 'API key revoked.', type: 'success' }),
    );
  });

  it('revoke failure toasts generically and keeps the key listed', async () => {
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([KEY_ACCOUNTING]);
    localApiMocks.revokeLocalApiKeyScoped.mockRejectedValueOnce(new Error('internal door detail'));
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByText('accounting-export')).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Revoke' }));
    fireEvent.click(screen.getByRole('button', { name: 'Confirm revoke' }));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Could not revoke the API key.', type: 'error' }),
      ),
    );
    expect(screen.getByText('accounting-export')).toBeInTheDocument();
    expect(screen.queryByText(/internal door/)).not.toBeInTheDocument();
  });

  it('revoke-all confirms, toasts the count and refreshes', async () => {
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([KEY_ACCOUNTING, KEY_CUSTOM_REVOKED]);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByText('accounting-export')).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Revoke all keys' }));
    expect(localApiMocks.revokeAllLocalApiKeysScoped).not.toHaveBeenCalled();
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([
      { ...KEY_ACCOUNTING, revokedAt: '2026-04-01T10:00:00Z' }, KEY_CUSTOM_REVOKED,
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'Confirm revoke all' }));
    await waitFor(() =>
      expect(localApiMocks.revokeAllLocalApiKeysScoped).toHaveBeenCalledWith('test-token', 'default'),
    );
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: '2 API keys revoked.', type: 'success' }),
      ),
    );
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Revoke all keys' })).not.toBeInTheDocument(),
    );
  });

  it('token preset picker defaults to dashboard and mints scoped', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    const picker = screen.getByLabelText('Token access') as HTMLSelectElement;
    expect(picker.value).toBe('dashboard');
    expect(screen.getByText(/at most 24 hours/)).toBeInTheDocument();
    fireEvent.change(picker, { target: { value: 'inventory-sync' } });
    expect(screen.getByText(/Can change stock/)).toBeInTheDocument();
    fireEvent.click(screen.getByText('Generate Token'));
    await waitFor(() =>
      expect(localApiMocks.mintLocalApiTokenScoped).toHaveBeenCalledWith(
        'test-token', 'local-script', { preset: 'inventory-sync' },
      ),
    );
    const secret = await screen.findByDisplayValue('jwt.abc.def');
    expect(screen.getByText(/Copy this secret now/)).toBeInTheDocument();
    expect(document.activeElement).toBe(secret);
    fireEvent.keyDown(secret, { key: 'Escape' });
    expect(screen.queryByDisplayValue('jwt.abc.def')).not.toBeInTheDocument();
  });

  it('full-access token needs the acknowledgement before Generate enables', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Token access'), { target: { value: 'full-access' } });
    expect(screen.getByText(/Full access can read and write everything/)).toBeInTheDocument();
    const generate = screen.getByText('Generate Token').closest('button') as HTMLButtonElement;
    expect(generate).toBeDisabled();
    fireEvent.click(screen.getByLabelText(/I understand this token/));
    expect(generate).not.toBeDisabled();
    fireEvent.click(generate);
    await waitFor(() =>
      expect(localApiMocks.mintLocalApiTokenScoped).toHaveBeenCalledWith(
        'test-token', 'local-script', { fullAccess: true },
      ),
    );
  });

  it('rotate reports revoked key count, refreshes keys and clears both secrets', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    localApiMocks.rotateLocalApiSecretScoped.mockResolvedValue({ status: RUNNING, revokedApiKeys: 3 });
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([KEY_ACCOUNTING]);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-status-row')).toBeInTheDocument());
    // Mint a token and create a key so both secrets are on screen.
    fireEvent.click(screen.getByText('Generate Token'));
    await screen.findByDisplayValue('jwt.abc.def');
    fireEvent.change(screen.getByLabelText('Key name'), { target: { value: 'rotate-key' } });
    fireEvent.change(screen.getByLabelText('Access preset'), { target: { value: 'dashboard' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create API key' }));
    await screen.findByDisplayValue('kasir_zz99supersecretplaintext');
    const listCalls = localApiMocks.listLocalApiKeysScoped.mock.calls.length;
    localApiMocks.listLocalApiKeysScoped.mockResolvedValue([
      { ...KEY_ACCOUNTING, revokedAt: '2026-04-01T10:00:00Z' },
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'Rotate secret' }));
    expect(screen.getByText(/revokes ALL API keys/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Confirm rotate' }));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({
          message: 'Signing secret rotated. 3 API keys were revoked.', type: 'success',
        }),
      ),
    );
    await waitFor(() => {
      expect(screen.queryByDisplayValue('jwt.abc.def')).not.toBeInTheDocument();
      expect(screen.queryByDisplayValue('kasir_zz99supersecretplaintext')).not.toBeInTheDocument();
    });
    await waitFor(() =>
      expect(localApiMocks.listLocalApiKeysScoped.mock.calls.length).toBeGreaterThan(listCalls),
    );
    await waitFor(() => expect(screen.getByText('Revoked')).toBeInTheDocument());
  });

  it('disabling the server clears a shown-once key secret too', async () => {
    localApiMocks.getLocalApiStatusScoped.mockResolvedValue(RUNNING);
    localApiMocks.setLocalApiEnabledScoped.mockResolvedValue(STOPPED);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await waitFor(() => expect(screen.getByTestId('local-api-keys-panel')).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Key name'), { target: { value: 'disable-key' } });
    fireEvent.change(screen.getByLabelText('Access preset'), { target: { value: 'dashboard' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create API key' }));
    await screen.findByDisplayValue('kasir_zz99supersecretplaintext');
    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    await waitFor(() =>
      expect(screen.queryByDisplayValue('kasir_zz99supersecretplaintext')).not.toBeInTheDocument(),
    );
    // Panel survives the stop: revoking must not need the server on.
    expect(screen.getByTestId('local-api-keys-panel')).toBeInTheDocument();
  });
});

describe('LocalApiSection LAN panel (ADR-88 slice 6)', () => {
  it('shows the suggestion unadopted and blocks enable until it is confirmed', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    const panel = await screen.findByTestId('local-api-lan-panel');
    expect(panel).toBeInTheDocument();
    expect(screen.getByTestId('local-api-lan-suggestion')).toHaveTextContent('192.168.1.50');
    const bind = screen.getByLabelText('LAN address') as HTMLInputElement;
    expect(bind.value).toBe('');
    expect((screen.getByLabelText('LAN port') as HTMLInputElement).value).toBe('3100');
    const toggle = screen.getByRole('switch', { name: /enable lan access/i }) as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    fireEvent.click(toggle);
    expect(localApiMocks.updateLocalApiLanConfigScoped).not.toHaveBeenCalled();
    expect(screen.getByTestId('local-api-lan-error')).toHaveTextContent(/confirm the suggested/i);
    expect(toggle.checked).toBe(false);
  });

  it('enable flow sends the confirmed suggested bind and shows running base URL', async () => {
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await screen.findByTestId('local-api-lan-panel');
    fireEvent.click(screen.getByRole('button', { name: 'Use suggested address' }));
    expect((screen.getByLabelText('LAN address') as HTMLInputElement).value).toBe('192.168.1.50');
    fireEvent.click(screen.getByRole('switch', { name: /enable lan access/i }));
    await waitFor(() =>
      expect(localApiMocks.updateLocalApiLanConfigScoped).toHaveBeenCalledWith('test-token', {
        enabled: true, bind: '192.168.1.50', port: 3100, discoveryEnabled: null,
      }),
    );
    expect(await screen.findByTestId('local-api-lan-status-row')).toHaveTextContent(
      'https://192.168.1.50:3100/api/v1',
    );
  });

  it('surfaces a backend validation error, but never internal error text', async () => {
    localApiMocks.updateLocalApiLanConfigScoped.mockRejectedValueOnce(
      new Error('LAN bind address 8.8.8.8 is not a private IP literal; enter the private IP address of the shop-LAN interface'),
    );
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await screen.findByTestId('local-api-lan-panel');
    fireEvent.change(screen.getByLabelText('LAN address'), { target: { value: '8.8.8.8' } });
    fireEvent.click(screen.getByRole('switch', { name: /enable lan access/i }));
    expect(await screen.findByTestId('local-api-lan-error')).toHaveTextContent(/not a private IP/);
    localApiMocks.updateLocalApiLanConfigScoped.mockRejectedValueOnce(
      { kind: 'internal', message: 'sqlite failure at /Users/secret/db.sqlite' },
    );
    fireEvent.click(screen.getByRole('switch', { name: /enable lan access/i }));
    await waitFor(() =>
      expect(screen.getByTestId('local-api-lan-error')).toHaveTextContent('Could not save the LAN settings.'),
    );
    expect(screen.getByTestId('local-api-lan-error')).not.toHaveTextContent(/sqlite|\/Users/);
  });

  it('shows grouped fingerprint, copies it, and exports a PEM with the same fingerprint', async () => {
    localApiMocks.getLocalApiLanStatusScoped.mockResolvedValue(LAN_RUNNING);
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    render(<Wrapper><LocalApiSection /></Wrapper>);
    expect(await screen.findByTestId('local-api-lan-fingerprint')).toHaveTextContent(LAN_FINGERPRINT);
    fireEvent.click(screen.getByRole('button', { name: 'Copy fingerprint' }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith(LAN_FINGERPRINT));
    fireEvent.click(screen.getByRole('button', { name: 'Show certificate (PEM)' }));
    const pem = await screen.findByTestId('local-api-lan-cert-pem') as HTMLTextAreaElement;
    expect(pem.value).toContain('BEGIN CERTIFICATE');
    expect(screen.getByTestId('local-api-lan-cert-fingerprint')).toHaveTextContent(LAN_FINGERPRINT);
    expect(screen.getByRole('button', { name: 'Download PEM' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Copy PEM' })).toBeInTheDocument();
  });

  it('rotate requires the re-pairing confirm before calling the door', async () => {
    localApiMocks.getLocalApiLanStatusScoped.mockResolvedValue(LAN_RUNNING);
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await screen.findByTestId('local-api-lan-fingerprint');
    fireEvent.click(screen.getByRole('button', { name: 'Rotate certificate' }));
    expect(screen.getByTestId('local-api-lan-rotate-warning')).toHaveTextContent(/pair again/);
    expect(localApiMocks.rotateLocalApiLanIdentityScoped).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Confirm rotate certificate' }));
    await waitFor(() =>
      expect(localApiMocks.rotateLocalApiLanIdentityScoped).toHaveBeenCalledWith('test-token'),
    );
    expect(await screen.findByTestId('local-api-lan-fingerprint')).toHaveTextContent('11:22:33:44');
  });

  it('free tier shows the refusal naming a paid plan; plus shows read-only note', async () => {
    localApiMocks.getLocalApiLanStatusScoped.mockResolvedValue({
      ...LAN_OFF, tier: 'free', tierAccess: 'none',
      tierRefusal: 'LAN mode requires a paid plan; the current plan does not include LAN access — upgrade the plan to enable LAN mode',
    });
    const { unmount } = render(<Wrapper><LocalApiSection /></Wrapper>);
    expect(await screen.findByTestId('local-api-lan-tier-refusal')).toHaveTextContent(/paid plan/);
    unmount();
    localApiMocks.getLocalApiLanStatusScoped.mockResolvedValue({
      ...LAN_OFF, tier: 'plus', tierAccess: 'read',
      tierRefusal: 'LAN reads are included in the current plan; LAN writes require the Pro plan or above',
    });
    render(<Wrapper><LocalApiSection /></Wrapper>);
    expect(await screen.findByTestId('local-api-lan-tier-readonly')).toHaveTextContent(/Pro plan or above/);
    expect(screen.queryByTestId('local-api-lan-tier-refusal')).not.toBeInTheDocument();
  });

  it('expiry warning and enabled-but-not-running lastError render with remedies', async () => {
    localApiMocks.getLocalApiLanStatusScoped.mockResolvedValue({
      ...LAN_RUNNING, running: false, baseUrl: null,
      certExpiryState: 'warning30', lastError: 'bind address 192.168.1.50 is not assigned to a local interface',
    });
    render(<Wrapper><LocalApiSection /></Wrapper>);
    expect(await screen.findByTestId('local-api-lan-expiry-warning')).toHaveTextContent(/within 30 days/);
    const lastError = screen.getByTestId('local-api-lan-last-error');
    expect(lastError).toHaveTextContent(/not assigned/);
    expect(lastError).toHaveTextContent(/new address from the router/);
  });

  it('identity error renders with the rotate remedy', async () => {
    localApiMocks.getLocalApiLanStatusScoped.mockResolvedValue({
      ...LAN_OFF, bind: '192.168.1.50', identityError: 'stored certificate is unreadable',
    });
    render(<Wrapper><LocalApiSection /></Wrapper>);
    const box = await screen.findByTestId('local-api-lan-identity-error');
    expect(box).toHaveTextContent(/unreadable/);
    expect(box).toHaveTextContent(/Rotate the certificate/);
  });

  it('save while disabled persists the typed bind without enabling', async () => {
    localApiMocks.updateLocalApiLanConfigScoped.mockResolvedValue({
      ...LAN_OFF, bind: '10.0.0.9',
    });
    render(<Wrapper><LocalApiSection /></Wrapper>);
    await screen.findByTestId('local-api-lan-panel');
    fireEvent.change(screen.getByLabelText('LAN address'), { target: { value: '10.0.0.9' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save LAN settings' }));
    await waitFor(() =>
      expect(localApiMocks.updateLocalApiLanConfigScoped).toHaveBeenCalledWith('test-token', {
        enabled: false, bind: '10.0.0.9', port: 3100, discoveryEnabled: null,
      }),
    );
  });
});
