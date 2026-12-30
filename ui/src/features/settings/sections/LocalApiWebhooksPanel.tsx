import { useCallback, useEffect, useState } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { useToast } from '@/components/Toast';
import { Button } from '@/components/Button';
import {
  createLocalApiWebhookScoped,
  listLocalApiWebhooksScoped,
  updateLocalApiWebhookScoped,
  setLocalApiWebhookActiveScoped,
  rotateLocalApiWebhookSecretScoped,
  deleteLocalApiWebhookScoped,
  pingLocalApiWebhookScoped,
  listLocalApiWebhookDeliveriesScoped,
  requeueLocalApiWebhookDeliveryScoped,
  type WebhookEndpointDto,
  type CreatedWebhookDto,
  type WebhookPingDto,
  type WebhookDeliveryDto,
} from '@/api/localApi';
import { isTabletShell } from '@/utils/shellKind';
import { ShownOnceSecret } from './LocalApiKeysPanel';
import { datePart, operatorErrorMessage } from './localApiShared';

/** The subscribable events (ADR-89 D2 + section 9 v1.1); ping is a test action, not a subscription. */
const WEBHOOK_EVENTS = [
  { type: 'sale.completed', labelId: 'settings-local-api-webhooks-event-sale-completed' },
  { type: 'sale.voided', labelId: 'settings-local-api-webhooks-event-sale-voided' },
  { type: 'refund.created', labelId: 'settings-local-api-webhooks-event-refund-created' },
  { type: 'stock.changed', labelId: 'settings-local-api-webhooks-event-stock-changed' },
  { type: 'stock.low', labelId: 'settings-local-api-webhooks-event-stock-low' },
  { type: 'product.updated', labelId: 'settings-local-api-webhooks-event-product-updated' },
  { type: 'product.deleted', labelId: 'settings-local-api-webhooks-event-product-deleted' },
] as const;

const DELIVERY_LOG_LIMIT = 50;

/**
 * Settings → Local API → Webhooks (ADR-89 D8/D9, slice 5): outbound
 * sale/refund/stock/product events to operator-registered endpoints. Rendered
 * whenever the status has loaded — including while the loopback
 * server is stopped, because webhooks are a separate outbound path
 * and pausing/deleting a compromised endpoint must not require
 * enabling anything first. For the same reason there is no
 * invalidate nonce: rotating the install secret deliberately does
 * not rotate webhook secrets or pause endpoints (D9), and the copy
 * below says so where the operator can see it.
 *
 * Creation is the consent act (D1): the form names the destination
 * class and the minimised data classes before the create button,
 * and the private class carries its explicit plain-HTTP warning.
 * The signing secret is shown exactly once through the keys
 * panel's ShownOnceSecret, whose dismiss/Escape clears the
 * plaintext from the DOM.
 */
