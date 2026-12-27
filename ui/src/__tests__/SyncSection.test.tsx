// ── SyncSection tests ─────────────────────────────────────────────
//
// Covers: server URL input, API key with show/hide toggle, request
// token button, enable toggle, sync status indicator, test connection,
// sync now, pull from server, token expiry display, dirty tracking,
// and result display blocks.
//
// ADR #22 Phase 1 testing gate (§9).

import { describe, expect, it, vi, afterEach } from 'vitest';
import { render, screen, fireEvent, waitFor, within } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import type { ReactNode, ReactElement } from 'react';
import SyncSection from '@/features/settings/sections/SyncSection';
import type { SyncSettingsDto } from '@/api/offline';

// ── Fluent test l10n ───────────────────────────────────────────────

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string, vars?: Record<string, string | number>) => {
    const defaults: Record<string, string> = {
      'settings-section-sync': 'Cloud Sync',
      'settings-sync-server-url': 'Server URL',
      'settings-sync-api-key': 'API Key',
      'settings-sync-enabled': 'Enable Cloud Sync',
      'settings-sync-not-configured': 'Sync is not configured.',
      'settings-sync-status-idle': 'Idle',
      'settings-sync-status-ok': 'Sync OK',
      'settings-sync-pending-count': '{count} pending',
      'settings-sync-resolved-origin': 'Server in use: origin (source)',
      'sync-conflicts-col-action': 'Action',
      'sync-conflicts-col-actions': 'Actions',
      'sync-conflicts-col-attempts': 'Attempts',
      'sync-conflicts-col-error': 'Last Error',
      'sync-conflicts-loading': 'Loading…',
      'sync-conflicts-panel-empty': 'No dead-lettered conflicts.',
      'sync-conflicts-panel-table-aria': 'Quarantined conflicts table',
      'sync-conflicts-panel-title': 'Quarantined Sync Conflicts',
      'sync-conflicts-payload-copied': 'Copied!',
      'sync-conflicts-payload-copy': 'Copy JSON',
      'sync-conflicts-payload-hide': 'Hide',
      'sync-conflicts-payload-hide-aria': 'Hide payload for item id',
      'sync-conflicts-payload-inspect': 'Inspect',
      'sync-conflicts-payload-inspect-aria': 'Inspect payload for item id',
      'sync-conflicts-payload-title': 'JSON Payload',
      'sync-conflicts-requeue-all': 'Requeue All',
      'sync-conflicts-requeue-all-aria': 'Requeue all quarantined sync conflicts',
      'sync-conflicts-requeueing-all': 'Requeueing (current/total)…',
      'sync-conflicts-retry': 'Retry',
      'sync-conflicts-retry-aria': 'Retry sync for item id',
      'sync-conflicts-retrying': 'Retrying…',
      'settings-sync-summary-pending': 'pending',
      'settings-sync-summary-synced': 'synced',
      'settings-sync-summary-failed': 'failed',
      'settings-sync-summary-conflicts': 'conflicts',
      'settings-sync-plan-label': 'Plan',
      'settings-sync-plan-free': 'Free',
      'settings-sync-plan-pro': 'Pro',
      'settings-sync-plan-upgrade-hint': 'Upgrade to sync to the cloud',
      'settings-sync-last-synced': 'Last synced {time}',
      'settings-sync-last-synced-never': 'Never synced',
      'settings-sync-oldest-pending': 'Oldest pending {time}',
      'settings-sync-oldest-pending-none': 'Queue empty',
      'settings-sync-time-just-now': 'just now',
      'settings-sync-time-minutes-ago': '{count}m ago',
      'settings-sync-time-hours-ago': '{count}h ago',
      'settings-sync-time-days-ago': '{count}d ago',
      'settings-sync-test-connection': 'Test Connection',
      'settings-sync-testing': 'Testing…',
      'settings-sync-test-failed': 'Test failed',
      'settings-sync-sync-now': 'Sync Now',
      'settings-sync-syncing': 'Syncing…',
      'settings-sync-pull': 'Pull from Server',
      'settings-sync-pulling': 'Pulling…',
      'settings-sync-result': '{synced} synced, {failed} failed',
      'settings-sync-pull-result': '{products} products, {tax_rates} tax rates, {users} users',
      'settings-sync-success': 'Sync succeeded',
      'settings-sync-nothing': 'Nothing to sync',
      'settings-sync-error': 'Sync failed',
      'settings-sync-plan-required': 'Cloud sync requires a paid plan',
      'settings-sync-plan-required-hint': 'Your local sales keep working — upgrade to sync them to the cloud.',
      'settings-sync-confirm-overwrite': 'Overwrite local data with the server snapshot?',
      'settings-sync-confirm-pull-title': 'Pull from server?',
      // Keys the component renders that this hand-maintained map never carried.
      // No case here asserts them, so getString returned the raw id silently.
      // Values copied verbatim from shared-ui/locales (curly holes rewritten to the
      // stub's brace form).
      'settings-sync-pull-empty': 'Server returned empty snapshot - nothing to pull',
      'settings-sync-pull-toast-success': 'Pulled {products} products, {tax_rates} tax rates, {users} users from server',
      'cancel': 'Cancel',
      'settings-sync-request-token': 'Request Token',
      'settings-sync-requesting': 'Requesting…',
      'settings-sync-token-hint': 'Enter a JWT token.',
      'settings-sync-token-request-failed': 'Token request failed',
      'settings-sync-expiry-in-days': '{count}d remaining',
      'settings-sync-expiry-in-hours': '{count}h remaining',
      'settings-sync-expiry-in-minutes': '{count}m remaining',
      'settings-sync-expiry-less-than-minute': '<1m remaining',
      'settings-sync-expiry-expired': 'Expired',
      'settings-sync-expiry-fallback': '{iso}',
      'settings-server-url-placeholder': 'https://api.example.com',
      'settings-api-key-masked': 'Enter new API key',
      'settings-api-key-placeholder': 'Enter API key',
      'settings-api-key-show-aria': 'Show API key',
      'settings-api-key-hide-aria': 'Hide API key',
      'toggle': 'Toggle',
    };
    let result = defaults[id] ?? id;
    if (vars) {
      for (const [key, val] of Object.entries(vars)) {
        result = result.replace(`{${key}}`, String(val));
      }
    }
    return result;
  },
  reportError: () => {},
  getBundle: () => null,
  getChildren: (str: string) => str,
};

