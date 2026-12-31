// ── LocalApiWebhooksPanel tests (ADR-89 slice 5) ───────────────────
//
// Covers: endpoint list states (active / http_410 / licence paused),
// create flow with consent + private-HTTP warning, shown-once secret
// dismiss/Escape clearing the plaintext, ping delivered/reason,
// delivery log + dead-letter requeue, and tier/cap refusal surfacing
// the operator message instead of a generic failure. The API client
// is mocked; the Rust doors are covered on the backend side.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, fireEvent, waitFor, within } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import type { ReactNode, ReactElement } from 'react';
import LocalApiWebhooksPanel from '@/features/settings/sections/LocalApiWebhooksPanel';

const apiMocks = vi.hoisted(() => ({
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

// Fluent stub: getString echoes a small dictionary, else the id with
// vars substituted into {var} holes (the LocalApiSection precedent).
const STRINGS: Record<string, string> = {
  'settings-local-api-webhooks-title': 'Webhooks',
  'settings-local-api-webhooks-intro': 'Send sale, refund, stock and product events to your own server.',
  'settings-local-api-webhooks-store': 'Webhooks for {store}',
  'settings-local-api-webhooks-empty': 'No webhook endpoints for this store yet.',
  'settings-local-api-webhooks-load-failed': 'Could not load webhook endpoints.',
  'settings-local-api-webhooks-tier-note': 'Webhooks need Pro (up to 5 active) or Premium/Enterprise (up to 20).',
  'settings-local-api-webhooks-install-rotate-note': 'Rotating the Local API install secret does not rotate webhook secrets or pause endpoints.',
  'settings-local-api-webhooks-name': 'Endpoint name',
  'settings-local-api-webhooks-name-placeholder': 'accounting-sync',
  'settings-local-api-webhooks-url': 'Destination URL',
  'settings-local-api-webhooks-url-placeholder': 'https://example.com/hooks/kasirmu',
  'settings-local-api-webhooks-class': 'Destination class',
  'settings-local-api-webhooks-class-public': 'Public HTTPS',
  'settings-local-api-webhooks-class-private': 'Private network (LAN)',
  'settings-local-api-webhooks-class-private-warning': 'Private destinations may use plain HTTP on your local network: event summaries and signatures travel unencrypted and anyone on that network can read or replay them. Prefer HTTPS where the receiver supports it.',
  'settings-local-api-webhooks-consent': 'Creating this endpoint sends the selected events to the destination above ({class}). Each event carries only a minimised summary — ids, status, totals, stock quantities, changed field names, currency and timestamps. No customer identity, sale lines or payment references are sent.',
  'settings-local-api-webhooks-events': 'Events',
  'settings-local-api-webhooks-event-sale-completed': 'Sale completed (sale.completed)',
  'settings-local-api-webhooks-event-sale-voided': 'Sale voided (sale.voided)',
  'settings-local-api-webhooks-event-refund-created': 'Refund created (refund.created)',
  'settings-local-api-webhooks-event-stock-changed': 'Stock changed (stock.changed)',
  'settings-local-api-webhooks-event-stock-low': 'Stock low (stock.low)',
  'settings-local-api-webhooks-event-product-updated': 'Product updated (product.updated)',
  'settings-local-api-webhooks-event-product-deleted': 'Product deleted (product.deleted)',
  'settings-local-api-webhooks-create': 'Create webhook',
  'settings-local-api-webhooks-create-failed': 'Could not create the webhook endpoint.',
  'settings-local-api-webhooks-edit': 'Edit',
  'settings-local-api-webhooks-save': 'Save changes',
  'settings-local-api-webhooks-cancel': 'Cancel',
  'settings-local-api-webhooks-update-failed': 'Could not update the webhook endpoint.',
  'settings-local-api-webhooks-active': 'Active',
  'settings-local-api-webhooks-paused': 'Paused',
  'settings-local-api-webhooks-paused-http-410': 'Paused — the receiver answered 410 Gone, so this subscription was disabled. Fix the receiver, then enable it again.',
  'settings-local-api-webhooks-paused-licence': 'Paused — the licence has lapsed past its grace period. Endpoints are paused, never deleted; delivery resumes after renewal for events still inside their retry window.',
  'settings-local-api-webhooks-paused-tier': 'Paused — the current plan does not include this endpoint. It is kept, not deleted; upgrade or disable another endpoint, then enable it.',
  'settings-local-api-webhooks-paused-reason': 'Paused ({reason})',
  'settings-local-api-webhooks-enable': 'Enable',
  'settings-local-api-webhooks-disable': 'Disable',
  'settings-local-api-webhooks-active-failed': 'Could not change the webhook endpoint state.',
  'settings-local-api-webhooks-last-success': 'Last success {date}',
  'settings-local-api-webhooks-last-failure': 'Last failure {date}',
  'settings-local-api-webhooks-never': 'never',
  'settings-local-api-webhooks-dead-letters': '{count} consecutive dead letters',
  'settings-local-api-webhooks-rotate': 'Rotate secret',
  'settings-local-api-webhooks-rotate-warning': 'Rotating replaces the signing secret immediately with no grace period: the receiver must be updated with the new secret or every delivery will fail signature checks.',
  'settings-local-api-webhooks-rotate-confirm': 'Confirm rotate',
  'settings-local-api-webhooks-rotate-failed': 'Could not rotate the webhook secret.',
  'settings-local-api-webhooks-delete': 'Delete',
  'settings-local-api-webhooks-delete-warning': 'Delete this endpoint? Pending deliveries for it will stop and cannot be resumed.',
  'settings-local-api-webhooks-delete-confirm': 'Confirm delete',
  'settings-local-api-webhooks-delete-done': 'Webhook endpoint deleted.',
  'settings-local-api-webhooks-delete-failed': 'Could not delete the webhook endpoint.',
  'settings-local-api-webhooks-ping': 'Send test ping',
  'settings-local-api-webhooks-ping-delivered': 'Test ping delivered.',
  'settings-local-api-webhooks-ping-not-delivered': 'Test ping was not delivered ({reason}).',
  'settings-local-api-webhooks-ping-failed': 'Could not send the test ping.',
  'settings-local-api-webhooks-secret': 'Webhook signing secret',
  'settings-local-api-webhooks-copy': 'Copy secret',
  'settings-local-api-webhooks-copied': 'Webhook secret copied.',
  'settings-local-api-secret-shown-once': 'Copy this secret now — it is shown only once and cannot be shown again.',
  'settings-local-api-secret-dismiss': 'Dismiss',
  'settings-local-api-webhooks-deliveries-title': 'Delivery log',
  'settings-local-api-webhooks-deliveries-empty': 'No deliveries yet.',
  'settings-local-api-webhooks-deliveries-load-failed': 'Could not load the delivery log.',
  'settings-local-api-webhooks-deliveries-refresh': 'Refresh deliveries',
  'settings-local-api-webhooks-delivery-pending': 'Pending',
  'settings-local-api-webhooks-delivery-delivering': 'Delivering',
  'settings-local-api-webhooks-delivery-delivered': 'Delivered',
  'settings-local-api-webhooks-delivery-dead-letter': 'Dead letter',
  'settings-local-api-webhooks-delivery-cancelled': 'Cancelled',
  'settings-local-api-webhooks-delivery-attempts': '{count} attempts',
  'settings-local-api-webhooks-delivery-next-retry': 'Next retry {date}',
  'settings-local-api-webhooks-delivery-error': 'Last error: {code}',
  'settings-local-api-webhooks-requeue': 'Requeue',
  'settings-local-api-webhooks-requeue-done': 'Delivery requeued.',
  'settings-local-api-webhooks-requeue-failed': 'Could not requeue the delivery.',
  'pos-toast-auth-required': 'Please sign in again to continue',
  'settings-local-api-keys-cancel': 'Cancel',
  'settings-local-api-keys-create': 'Create API key',
  'settings-local-api-keys-create-failed': 'Could not create the API key.',
  'settings-local-api-keys-created': 'Created {date}',
  'settings-local-api-keys-empty': 'No API keys for this store yet.',
  'settings-local-api-keys-expires': 'Expires {date}',
  'settings-local-api-keys-expiry': 'Expires',
  'settings-local-api-keys-expiry-365': 'After 365 days',
  'settings-local-api-keys-expiry-90': 'After 90 days',
  'settings-local-api-keys-expiry-never': 'Never expires',
  'settings-local-api-keys-expiry-never-warning': 'A key that never expires stays valid until you revoke it. Prefer an expiry unless the integration cannot be updated.',
  'settings-local-api-keys-intro': 'Named keys for integrations. Each key works for one store, can be revoked on its own, and its secret is shown only once when created.',
  'settings-local-api-keys-last-used': 'Last used {date}',
  'settings-local-api-keys-load-failed': 'Could not load API keys.',
  'settings-local-api-keys-name': 'Key name',
  'settings-local-api-keys-name-placeholder': 'accounting-export',
  'settings-local-api-keys-never-used': 'Never used',
  'settings-local-api-keys-preset': 'Access preset',
  'settings-local-api-keys-preset-choose': 'Choose a preset…',
  'settings-local-api-keys-revoke': 'Revoke',
  'settings-local-api-keys-revoke-all': 'Revoke all keys',
  'settings-local-api-keys-revoke-all-confirm': 'Confirm revoke all',
  'settings-local-api-keys-revoke-all-done': '{count} API keys revoked.',
  'settings-local-api-keys-revoke-all-failed': 'Could not revoke all API keys.',
  'settings-local-api-keys-revoke-all-warning': 'Revoke every live API key for this store? Integrations using them will stop working immediately.',
  'settings-local-api-keys-revoke-confirm': 'Confirm revoke',
  'settings-local-api-keys-revoke-done': 'API key revoked.',
  'settings-local-api-keys-revoke-failed': 'Could not revoke the API key.',
  'settings-local-api-keys-revoke-warning': 'Revoke this key? Integrations using it will stop working immediately.',
  'settings-local-api-keys-revoked': 'Revoked',
  'settings-local-api-keys-store': 'Keys for {store}',
  'settings-local-api-keys-title': 'API keys',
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

const ENDPOINT = {
  id: 'wh-1', storeId: 'store-1', name: 'accounting', url: 'https://example.com/hooks',
  host: 'example.com', destinationClass: 'public_https',
  eventTypes: ['sale.completed', 'refund.created'], secretPrefix: 'whsec_ab12cd',
  active: true, pauseReason: null, createdAt: '2026-12-01T10:00:00Z',
  updatedAt: '2026-12-01T10:00:00Z', createdBy: 'owner-1',
  lastSuccessAt: '2026-12-29T10:00:00Z', lastFailureAt: null, consecutiveDeadLetters: 0,
};
const ENDPOINT_410 = {
  ...ENDPOINT, id: 'wh-2', name: 'gone-receiver', host: 'hooks.example.org',
  url: 'https://hooks.example.org/x', active: false, pauseReason: 'http_410',
  lastSuccessAt: null, lastFailureAt: '2026-12-28T10:00:00Z', consecutiveDeadLetters: 3,
};
const ENDPOINT_LAPSED = {
  ...ENDPOINT, id: 'wh-3', name: 'lapsed', active: false, pauseReason: 'licence', lastSuccessAt: null,
};
const CREATED = {
  endpoint: { ...ENDPOINT, id: 'wh-9', name: 'new-hook' },
  secret: 'whsec_0123456789abcdef0123456789abcdef',
};
const DEAD_DELIVERY = {
  id: 'del-1', endpointId: 'wh-1', eventId: 'evt-1', eventType: 'sale.completed',
  entityId: 'sale-1', status: 'dead_letter', attempts: 9, nextAttemptAt: null,
  lastError: 'http_500', createdAt: '2026-12-20T10:00:00Z', updatedAt: '2026-12-27T10:00:00Z',
};
const PENDING_DELIVERY = {
  ...DEAD_DELIVERY, id: 'del-2', eventId: 'evt-2', status: 'pending', attempts: 2,
  nextAttemptAt: '2026-12-30T11:00:00Z', lastError: 'timeout',
};

function renderPanel() {
  return render(
    <Wrapper>
      <LocalApiWebhooksPanel
        sessionToken="test-token"
        storeId="store-1"
        storeName="Main"
        onCopy={vi.fn()}
      />
    </Wrapper>,
  );
}

beforeEach(() => {
  shellBox.tablet = false;
  apiMocks.listLocalApiWebhooksScoped.mockResolvedValue([]);
  apiMocks.listLocalApiWebhookDeliveriesScoped.mockResolvedValue([]);
  apiMocks.createLocalApiWebhookScoped.mockResolvedValue(CREATED);
  apiMocks.updateLocalApiWebhookScoped.mockResolvedValue(ENDPOINT);
  apiMocks.setLocalApiWebhookActiveScoped.mockResolvedValue({ ...ENDPOINT, active: false });
  apiMocks.rotateLocalApiWebhookSecretScoped.mockResolvedValue(CREATED);
  apiMocks.deleteLocalApiWebhookScoped.mockResolvedValue(true);
  apiMocks.pingLocalApiWebhookScoped.mockResolvedValue({
    endpointId: 'wh-1', validated: true, delivered: true, reason: 'delivered',
  });
  apiMocks.requeueLocalApiWebhookDeliveryScoped.mockResolvedValue({
    ...DEAD_DELIVERY, status: 'pending', attempts: 0,
  });
});

afterEach(() => {
  vi.clearAllMocks();
});

describe('LocalApiWebhooksPanel', () => {
  it('lists endpoints with host, class, events, state and health', async () => {
    apiMocks.listLocalApiWebhooksScoped.mockResolvedValue([ENDPOINT, ENDPOINT_410, ENDPOINT_LAPSED]);
    renderPanel();
    await waitFor(() => expect(screen.getAllByTestId('local-api-webhook-row')).toHaveLength(3));
    expect(screen.getByText('accounting')).toBeInTheDocument();
    expect(screen.getAllByText('example.com').length).toBeGreaterThan(0);
    expect(screen.getAllByText(/Public HTTPS/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/sale\.completed/).length).toBeGreaterThan(0);
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.getByText(/410 Gone/)).toBeInTheDocument();
    expect(screen.getByText(/licence has lapsed/)).toBeInTheDocument();
    expect(screen.getByText(/Last success 2026-12-29/)).toBeInTheDocument();
    expect(screen.getByText(/3 consecutive dead letters/)).toBeInTheDocument();
    // D9: install-secret rotation explicitly does not touch webhooks.
    expect(screen.getByText(/does not rotate webhook secrets/)).toBeInTheDocument();
  });

  it('create flow: consent copy, private warning, shown-once secret cleared on Escape', async () => {
    renderPanel();
    await waitFor(() => expect(screen.getByText(/No webhook endpoints/)).toBeInTheDocument());
    // Consent names the class and the minimised data classes.
    expect(screen.getByTestId('local-api-webhook-consent')).toHaveTextContent(/Public HTTPS/);
    expect(screen.getByTestId('local-api-webhook-consent')).toHaveTextContent(/minimised summary/);
    expect(screen.getByTestId('local-api-webhook-consent')).toHaveTextContent(/No customer identity/);
    expect(screen.queryByTestId('local-api-webhook-private-warning')).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('Destination class'), { target: { value: 'private' } });
    expect(screen.getByTestId('local-api-webhook-private-warning')).toHaveTextContent(/plain HTTP/);
    expect(screen.getByTestId('local-api-webhook-consent')).toHaveTextContent(/Private network/);

    fireEvent.change(screen.getByLabelText('Endpoint name'), { target: { value: 'lan-hook' } });
    fireEvent.change(screen.getByLabelText('Destination URL'), {
      target: { value: 'http://192.168.1.20:8080/hook' },
    });
    fireEvent.click(screen.getByLabelText(/Sale completed/));
    // ADR-89 section 9 v1.1 events are subscribable from the panel.
    fireEvent.click(screen.getByLabelText(/Stock changed/));
    fireEvent.click(screen.getByLabelText(/Stock low/));
    fireEvent.click(screen.getByLabelText(/Product updated/));
    fireEvent.click(screen.getByLabelText(/Product deleted/));
    fireEvent.click(screen.getByText('Create webhook'));

    await waitFor(() =>
      expect(apiMocks.createLocalApiWebhookScoped).toHaveBeenCalledWith('test-token', {
        storeId: 'store-1',
        name: 'lan-hook',
        url: 'http://192.168.1.20:8080/hook',
        destinationClass: 'private',
        eventTypes: ['sale.completed', 'stock.changed', 'stock.low', 'product.updated', 'product.deleted'],
      }),
    );
    const secretInput = await screen.findByDisplayValue(CREATED.secret);
    fireEvent.keyDown(secretInput, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByDisplayValue(CREATED.secret)).not.toBeInTheDocument());
    expect(document.body.innerHTML).not.toContain(CREATED.secret);
  });

  it('shown-once secret dismiss clears the plaintext from the DOM', async () => {
    apiMocks.listLocalApiWebhooksScoped.mockResolvedValue([ENDPOINT]);
    renderPanel();
    await waitFor(() => expect(screen.getByTestId('local-api-webhook-row')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Rotate secret'));
    expect(screen.getByText(/no grace period/)).toBeInTheDocument();
    fireEvent.click(screen.getByText('Confirm rotate'));
    await waitFor(() =>
      expect(apiMocks.rotateLocalApiWebhookSecretScoped).toHaveBeenCalledWith('test-token', 'wh-1'),
    );
    expect(await screen.findByDisplayValue(CREATED.secret)).toBeInTheDocument();
    fireEvent.click(screen.getByText('Dismiss'));
    await waitFor(() => expect(screen.queryByDisplayValue(CREATED.secret)).not.toBeInTheDocument());
    expect(document.body.innerHTML).not.toContain(CREATED.secret);
  });

  it('tier refusal on create surfaces the operator cap message, not a generic failure', async () => {
    apiMocks.createLocalApiWebhookScoped.mockRejectedValueOnce(
      new Error('webhooks are not available on the current subscription tier (active webhook endpoint cap is 0); upgrade to Pro or above to register endpoints'),
    );
    renderPanel();
    await waitFor(() => expect(screen.getByText(/No webhook endpoints/)).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText('Endpoint name'), { target: { value: 'hook' } });
    fireEvent.change(screen.getByLabelText('Destination URL'), {
      target: { value: 'https://example.com/hook' },
    });
    fireEvent.click(screen.getByLabelText(/Refund created/));
    fireEvent.click(screen.getByText('Create webhook'));
    const alert = await screen.findByTestId('local-api-webhooks-error');
    expect(alert).toHaveTextContent(/upgrade to Pro or above/);
    expect(screen.queryByDisplayValue(/whsec_/)).not.toBeInTheDocument();
  });

  it('ping shows the delivered result and the stable reason when not delivered', async () => {
    apiMocks.listLocalApiWebhooksScoped.mockResolvedValue([ENDPOINT]);
    renderPanel();
    await waitFor(() => expect(screen.getByTestId('local-api-webhook-row')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Send test ping'));
    await waitFor(() =>
      expect(apiMocks.pingLocalApiWebhookScoped).toHaveBeenCalledWith('test-token', 'wh-1'),
    );
    expect(await screen.findByTestId('local-api-webhook-ping-result')).toHaveTextContent(/delivered/);

    apiMocks.pingLocalApiWebhookScoped.mockResolvedValueOnce({
      endpointId: 'wh-1', validated: true, delivered: false, reason: 'http_500',
    });
    fireEvent.click(screen.getByText('Send test ping'));
    await waitFor(() =>
      expect(screen.getByTestId('local-api-webhook-ping-result')).toHaveTextContent(/http_500/),
    );
  });

  it('delivery log shows status/attempts/retry/error and requeues dead letters', async () => {
    apiMocks.listLocalApiWebhooksScoped.mockResolvedValue([ENDPOINT]);
    apiMocks.listLocalApiWebhookDeliveriesScoped.mockResolvedValue([DEAD_DELIVERY, PENDING_DELIVERY]);
    renderPanel();
    await waitFor(() => expect(screen.getAllByTestId('local-api-webhook-delivery-row')).toHaveLength(2));
    expect(apiMocks.listLocalApiWebhookDeliveriesScoped).toHaveBeenCalledWith(
      'test-token', 'store-1', null, 50,
    );
    const rows = screen.getAllByTestId('local-api-webhook-delivery-row');
    expect(within(rows[0] as HTMLElement).getByText(/Dead letter/)).toBeInTheDocument();
    expect(within(rows[0] as HTMLElement).getByText(/9 attempts/)).toBeInTheDocument();
    expect(within(rows[0] as HTMLElement).getByText(/http_500/)).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText(/Pending/)).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText(/Next retry 2026-12-30/)).toBeInTheDocument();
    // Only the dead letter offers requeue.
    expect(screen.getAllByText('Requeue')).toHaveLength(1);
    fireEvent.click(screen.getByText('Requeue'));
    await waitFor(() =>
      expect(apiMocks.requeueLocalApiWebhookDeliveryScoped).toHaveBeenCalledWith('test-token', 'del-1'),
    );
  });

  it('edit, disable and delete-confirm go through their doors', async () => {
    apiMocks.listLocalApiWebhooksScoped.mockResolvedValue([ENDPOINT]);
    renderPanel();
    await waitFor(() => expect(screen.getByTestId('local-api-webhook-row')).toBeInTheDocument());

    fireEvent.click(screen.getByText('Edit'));
    expect((screen.getByLabelText('Endpoint name') as HTMLInputElement).value).toBe('accounting');
    fireEvent.change(screen.getByLabelText('Endpoint name'), { target: { value: 'accounting-2' } });
    fireEvent.click(screen.getByText('Save changes'));
    await waitFor(() =>
      expect(apiMocks.updateLocalApiWebhookScoped).toHaveBeenCalledWith('test-token', 'wh-1', {
        name: 'accounting-2',
        url: 'https://example.com/hooks',
        destinationClass: 'public_https',
        eventTypes: ['sale.completed', 'refund.created'],
      }),
    );

    fireEvent.click(screen.getByText('Disable'));
    await waitFor(() =>
      expect(apiMocks.setLocalApiWebhookActiveScoped).toHaveBeenCalledWith('test-token', 'wh-1', false),
    );

    fireEvent.click(screen.getByText('Delete'));
    expect(screen.getByText(/Pending deliveries for it will stop/)).toBeInTheDocument();
    fireEvent.click(screen.getByText('Confirm delete'));
    await waitFor(() =>
      expect(apiMocks.deleteLocalApiWebhookScoped).toHaveBeenCalledWith('test-token', 'wh-1'),
    );
  });
});