export default function LocalApiWebhooksPanel({
  sessionToken,
  storeId,
  storeName,
  onCopy,
}: {
  sessionToken: string | null;
  storeId: string;
  storeName: string | null;
  onCopy: (text: string, okKey: string) => void;
}) {
  const { l10n } = useLocalization();
  const { addToast } = useToast();

  const [endpoints, setEndpoints] = useState<WebhookEndpointDto[]>([]);
  const [deliveries, setDeliveries] = useState<WebhookDeliveryDto[]>([]);
  const [created, setCreated] = useState<CreatedWebhookDto | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [pingResults, setPingResults] = useState<Record<string, WebhookPingDto>>({});
  const [confirmRotateId, setConfirmRotateId] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  // Create/edit share one form; editingId switches the submit door.
  const [editingId, setEditingId] = useState<string | null>(null);
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  const [destinationClass, setDestinationClass] = useState('public_https');
  // No preselected events: subscribing is part of the consent act,
  // so this starts (and resets) empty, like the keys preset picker.
  const [eventTypes, setEventTypes] = useState<string[]>([]);

  // Desktop-only doors, same site-guard shape as LocalApiSection:
  // verify-ipc-parity.py grades each call site, and naming the shell
  // predicate at the site is the shape its shell-blind leg reads.
  const loadEndpoints = useCallback(async () => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) return;
      try {
        setEndpoints(await listLocalApiWebhooksScoped(sessionToken, storeId));
      } catch {
        addToast({
          message: l10n.getString('settings-local-api-webhooks-load-failed'),
          type: 'error',
        });
      }
    }
  }, [sessionToken, storeId, l10n, addToast]);

  const loadDeliveries = useCallback(async () => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) return;
      try {
        setDeliveries(
          await listLocalApiWebhookDeliveriesScoped(
            sessionToken, storeId, null, DELIVERY_LOG_LIMIT,
          ),
        );
      } catch {
        addToast({
          message: l10n.getString('settings-local-api-webhooks-deliveries-load-failed'),
          type: 'error',
        });
      }
    }
  }, [sessionToken, storeId, l10n, addToast]);

  useEffect(() => {
    void loadEndpoints();
    void loadDeliveries();
  }, [loadEndpoints, loadDeliveries]);

  const resetForm = () => {
    setEditingId(null);
    setName('');
    setUrl('');
    setDestinationClass('public_https');
    setEventTypes([]);
  };

  const onSubmitForm = async () => {
    if (isTabletShell()) {
      return;
    } else {
      // REPORT, not a silent return: the session can lapse while this
      // panel is open, and a click that does nothing reads as a broken
      // button (the LanPeersSection shape).
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      const trimmedName = name.trim();
      const trimmedUrl = url.trim();
      if (!trimmedName || !trimmedUrl || eventTypes.length === 0) return;
      setBusy('form');
      setError(null);
      try {
        if (editingId) {
          await updateLocalApiWebhookScoped(sessionToken, editingId, {
            name: trimmedName,
            url: trimmedUrl,
            destinationClass,
            eventTypes,
          });
          resetForm();
        } else {
          const result = await createLocalApiWebhookScoped(sessionToken, {
            storeId,
            name: trimmedName,
            url: trimmedUrl,
            destinationClass,
            eventTypes,
          });
          setCreated(result);
          resetForm();
        }
        void loadEndpoints();
      } catch (err) {
        // Tier/cap refusals surface their operator message inline —
        // a generic toast would hide the remedy (upgrade / disable).
        setError(
          operatorErrorMessage(
            err,
            l10n.getString(
              editingId
                ? 'settings-local-api-webhooks-update-failed'
                : 'settings-local-api-webhooks-create-failed',
            ),
          ),
        );
      } finally {
        setBusy(null);
      }
    }
  };

  const onEdit = (endpoint: WebhookEndpointDto) => {
    setEditingId(endpoint.id);
    setName(endpoint.name);
    setUrl(endpoint.url);
    setDestinationClass(endpoint.destinationClass);
    setEventTypes(endpoint.eventTypes.filter((t) => t !== 'ping'));
    setError(null);
  };

  const onSetActive = async (endpoint: WebhookEndpointDto, active: boolean) => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setBusy(`active:${endpoint.id}`);
      setError(null);
      try {
        await setLocalApiWebhookActiveScoped(sessionToken, endpoint.id, active);
        void loadEndpoints();
      } catch (err) {
        setError(
          operatorErrorMessage(
            err,
            l10n.getString('settings-local-api-webhooks-active-failed'),
          ),
        );
      } finally {
        setBusy(null);
      }
    }
  };

  const onRotate = async (endpoint: WebhookEndpointDto) => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setBusy(`rotate:${endpoint.id}`);
      setError(null);
      try {
        setCreated(await rotateLocalApiWebhookSecretScoped(sessionToken, endpoint.id));
        setConfirmRotateId(null);
        void loadEndpoints();
      } catch (err) {
        setError(
          operatorErrorMessage(
            err,
            l10n.getString('settings-local-api-webhooks-rotate-failed'),
          ),
        );
      } finally {
        setBusy(null);
      }
    }
  };

  const onDelete = async (endpoint: WebhookEndpointDto) => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setBusy(`delete:${endpoint.id}`);
      setError(null);
      try {
        await deleteLocalApiWebhookScoped(sessionToken, endpoint.id);
        setConfirmDeleteId(null);
        if (editingId === endpoint.id) resetForm();
        addToast({
          message: l10n.getString('settings-local-api-webhooks-delete-done'),
          type: 'success',
        });
        void loadEndpoints();
        void loadDeliveries();
      } catch (err) {
        setError(
          operatorErrorMessage(
            err,
            l10n.getString('settings-local-api-webhooks-delete-failed'),
          ),
        );
      } finally {
        setBusy(null);
      }
    }
  };

  const onPing = async (endpoint: WebhookEndpointDto) => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setBusy(`ping:${endpoint.id}`);
      setError(null);
      try {
        const result = await pingLocalApiWebhookScoped(sessionToken, endpoint.id);
        setPingResults((prev) => ({ ...prev, [endpoint.id]: result }));
        void loadEndpoints();
        void loadDeliveries();
      } catch (err) {
        setError(
          operatorErrorMessage(
            err,
            l10n.getString('settings-local-api-webhooks-ping-failed'),
          ),
        );
      } finally {
        setBusy(null);
      }
    }
  };

  const onRequeue = async (delivery: WebhookDeliveryDto) => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setBusy(`requeue:${delivery.id}`);
      setError(null);
      try {
        await requeueLocalApiWebhookDeliveryScoped(sessionToken, delivery.id);
        addToast({
          message: l10n.getString('settings-local-api-webhooks-requeue-done'),
          type: 'success',
        });
        void loadDeliveries();
        void loadEndpoints();
      } catch (err) {
        setError(
          operatorErrorMessage(
            err,
            l10n.getString('settings-local-api-webhooks-requeue-failed'),
          ),
        );
      } finally {
        setBusy(null);
      }
    }
  };

  const classLabel = (cls: string) =>
    l10n.getString(
      cls === 'private'
        ? 'settings-local-api-webhooks-class-private'
        : 'settings-local-api-webhooks-class-public',
    );

  const stateLabel = (endpoint: WebhookEndpointDto): string => {
    if (endpoint.active) return l10n.getString('settings-local-api-webhooks-active');
    switch (endpoint.pauseReason) {
      case 'http_410':
        return l10n.getString('settings-local-api-webhooks-paused-http-410');
      case 'licence':
        return l10n.getString('settings-local-api-webhooks-paused-licence');
      case 'tier':
        return l10n.getString('settings-local-api-webhooks-paused-tier');
      case null:
      case undefined:
      case '':
      case 'pause':
        return l10n.getString('settings-local-api-webhooks-paused');
      default:
        return l10n.getString('settings-local-api-webhooks-paused-reason', {
          reason: endpoint.pauseReason,
        });
    }
  };

  const deliveryStatusLabel = (status: string): string => {
    switch (status) {
      case 'pending':
        return l10n.getString('settings-local-api-webhooks-delivery-pending');
      case 'delivering':
        return l10n.getString('settings-local-api-webhooks-delivery-delivering');
      case 'delivered':
        return l10n.getString('settings-local-api-webhooks-delivery-delivered');
      case 'dead_letter':
        return l10n.getString('settings-local-api-webhooks-delivery-dead-letter');
      case 'cancelled':
        return l10n.getString('settings-local-api-webhooks-delivery-cancelled');
      default:
        return status;
    }
  };

  const endpointName = (endpointId: string) =>
    endpoints.find((e) => e.id === endpointId)?.name ?? endpointId;

  const submitDisabled =
    busy === 'form' || !name.trim() || !url.trim() || eventTypes.length === 0;

  return (
    <div data-testid="local-api-webhooks-panel">
      <div className="settings-field settings-field--horizontal">
        <h3 className="settings-label">
          <Localized id="settings-local-api-webhooks-title">
            <span>Webhooks</span>
          </Localized>
        </h3>
        <span className="settings-field-input-wrap">
          <p className="settings-hint">
            <Localized id="settings-local-api-webhooks-intro">
              <span>
                Send sale and refund events to your own server as they happen. Nothing is
                sent until you create an endpoint, and each endpoint&apos;s signing secret
                is shown only once.
              </span>
            </Localized>
          </p>
          {storeName && (
            <p className="settings-hint">
              <Localized id="settings-local-api-webhooks-store" vars={{ store: storeName }}>
                <span>Webhooks for {storeName}</span>
              </Localized>
            </p>
          )}
          <p className="settings-hint">
            <Localized id="settings-local-api-webhooks-tier-note">
              <span>
                Webhooks need the Pro plan (up to 5 active endpoints per store) or
                Premium/Enterprise (up to 20). On a lower plan, creating or enabling an
                endpoint is refused and existing endpoints stay paused, never deleted.
              </span>
            </Localized>
          </p>
          <p className="settings-hint">
            <Localized id="settings-local-api-webhooks-install-rotate-note">
              <span>
                Rotating the Local API install secret does not rotate webhook secrets,
                pause endpoints, or cancel deliveries — webhook secrets have their own
                rotation below.
              </span>
            </Localized>
          </p>
        </span>
      </div>

      {error && (
        <p
          className="settings-hint settings-hint--error"
          role="alert"
          data-testid="local-api-webhooks-error"
        >
          {error}
        </p>
      )}

      {endpoints.length === 0 ? (
        <p className="settings-hint">
          <Localized id="settings-local-api-webhooks-empty">
            <span>No webhook endpoints for this store yet.</span>
          </Localized>
        </p>
      ) : (
        endpoints.map((endpoint) => (
          <WebhookEndpointRow
            key={endpoint.id}
            endpoint={endpoint}
            ping={pingResults[endpoint.id]}
            busy={busy}
            confirmRotateId={confirmRotateId}
            confirmDeleteId={confirmDeleteId}
            setConfirmRotateId={setConfirmRotateId}
            setConfirmDeleteId={setConfirmDeleteId}
            onEdit={onEdit}
            onSetActive={onSetActive}
            onRotate={onRotate}
            onDelete={onDelete}
            onPing={onPing}
            classLabel={classLabel}
            stateLabel={stateLabel}
          />
        ))
      )}

      <WebhookEndpointForm
        name={name}
        setName={setName}
        url={url}
        setUrl={setUrl}
        destinationClass={destinationClass}
        setDestinationClass={setDestinationClass}
        eventTypes={eventTypes}
        setEventTypes={setEventTypes}
        editingId={editingId}
        busy={busy}
        submitDisabled={submitDisabled}
        onSubmitForm={onSubmitForm}
        resetForm={resetForm}
        classLabel={classLabel}
      />

      {created && (
        <ShownOnceSecret
          testId="local-api-webhook-secret-row"
          labelId="settings-local-api-webhooks-secret"
          copyId="settings-local-api-webhooks-copy"
          copiedId="settings-local-api-webhooks-copied"
          value={created.secret}
          onCopy={onCopy}
          onDismiss={() => setCreated(null)}
        />
      )}

      <div className="settings-field settings-field--horizontal">
        <h3 className="settings-label">
          <Localized id="settings-local-api-webhooks-deliveries-title">
            <span>Delivery log</span>
          </Localized>
        </h3>
        <span className="settings-field-input-wrap">
          <Button variant="ghost" onClick={() => void loadDeliveries()}>
            <Localized id="settings-local-api-webhooks-deliveries-refresh">
              <span>Refresh deliveries</span>
            </Localized>
          </Button>
        </span>
      </div>

      {deliveries.length === 0 ? (
        <p className="settings-hint">
          <Localized id="settings-local-api-webhooks-deliveries-empty">
            <span>No deliveries yet.</span>
          </Localized>
        </p>
      ) : (
        deliveries.map((delivery) => (
          <WebhookDeliveryRow
            key={delivery.id}
            delivery={delivery}
            busy={busy}
            endpointName={endpointName}
            deliveryStatusLabel={deliveryStatusLabel}
            onRequeue={onRequeue}
          />
        ))
      )}
    </div>
  );
}