// ── Component mocks ────────────────────────────────────────────────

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

// ── Wrapper ─────────────────────────────────────────────────────────

function Wrapper({ children }: { children: ReactNode }) {
  return (
    <LocalizationProvider l10n={testL10n as unknown as React.ComponentProps<typeof LocalizationProvider>['l10n']}>
      {children}
    </LocalizationProvider>
  );
}

const DEFAULT_SYNC: SyncSettingsDto = {
  serverUrl: null,
  hasApiKey: false,
  enabled: false,
  resolvedOrigin: 'https://license.kasir.mu',
  resolvedOriginSource: 'main',
};

function renderSection(overrides: Record<string, unknown> = {}) {
  const defaultProps = {
    sync: DEFAULT_SYNC,
    setSync: vi.fn(),
    syncServerUrl: '',
    setSyncServerUrl: vi.fn(),
    syncApiKey: '',
    setSyncApiKey: vi.fn(),
    syncApiKeyVisible: false,
    setSyncApiKeyVisible: vi.fn(),
    syncing: false,
    setSyncing: vi.fn(),
    pulling: false,
    setPulling: vi.fn(),
    syncResult: null,
    setSyncResult: vi.fn(),
    pullResult: null,
    setPullResult: vi.fn(),
    queueSummary: null,
    syncPlan: null,
    testing: false,
    setTesting: vi.fn(),
    pingResult: null,
    setPingResult: vi.fn(),
    requesting: false,
    setRequesting: vi.fn(),
    tokenExpiresAt: null,
    setTokenExpiresAt: vi.fn(),
    cmInput: {} as React.HTMLAttributes<HTMLInputElement>,
    markDirty: vi.fn(),
    refreshQueueSummary: vi.fn(),
    testSyncConnection: vi.fn(),
    syncRun: vi.fn(),
    syncPull: vi.fn(),
    requestSyncToken: vi.fn(),
    l10n: testL10n,
    addToast: vi.fn(),
  };

  return render(
    <Wrapper>
      <SyncSection {...defaultProps} {...overrides} />
    </Wrapper>,
  );
}