function WebhookEndpointRow(props: {
  endpoint: WebhookEndpointDto;
  ping: WebhookPingDto | undefined;
  busy: string | null;
  confirmRotateId: string | null;
  confirmDeleteId: string | null;
  setConfirmRotateId: (id: string | null) => void;
  setConfirmDeleteId: (id: string | null) => void;
  onEdit: (endpoint: WebhookEndpointDto) => void;
  onSetActive: (endpoint: WebhookEndpointDto, active: boolean) => Promise<void>;
  onRotate: (endpoint: WebhookEndpointDto) => Promise<void>;
  onDelete: (endpoint: WebhookEndpointDto) => Promise<void>;
  onPing: (endpoint: WebhookEndpointDto) => Promise<void>;
  classLabel: (cls: string) => string;
  stateLabel: (endpoint: WebhookEndpointDto) => string;
}) {
  const { l10n } = useLocalization();
  const {
    endpoint, ping, busy, confirmRotateId, confirmDeleteId, setConfirmRotateId,
    setConfirmDeleteId, onEdit, onSetActive, onRotate, onDelete, onPing,
    classLabel, stateLabel,
  } = props;
  return (
  <div
    key={endpoint.id}
    className="settings-field settings-field--horizontal"
    data-testid="local-api-webhook-row"
  >
    <span className="settings-label">{endpoint.name}</span>
    <span className="settings-field-input-wrap">
      <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
        <span>{endpoint.host}</span>
        <span className="settings-hint">{classLabel(endpoint.destinationClass)}</span>
        <span>{endpoint.eventTypes.join(', ')}</span>
        <span>{endpoint.secretPrefix}…</span>
      </div>
      <p className="settings-hint">{stateLabel(endpoint)}</p>
      <p className="settings-hint">
        {endpoint.lastSuccessAt
          ? l10n.getString('settings-local-api-webhooks-last-success', {
              date: datePart(endpoint.lastSuccessAt),
            })
          : `${l10n.getString('settings-local-api-webhooks-last-success', {
              date: l10n.getString('settings-local-api-webhooks-never'),
            })}`}
        {' · '}
        {endpoint.lastFailureAt
          ? l10n.getString('settings-local-api-webhooks-last-failure', {
              date: datePart(endpoint.lastFailureAt),
            })
          : l10n.getString('settings-local-api-webhooks-last-failure', {
              date: l10n.getString('settings-local-api-webhooks-never'),
            })}
        {endpoint.consecutiveDeadLetters > 0 && (
          <>
            {' · '}
            {l10n.getString('settings-local-api-webhooks-dead-letters', {
              count: endpoint.consecutiveDeadLetters,
            })}
          </>
        )}
      </p>
      {ping && (
        <p className="settings-hint" data-testid="local-api-webhook-ping-result">
          {ping.delivered
            ? l10n.getString('settings-local-api-webhooks-ping-delivered')
            : l10n.getString('settings-local-api-webhooks-ping-not-delivered', {
                reason: ping.reason,
              })}
        </p>
      )}
      {confirmRotateId === endpoint.id ? (
        <>
          <p className="settings-hint">
            <Localized id="settings-local-api-webhooks-rotate-warning">
              <span>
                Rotating replaces the signing secret immediately with no grace
                period: the receiver must be updated with the new secret or every
                delivery will fail signature checks.
              </span>
            </Localized>
          </p>
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            <Button
              variant="ghost"
              loading={busy === `rotate:${endpoint.id}`}
              onClick={() => void onRotate(endpoint)}
            >
              <Localized id="settings-local-api-webhooks-rotate-confirm">
                <span>Confirm rotate</span>
              </Localized>
            </Button>
            <Button variant="ghost" onClick={() => setConfirmRotateId(null)}>
              <Localized id="settings-local-api-webhooks-cancel">
                <span>Cancel</span>
              </Localized>
            </Button>
          </div>
        </>
      ) : confirmDeleteId === endpoint.id ? (
        <>
          <p className="settings-hint">
            <Localized id="settings-local-api-webhooks-delete-warning">
              <span>
                Delete this endpoint? Pending deliveries for it will stop and
                cannot be resumed.
              </span>
            </Localized>
          </p>
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            <Button
              variant="ghost"
              loading={busy === `delete:${endpoint.id}`}
              onClick={() => void onDelete(endpoint)}
            >
              <Localized id="settings-local-api-webhooks-delete-confirm">
                <span>Confirm delete</span>
              </Localized>
            </Button>
            <Button variant="ghost" onClick={() => setConfirmDeleteId(null)}>
              <Localized id="settings-local-api-webhooks-cancel">
                <span>Cancel</span>
              </Localized>
            </Button>
          </div>
        </>
      ) : (
        <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
          <Button variant="ghost" onClick={() => onEdit(endpoint)}>
            <Localized id="settings-local-api-webhooks-edit">
              <span>Edit</span>
            </Localized>
          </Button>
          <Button
            variant="ghost"
            loading={busy === `active:${endpoint.id}`}
            onClick={() => void onSetActive(endpoint, !endpoint.active)}
          >
            <Localized
              id={
                endpoint.active
                  ? 'settings-local-api-webhooks-disable'
                  : 'settings-local-api-webhooks-enable'
              }
            >
              <span>{endpoint.active ? 'Disable' : 'Enable'}</span>
            </Localized>
          </Button>
          <Button
            variant="ghost"
            loading={busy === `ping:${endpoint.id}`}
            disabled={!endpoint.active}
            onClick={() => void onPing(endpoint)}
          >
            <Localized id="settings-local-api-webhooks-ping">
              <span>Send test ping</span>
            </Localized>
          </Button>
          <Button variant="ghost" onClick={() => setConfirmRotateId(endpoint.id)}>
            <Localized id="settings-local-api-webhooks-rotate">
              <span>Rotate secret</span>
            </Localized>
          </Button>
          <Button variant="ghost" onClick={() => setConfirmDeleteId(endpoint.id)}>
            <Localized id="settings-local-api-webhooks-delete">
              <span>Delete</span>
            </Localized>
          </Button>
        </div>
      )}
    </span>
  </div>
  );
}

function WebhookEndpointForm(props: {
  name: string;
  setName: (value: string) => void;
  url: string;
  setUrl: (value: string) => void;
  destinationClass: string;
  setDestinationClass: (value: string) => void;
  eventTypes: string[];
  setEventTypes: (updater: (prev: string[]) => string[]) => void;
  editingId: string | null;
  busy: string | null;
  submitDisabled: boolean;
  onSubmitForm: () => Promise<void>;
  resetForm: () => void;
  classLabel: (cls: string) => string;
}) {
  const { l10n } = useLocalization();
  const {
    name, setName, url, setUrl, destinationClass, setDestinationClass,
    eventTypes, setEventTypes, editingId, busy, submitDisabled,
    onSubmitForm, resetForm, classLabel,
  } = props;
  return (
    <>
<div className="settings-field settings-field--horizontal">
  <label htmlFor="local-api-webhook-name" className="settings-label">
    {l10n.getString('settings-local-api-webhooks-name')}
  </label>
  <span className="settings-field-input-wrap">
    <Localized id="settings-local-api-webhooks-name-placeholder" attrs={{ placeholder: true }}>
      <input
        className="settings-input"
        type="text"
        id="local-api-webhook-name"
        placeholder="accounting-sync"
        maxLength={64}
        value={name}
        onChange={(e) => setName(e.target.value)}
      />
    </Localized>
  </span>
</div>

<div className="settings-field settings-field--horizontal">
  <label htmlFor="local-api-webhook-url" className="settings-label">
    {l10n.getString('settings-local-api-webhooks-url')}
  </label>
  <span className="settings-field-input-wrap">
    <Localized id="settings-local-api-webhooks-url-placeholder" attrs={{ placeholder: true }}>
      <input
        className="settings-input"
        type="url"
        id="local-api-webhook-url"
        placeholder="https://example.com/hooks/kasirmu"
        value={url}
        onChange={(e) => setUrl(e.target.value)}
      />
    </Localized>
  </span>
</div>

<div className="settings-field settings-field--horizontal">
  <label htmlFor="local-api-webhook-class" className="settings-label">
    {l10n.getString('settings-local-api-webhooks-class')}
  </label>
  <span className="settings-field-input-wrap">
    <select
      id="local-api-webhook-class"
      className="settings-input"
      value={destinationClass}
      onChange={(e) => setDestinationClass(e.target.value)}
    >
      <option value="public_https">{classLabel('public_https')}</option>
      <option value="private">{classLabel('private')}</option>
    </select>
    {destinationClass === 'private' && (
      <p className="settings-hint" data-testid="local-api-webhook-private-warning">
        <Localized id="settings-local-api-webhooks-class-private-warning">
          <span>
            Private destinations may use plain HTTP on your local network: event
            summaries and signatures travel unencrypted and anyone on that network
            can read or replay them. Prefer HTTPS where the receiver supports it.
          </span>
        </Localized>
      </p>
    )}
  </span>
</div>

<div className="settings-field settings-field--horizontal">
  <span className="settings-label">
    <Localized id="settings-local-api-webhooks-events">
      <span>Events</span>
    </Localized>
  </span>
  <span className="settings-field-input-wrap">
    {WEBHOOK_EVENTS.map((event) => (
      <label
        key={event.type}
        htmlFor={`local-api-webhook-event-${event.type}`}
        style={{ display: 'flex', gap: 8, alignItems: 'center' }}
      >
        <input
          id={`local-api-webhook-event-${event.type}`}
          type="checkbox"
          checked={eventTypes.includes(event.type)}
          onChange={(e) =>
            setEventTypes((prev) =>
              e.target.checked
                ? [...prev, event.type]
                : prev.filter((t) => t !== event.type),
            )
          }
        />
        <span>{l10n.getString(event.labelId)}</span>
      </label>
    ))}
    <p className="settings-hint" data-testid="local-api-webhook-consent">
      {l10n.getString('settings-local-api-webhooks-consent', {
        class: classLabel(destinationClass),
      })}
    </p>
    <div style={{ display: 'flex', gap: 8 }}>
      <Button
        variant="ghost"
        loading={busy === 'form'}
        disabled={submitDisabled}
        onClick={() => void onSubmitForm()}
      >
        <Localized
          id={
            editingId
              ? 'settings-local-api-webhooks-save'
              : 'settings-local-api-webhooks-create'
          }
        >
          <span>{editingId ? 'Save changes' : 'Create webhook'}</span>
        </Localized>
      </Button>
      {editingId && (
        <Button variant="ghost" disabled={busy === 'form'} onClick={resetForm}>
          <Localized id="settings-local-api-webhooks-cancel">
            <span>Cancel</span>
          </Localized>
        </Button>
      )}
    </div>
  </span>
</div>
    </>
  );
}