// ── Tests ──────────────────────────────────────────────────────────

describe('SyncSection', () => {
  // The pull-button tests stub window.confirm; always restore the spy so a
  // failed waitFor in one test cannot leak the stub into later tests.
  afterEach(() => {
    vi.restoreAllMocks();
  });

  // ── ADR #55: which origin this install resolved, and which tier won ──

  it('shows the resolved server origin and the tier that won', () => {
    renderSection({
      sync: {
        serverUrl: null,
        hasApiKey: false,
        enabled: false,
        resolvedOrigin: 'https://license.ozpos.my.id',
        resolvedOriginSource: 'fallback',
      },
    });
    const line = screen.getByTestId('sync-resolved-origin');
    expect(line).toHaveTextContent('https://license.ozpos.my.id');
    expect(line).toHaveTextContent('fallback');
  });

  it('omits the resolved-origin line when the IPC payload lacks the field', () => {
    // The payload crosses IPC, so the type is a promise rather than a guarantee:
    // a fixture without the field must not render the string 'undefined'.
    const legacy = { serverUrl: null, hasApiKey: false, enabled: false } as unknown as SyncSettingsDto;
    renderSection({ sync: legacy });
    expect(screen.queryByTestId('sync-resolved-origin')).toBeNull();
  });
  it('shows not-configured hint when sync is not set up', () => {
    renderSection();
    // Text is rendered via <Localized> which wraps in a <span>
    expect(screen.getByText(/Sync is not configured/)).toBeInTheDocument();
  });

  it('renders server URL input', () => {
    renderSection();
    expect(screen.getByPlaceholderText('https://api.example.com')).toBeInTheDocument();
  });

  it('calls markDirty when server URL changes', () => {
    const markDirty = vi.fn();
    const setSyncServerUrl = vi.fn();
    renderSection({ markDirty, setSyncServerUrl });

    fireEvent.change(screen.getByPlaceholderText('https://api.example.com'), {
      target: { value: 'https://sync.example.com' },
    });
    expect(setSyncServerUrl).toHaveBeenCalledWith('https://sync.example.com');
    expect(markDirty).toHaveBeenCalled();
  });

  it('renders API key input when hasApiKey is true', () => {
    renderSection({ sync: { ...DEFAULT_SYNC, hasApiKey: true } });
    const input = document.getElementById('settings-field-api-key');
    expect(input).toBeInTheDocument();
    expect(input).toHaveAttribute('type', 'password');
  });

  it('shows masked placeholder when API key exists', () => {
    renderSection({ sync: { ...DEFAULT_SYNC, hasApiKey: true } });
    const input = document.getElementById('settings-field-api-key');
    expect(input).toBeInTheDocument();
    expect(input).toHaveAttribute('type', 'password');
  });

  it('renders enable sync toggle', () => {
    renderSection({ sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: false, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' } });
    const toggle = screen.getByRole('switch', { name: /toggle/i });
    expect(toggle).toBeInTheDocument();
    expect(toggle).not.toBeChecked();
  });

  it('calls markDirty when enable sync toggle is clicked', () => {
    const markDirty = vi.fn();
    const setSync = vi.fn();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: false, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      markDirty,
      setSync,
    });

    fireEvent.click(screen.getByRole('switch', { name: /toggle/i }));
    expect(markDirty).toHaveBeenCalled();
  });

  it('shows action buttons when sync is configured', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
    });
    expect(screen.getByText('Test Connection')).toBeInTheDocument();
    expect(screen.getByText('Sync Now')).toBeInTheDocument();
    expect(screen.getByText('Pull from Server')).toBeInTheDocument();
  });

  it('shows idle status when no sync has run', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
    });
    expect(screen.getByText('Idle')).toBeInTheDocument();
  });

  it('shows sync result block after a sync run', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncResult: { synced: 5, failed: 0, error: undefined },
    });
    // The result block has class "settings-sync-result-block"
    expect(document.querySelector('.settings-sync-result-block')).toBeInTheDocument();
  });

  it('shows sync error when sync fails', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncResult: { synced: 0, failed: 3, error: 'Connection timeout' },
    });
    // Error text is rendered via settings-hint--error class
    expect(document.querySelector('.settings-hint--error')).toBeInTheDocument();
  });

  it('shows pull result block after a pull', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      pullResult: { products_pulled: 10, tax_rates_pulled: 2, users_pulled: 1, error: undefined },
    });
    expect(document.querySelector('.settings-sync-result-block')).toBeInTheDocument();
  });

  it('shows pending badge when queue summary has pending items', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      queueSummary: {
        pendingCount: 7,
        syncedCount: 12,
        failedCount: 1,
        conflictCount: 0,
        lastSyncedAt: null,
        oldestPendingAt: null,
      },
    });
    expect(screen.getByText('7 pending')).toBeInTheDocument();
  });

  it('renders the detailed queue status panel with counts and timestamps', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      queueSummary: {
        pendingCount: 3,
        syncedCount: 41,
        failedCount: 2,
        conflictCount: 1,
        lastSyncedAt: new Date(Date.now() - 5 * 60_000).toISOString(), // 5m ago
        oldestPendingAt: new Date(Date.now() - 2 * 3_600_000).toISOString(), // 2h ago
      },
    });
    expect(screen.getByTestId('sync-queue-summary')).toBeInTheDocument();
    // Counts
    expect(screen.getByText('3')).toBeInTheDocument();
    expect(screen.getByText('41')).toBeInTheDocument();
    expect(screen.getByText('2')).toBeInTheDocument();
    expect(screen.getByText('1')).toBeInTheDocument();
    // Relative timestamps
    expect(screen.getByText(/Last synced/)).toBeInTheDocument();
    expect(screen.getByText(/Oldest pending/)).toBeInTheDocument();
  });

  it('shows "never synced" / "queue empty" when timestamps are missing', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      queueSummary: {
        pendingCount: 0,
        syncedCount: 0,
        failedCount: 0,
        conflictCount: 0,
        lastSyncedAt: null,
        oldestPendingAt: null,
      },
    });
    expect(screen.getByText(/Never synced/)).toBeInTheDocument();
    expect(screen.getByText(/Queue empty/)).toBeInTheDocument();
  });

  it('renders the pro plan row from the server', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncPlan: { ok: true, plan: 'pro', status: 'ok' },
    });
    expect(screen.getByTestId('sync-plan-row')).toBeInTheDocument();
    expect(screen.getByText('Pro')).toBeInTheDocument();
    expect(screen.queryByText(/Upgrade to sync/)).toBeNull();
  });

  it('renders the free plan row with the upgrade hint', () => {
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncPlan: { ok: true, plan: 'free', status: 'ok' },
    });
    expect(screen.getByTestId('sync-plan-row')).toBeInTheDocument();
    expect(screen.getByText('Free')).toBeInTheDocument();
    expect(screen.getByText(/Upgrade to sync/)).toBeInTheDocument();
  });

  it('does NOT render a plan row when the plan read failed (ok=false)', () => {
    // A failed read (old server 404, network error) carries ok:false,
    // plan:null — it must not paint as a known "Free" plan.
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncPlan: { ok: false, plan: null, status: 'Server returned 404 Not Found' },
    });
    expect(screen.queryByTestId('sync-plan-row')).toBeNull();
    expect(screen.queryByText('Free')).toBeNull();
    expect(screen.queryByText(/Upgrade to sync/)).toBeNull();
  });

  it('renders request token button', () => {
    renderSection();
    expect(screen.getByText('Request Token')).toBeInTheDocument();
  });

  it('shows API key show/hide toggle when key is entered', () => {
    renderSection({ syncApiKey: 'my-secret-token' });
    expect(screen.getByLabelText('Show API key')).toBeInTheDocument();
  });

  it('toggles API key visibility', () => {
    const setSyncApiKeyVisible = vi.fn();
    renderSection({ syncApiKey: 'my-secret-token', setSyncApiKeyVisible });

    fireEvent.click(screen.getByLabelText('Show API key'));
    expect(setSyncApiKeyVisible).toHaveBeenCalled();
  });

  // ── Token expiry display ─────────────────────────────────────

  it('shows expiry badge with days remaining', () => {
    // Buffer of +1h guards against ms drift: the component's Date.now() runs
    // a few ms after the test's, which would floor 3d - ε down to 2d.
    const futureDate = new Date(Date.now() + 3 * 86_400_000 + 3_600_000).toISOString();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      tokenExpiresAt: futureDate,
    });
    expect(screen.getByText(/3d remaining/)).toBeInTheDocument();
  });

  it('shows expired badge when token is expired', () => {
    const pastDate = new Date(Date.now() - 60_000).toISOString();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      tokenExpiresAt: pastDate,
    });
    expect(screen.getByText('Expired')).toBeInTheDocument();
  });

  it('shows critical expiry <1m when token expires within seconds', () => {
    const nearFuture = new Date(Date.now() + 30_000).toISOString();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      tokenExpiresAt: nearFuture,
    });
    expect(screen.getByText(/1m remaining/)).toBeInTheDocument();
  });

  // ── Test Connection button ───────────────────────────────────

  it('calls testSyncConnection when Test Connection is clicked', async () => {
    const testSyncConnection = vi.fn().mockResolvedValue({ ok: true, status: 'Connected', latencyMs: 42 });
    const addToast = vi.fn();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      testSyncConnection,
      addToast,
    });

    fireEvent.click(screen.getByText('Test Connection'));
    await waitFor(() => {
      expect(testSyncConnection).toHaveBeenCalled();
    });
  });

  it('shows success toast when test connection succeeds', async () => {
    const testSyncConnection = vi.fn().mockResolvedValue({ ok: true, status: 'Connected', latencyMs: 42 });
    const addToast = vi.fn();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      testSyncConnection,
      addToast,
    });

    fireEvent.click(screen.getByText('Test Connection'));
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
    });
  });

  it('shows error toast when test connection fails', async () => {
    const testSyncConnection = vi.fn().mockRejectedValue(new Error('Network error'));
    const addToast = vi.fn();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      testSyncConnection,
      addToast,
    });

    fireEvent.click(screen.getByText('Test Connection'));
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' }));
    });
  });

  // ── Sync Now button ──────────────────────────────────────────

  it('calls syncRun when Sync Now is clicked', async () => {
    const syncRun = vi.fn().mockResolvedValue({ synced: 3, failed: 0, error: undefined });
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncRun,
    });

    fireEvent.click(screen.getByText('Sync Now'));
    await waitFor(() => {
      expect(syncRun).toHaveBeenCalled();
    });
  });

  it('shows success toast on successful sync', async () => {
    const syncRun = vi.fn().mockResolvedValue({ synced: 3, failed: 1, error: undefined });
    const addToast = vi.fn();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncRun,
      addToast,
    });

    fireEvent.click(screen.getByText('Sync Now'));
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
    });
  });

  it('shows info toast when nothing to sync', async () => {
    const syncRun = vi.fn().mockResolvedValue({ synced: 0, failed: 0, error: undefined });
    const addToast = vi.fn();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncRun,
      addToast,
    });

    fireEvent.click(screen.getByText('Sync Now'));
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'info' }));
    });
  });

  it('shows the localized plan-required toast when syncRun reports plan_required', async () => {
    // A free tenant's sync_run returns error + plan_required:true. The toast
    // must surface the localized upgrade prompt — never the raw backend
    // string "cloud sync requires a paid plan" (ADR sync-plan-gating).
    const syncRun = vi.fn().mockResolvedValue({
      synced: 0,
      failed: 0,
      error: 'cloud sync requires a paid plan',
      plan_required: true,
    });
    const addToast = vi.fn();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncRun,
      addToast,
    });

    fireEvent.click(screen.getByText('Sync Now'));
    await waitFor(() => {
      expect(addToast).toHaveBeenCalled();
    });
    const toastCall = addToast.mock.calls[0]?.[0] as { message: string; type: string };
    expect(toastCall).toBeDefined();
    expect(toastCall!.type).toBe('error');
    // Localized message, not the raw backend error string.
    expect(toastCall!.message).toBe('Cloud sync requires a paid plan');
    expect(toastCall!.message).not.toContain('cloud sync requires a paid plan');
  });

  it('shows error toast when syncRun throws', async () => {
    const syncRun = vi.fn().mockRejectedValue(new Error('Server unreachable'));
    const addToast = vi.fn();
    renderSection({
      sync: { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' },
      syncRun,
      addToast,
    });

    fireEvent.click(screen.getByText('Sync Now'));
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' }));
    });
  });

  // ── Pull from Server button ──────────────────────────────────
  //
  // SYNC-03 requires explicit consent before a destructive pull. That consent
  // is the app's designed ConfirmDialog — NOT window.confirm(), which renders
  // an off-design, unlocalized OS dialog and blocks the event loop.

  const SYNCED = { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: true, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' };
  const PULL_OK = { products_pulled: 5, tax_rates_pulled: 0, users_pulled: 0, error: undefined };

  it('asks for consent in the designed dialog, never via window.confirm', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(true);
    const syncPull = vi.fn().mockResolvedValue(PULL_OK);
    renderSection({ sync: SYNCED, syncPull });

    fireEvent.click(screen.getByText('Pull from Server'));

    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    expect(confirmSpy).not.toHaveBeenCalled();
    expect(screen.getByText('Overwrite local data with the server snapshot?')).toBeInTheDocument();
    // Consent has not been given yet — the destructive call must not have fired.
    expect(syncPull).not.toHaveBeenCalled();
    confirmSpy.mockRestore();
  });

  it('calls syncPull with destructive consent once the dialog is confirmed', async () => {
    const syncPull = vi.fn().mockResolvedValue(PULL_OK);
    renderSection({ sync: SYNCED, syncPull });

    fireEvent.click(screen.getByText('Pull from Server'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Pull from Server' }));

    await waitFor(() => {
      // SYNC-03: the confirmation dialog and the IPC payload are one flow.
      expect(syncPull).toHaveBeenCalledWith({ confirmDestructive: true });
    });
  });

  it('pulls once when the confirm button is double-tapped', async () => {
    // A destructive pull rewrites local data from the server snapshot. The dialog's
    // confirm button shows a spinner while `pulling` is true but is not disabled, so two
    // taps inside one tick both reach runPull.
    const syncPull = vi.fn().mockResolvedValue(PULL_OK);
    renderSection({ sync: SYNCED, syncPull });

    fireEvent.click(screen.getByText('Pull from Server'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    const confirmBtn = within(screen.getByRole('dialog')).getByRole('button', { name: 'Pull from Server' });
    fireEvent.click(confirmBtn);
    fireEvent.click(confirmBtn);

    await waitFor(() => expect(syncPull).toHaveBeenCalledTimes(1));
  });

  it('does not pull when the dialog is cancelled', async () => {
    const syncPull = vi.fn().mockResolvedValue(PULL_OK);
    renderSection({ sync: SYNCED, syncPull });

    fireEvent.click(screen.getByText('Pull from Server'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(syncPull).not.toHaveBeenCalled();
  });

  it('shows success toast on successful pull', async () => {
    const syncPull = vi.fn().mockResolvedValue({ products_pulled: 5, tax_rates_pulled: 1, users_pulled: 0, error: undefined });
    const addToast = vi.fn();
    renderSection({ sync: SYNCED, syncPull, addToast });

    fireEvent.click(screen.getByText('Pull from Server'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Pull from Server' }));

    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
    });
  });

  // ── Request Token button ─────────────────────────────────────

  it('calls requestSyncToken when Request Token is clicked', async () => {
    const requestSyncToken = vi.fn().mockResolvedValue({ ok: true, token: 'new-token', status: 'Token generated', expiresAt: null });
    renderSection({ requestSyncToken });

    fireEvent.click(screen.getByText('Request Token'));
    await waitFor(() => {
      expect(requestSyncToken).toHaveBeenCalled();
    });
  });

  it('sets API key when token request succeeds', async () => {
    const requestSyncToken = vi.fn().mockResolvedValue({ ok: true, token: 'new-token', status: 'Token generated', expiresAt: null });
    const setSyncApiKey = vi.fn();
    const markDirty = vi.fn();
    renderSection({ requestSyncToken, setSyncApiKey, markDirty });

    fireEvent.click(screen.getByText('Request Token'));
    await waitFor(() => {
      expect(setSyncApiKey).toHaveBeenCalledWith('new-token');
      expect(markDirty).toHaveBeenCalled();
    });
  });

  it('shows error toast when token request fails', async () => {
    const requestSyncToken = vi.fn().mockResolvedValue({ ok: false, token: null, status: 'Server error' });
    const addToast = vi.fn();
    renderSection({ requestSyncToken, addToast });

    fireEvent.click(screen.getByText('Request Token'));
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' }));
    });
  });

  it('shows error toast when token request throws', async () => {
    const requestSyncToken = vi.fn().mockRejectedValue(new Error('Network error'));
    const addToast = vi.fn();
    renderSection({ requestSyncToken, addToast });

    fireEvent.click(screen.getByText('Request Token'));
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' }));
    });
  });
// ── Round 147: the two clocks, the three toast arms and the pull failures ─
//
// A statement map over this suite left both localisable clocks short (the
// token expiry's unparsable fallback and its minutes arm; the queue clock's
// just-now and days-ago arms plus its NaN guard) and every non-success toast
// arm of Run Pull and Test Connection dark. Each is copy an operator reads
// when something is wrong, which is exactly the copy a refactor may drop
// without a test noticing.
describe('SyncSection — clocks and failure toasts (round 147)', () => {
  it('prints the raw stamp when the token expiry cannot be parsed', async () => {
    renderSection({ sync: SYNCED, tokenExpiresAt: 'whenever-the-server-says' });
    // tone becomes warn, and the fallback copy is the stamp itself: better than a
    // silently missing badge on a screen whose job is to say how long the token lasts.
    await waitFor(() => expect(screen.getByText('whenever-the-server-says')).toBeInTheDocument());
  });

  it('counts a sub-hour token in whole minutes', async () => {
    // 45 minutes, so the floor cannot cross a boundary between the test's clock read
    // and the component's: 44m and 45m are both correct answers.
    renderSection({ sync: SYNCED, tokenExpiresAt: new Date(Date.now() + 45 * 60_000).toISOString() });
    await waitFor(() => expect(screen.getByText(/4[45]m remaining/)).toBeInTheDocument());
  });

  it('labels a fresh sync as just now and an old pending row in days', async () => {
    renderSection({
      sync: SYNCED,
      queueSummary: {
        pendingCount: 1, syncedCount: 3, failedCount: 0, conflictCount: 0,
        lastSyncedAt: new Date().toISOString(),
        oldestPendingAt: new Date(Date.now() - 2 * 86_400_000).toISOString(),
      },
    });
    await waitFor(() => expect(screen.getByText(/Last synced just now/)).toBeInTheDocument());
    expect(screen.getByText(/Oldest pending 2d ago/)).toBeInTheDocument();
  });

  it('reads an unparsable queue stamp as never synced, not as NaN', async () => {
    renderSection({
      sync: SYNCED,
      queueSummary: {
        pendingCount: 0, syncedCount: 0, failedCount: 0, conflictCount: 0,
        lastSyncedAt: 'yesterday-ish',
        oldestPendingAt: null,
      },
    });
    await waitFor(() => expect(screen.getByText(/Never synced/)).toBeInTheDocument());
    expect(screen.getByText(/Queue empty/)).toBeInTheDocument();
    expect(screen.queryByText(/NaN/)).toBeNull();
  });

  it('surfaces the error a pull returns without throwing', async () => {
    // syncPull can ANSWER with an error field (a partial pull) and resolving is not
    // success: the operator must be told, and the result block keeps the counts.
    const syncPull = vi.fn().mockResolvedValue({
      products_pulled: 2, tax_rates_pulled: 0, users_pulled: 1, error: 'one table failed',
    });
    const addToast = vi.fn();
    const setPullResult = vi.fn();
    renderSection({ sync: SYNCED, syncPull, addToast, setPullResult });
    fireEvent.click(screen.getByText('Pull from Server'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Pull from Server' }));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith({ message: 'one table failed', type: 'error' }),
    );
    // The counts still reach the result block; the error rides with them.
    expect(setPullResult).toHaveBeenCalledWith(
      expect.objectContaining({ products_pulled: 2, users_pulled: 1, error: 'one table failed' }),
    );
  });

  it('reports a pull that throws as a failed pull with no counts', async () => {
    const syncPull = vi.fn().mockRejectedValue(new Error('bridge down'));
    const addToast = vi.fn();
    const setPullResult = vi.fn();
    renderSection({ sync: SYNCED, syncPull, addToast, setPullResult });
    fireEvent.click(screen.getByText('Pull from Server'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Pull from Server' }));
    await waitFor(() => expect(addToast).toHaveBeenCalledWith({ message: 'Sync failed', type: 'error' }));
    // Zeroed counts, so the block cannot invite a second look at a failed pull.
    expect(setPullResult).toHaveBeenCalledWith({
      products_pulled: 0, tax_rates_pulled: 0, users_pulled: 0, error: 'Sync failed',
    });
  });

  it('toasts the server status as an error when the probe answers not-ok', async () => {
    // The probe RESOLVES with ok:false; that is a reachable answer, not an exception,
    // and the status text is the only detail the operator gets.
    const testSyncConnection = vi.fn().mockResolvedValue({ ok: false, status: 'Server down', latencyMs: null });
    const addToast = vi.fn();
    renderSection({ sync: SYNCED, testSyncConnection, addToast });
    fireEvent.click(screen.getByText('Test Connection'));
    await waitFor(() => expect(addToast).toHaveBeenCalledWith({ message: 'Server down', type: 'error' }));
  });
});
  it('counts a token that expires in hours', async () => {
    // +5h with a small buffer so the floor cannot land on 4h between the test's
    // clock read and the component's.
    renderSection({ sync: SYNCED, tokenExpiresAt: new Date(Date.now() + 5 * 3_600_000 + 60_000).toISOString() });
    await waitFor(() => expect(screen.getByText(/5h remaining/)).toBeInTheDocument());
  });

  it('writes a typed API key through the setter and marks the section dirty', async () => {
    const setSyncApiKey = vi.fn();
    const markDirty = vi.fn();
    renderSection({ sync: SYNCED, setSyncApiKey, markDirty });
    fireEvent.change(document.getElementById('settings-field-api-key') as HTMLInputElement, {
      target: { value: 'sk-live-123' },
    });
    expect(setSyncApiKey).toHaveBeenCalledWith('sk-live-123');
    expect(markDirty).toHaveBeenCalled();
  });

  it('turns the API key visibility toggle into a state flip, not a local secret', async () => {
    const setSyncApiKeyVisible = vi.fn();
    renderSection({ sync: SYNCED, syncApiKey: 'sk-live-123', syncApiKeyVisible: false, setSyncApiKeyVisible });
    const eye = screen.getByRole('button', { name: 'Show API key' });
    fireEvent.click(eye);
    // The flip is an updater, so two presses in one tick toggle twice rather than twice
    // to the same value — the ref-free form the parent owns.
    expect(setSyncApiKeyVisible).toHaveBeenCalledTimes(1);
    const updater = setSyncApiKeyVisible.mock.calls[0]![0] as (v: boolean) => boolean;
    expect(updater(false)).toBe(true);
    expect(updater(true)).toBe(false);
  });

  it('names the pulled counts in the success toast', async () => {
    const syncPull = vi.fn().mockResolvedValue({ products_pulled: 5, tax_rates_pulled: 2, users_pulled: 1, error: undefined });
    const addToast = vi.fn();
    renderSection({ sync: SYNCED, syncPull, addToast });
    fireEvent.click(screen.getByText('Pull from Server'));
    await waitFor(() => expect(screen.getByRole('dialog')).toBeInTheDocument());
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Pull from Server' }));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith({
        message: 'Pulled 5 products, 2 tax rates, 1 users from server',
        type: 'success',
      }),
    );
  });
  it('surfaces the error a sync run returns without throwing', async () => {
    // syncRun can ANSWER with an error field; resolving is not success. ADR sync-plan-
    // gating puts plan_required first, so the plain error arm needs its own answer.
    const syncRun = vi.fn().mockResolvedValue({ synced: 0, failed: 3, error: 'three rows rejected' });
    const addToast = vi.fn();
    renderSection({ sync: SYNCED, syncRun, addToast });
    fireEvent.click(screen.getByText('Sync Now'));
    await waitFor(() =>
      expect(addToast).toHaveBeenCalledWith({ message: 'three rows rejected', type: 'error' }),
    );
    expect(addToast).not.toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
  });
});