function WebhookDeliveryRow(props: {
  delivery: WebhookDeliveryDto;
  busy: string | null;
  endpointName: (endpointId: string) => string;
  deliveryStatusLabel: (status: string) => string;
  onRequeue: (delivery: WebhookDeliveryDto) => Promise<void>;
}) {
  const { l10n } = useLocalization();
  const { delivery, busy, endpointName, deliveryStatusLabel, onRequeue } = props;
  return (
  <div
    className="settings-field settings-field--horizontal"
    data-testid="local-api-webhook-delivery-row"
  >
    <span className="settings-label">{delivery.eventType}</span>
    <span className="settings-field-input-wrap">
      <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
        <span>{endpointName(delivery.endpointId)}</span>
        <span>{deliveryStatusLabel(delivery.status)}</span>
        <span>
          {l10n.getString('settings-local-api-webhooks-delivery-attempts', {
            count: delivery.attempts,
          })}
        </span>
      </div>
      <p className="settings-hint">
        {datePart(delivery.createdAt)}
        {delivery.nextAttemptAt && delivery.status === 'pending' && (
          <>
            {' · '}
            {l10n.getString('settings-local-api-webhooks-delivery-next-retry', {
              date: datePart(delivery.nextAttemptAt),
            })}
          </>
        )}
        {delivery.lastError && (
          <>
            {' · '}
            {l10n.getString('settings-local-api-webhooks-delivery-error', {
              code: delivery.lastError,
            })}
          </>
        )}
      </p>
      {delivery.status === 'dead_letter' && (
        <Button
          variant="ghost"
          loading={busy === `requeue:${delivery.id}`}
          onClick={() => void onRequeue(delivery)}
        >
          <Localized id="settings-local-api-webhooks-requeue">
            <span>Requeue</span>
          </Localized>
        </Button>
      )}
    </span>
  </div>
  );
}
