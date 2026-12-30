import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { useToast } from '@/components/Toast';
import { Button } from '@/components/Button';
import {
  createLocalApiKeyScoped,
  listLocalApiKeysScoped,
  revokeLocalApiKeyScoped,
  revokeAllLocalApiKeysScoped,
  type ApiKeyDto,
  type CreatedApiKeyDto,
} from '@/api/localApi';
import { isTabletShell } from '@/utils/shellKind';
import {
  LOCAL_API_PRESETS,
  localApiPresetByName,
  localApiPresetForPermissions,
} from './localApiPresets';
import { datePart } from './localApiShared';

/**
 * A secret shown exactly once (created API key plaintext, minted
 * token): read-only field that takes focus on appear, copy button,
 * and a dismiss that clears the caller's state so the plaintext
 * leaves the DOM. Escape dismisses too.
 */
export function ShownOnceSecret({
  testId,
  labelId,
  copyId,
  copiedId,
  value,
  onCopy,
  onDismiss,
  children,
}: {
  testId: string;
  labelId: string;
  copyId: string;
  copiedId: string;
  value: string;
  onCopy: (text: string, okKey: string) => void;
  onDismiss: () => void;
  children?: ReactNode;
}) {
  const { l10n } = useLocalization();
  const inputRef = useRef<HTMLInputElement>(null);
  const warningId = useId();

  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  return (
    <div className="settings-field settings-field--horizontal" data-testid={testId}>
      <span className="settings-label">
        <Localized id={labelId}>
          <span>Secret</span>
        </Localized>
      </span>
      <span className="settings-field-input-wrap">
        <div
          className="settings-input-wrap"
          style={{ display: 'flex', gap: 8, alignItems: 'center' }}
        >
          <input
            ref={inputRef}
            className="settings-input"
            type="text"
            readOnly
            value={value}
            aria-label={l10n.getString(labelId)}
            aria-describedby={warningId}
            onFocus={(e) => e.target.select()}
            onKeyDown={(e) => {
              if (e.key === 'Escape') onDismiss();
            }}
          />
          <Button variant="ghost" onClick={() => onCopy(value, copiedId)}>
            <Localized id={copyId}>
              <span>Copy</span>
            </Localized>
          </Button>
          <Button variant="ghost" onClick={onDismiss}>
            <Localized id="settings-local-api-secret-dismiss">
              <span>Dismiss</span>
            </Localized>
          </Button>
        </div>
        <p className="settings-hint" id={warningId}>
          <Localized id="settings-local-api-secret-shown-once">
            <span>Copy this secret now — it is shown only once and cannot be shown again.</span>
          </Localized>
        </p>
        {children}
      </span>
    </div>
  );
}

/**
 * Settings → Local API → API keys (ADR-87 D4/D9): named, store-bound,
 * individually revocable keys. Rendered whenever the status has
 * loaded — including while the server is stopped, because revoking a
 * compromised key must not require enabling the server first.
 *
 * Preset-only creation is deliberate: the picker offers the named
 * presets with plain-language descriptions and no custom-permission
 * editor, so every key's grant is a set the operator could read
 * before creating it. (The door accepts explicit permissions for
 * other callers; this surface does not.)
 *
 * `invalidateNonce` bumps when the parent disables the server or
 * rotates the secret: the shown-once plaintext is cleared and the
 * list re-read (rotation revokes every key).
 */
export default function LocalApiKeysPanel({
  sessionToken,
  storeId,
  storeName,
  invalidateNonce,
  onCopy,
}: {
  sessionToken: string | null;
  storeId: string;
  storeName: string | null;
  invalidateNonce: number;
  onCopy: (text: string, okKey: string) => void;
}) {
  const { l10n } = useLocalization();
  const { addToast } = useToast();

  const [keys, setKeys] = useState<ApiKeyDto[]>([]);
  const [created, setCreated] = useState<CreatedApiKeyDto | null>(null);
  const [name, setName] = useState('');
  // ADR D9: no preselected preset — creating a key requires an
  // explicit access choice, so this starts (and resets) unselected.
  const [preset, setPreset] = useState('');
  const [expiry, setExpiry] = useState('365');
  const [creating, setCreating] = useState(false);
  const [confirmKeyId, setConfirmKeyId] = useState<string | null>(null);
  const [confirmRevokeAll, setConfirmRevokeAll] = useState(false);
  const [revoking, setRevoking] = useState(false);
  const presetDescId = useId();
  const neverWarningId = useId();

  // Desktop-only doors, same site-guard shape as LocalApiSection:
  // verify-ipc-parity.py grades each call site, and naming the shell
  // predicate at the site is the shape its shell-blind leg reads.
  const loadKeys = useCallback(async () => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) return;
      try {
        setKeys(await listLocalApiKeysScoped(sessionToken, storeId));
      } catch {
        // Generic copy only — door internals never reach the toast.
        // The last list stays on screen.
        addToast({
          message: l10n.getString('settings-local-api-keys-load-failed'),
          type: 'error',
        });
      }
    }
  }, [sessionToken, storeId, l10n, addToast]);

  useEffect(() => {
    void loadKeys();
  }, [loadKeys, invalidateNonce]);

  // Disable/rotate in the parent: drop any shown-once plaintext and
  // any half-finished confirm. (Mount runs this too, clearing nulls.)
  useEffect(() => {
    setCreated(null);
    setConfirmKeyId(null);
    setConfirmRevokeAll(false);
  }, [invalidateNonce]);

  const onCreate = async () => {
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
      const trimmed = name.trim();
      if (!trimmed || !preset) return;
      setCreating(true);
      try {
        const result = await createLocalApiKeyScoped(sessionToken, {
          name: trimmed,
          storeId,
          preset,
          ...(expiry === 'never'
            ? { neverExpires: true }
            : { expiresInDays: Number(expiry) }),
        });
        setCreated(result);
        setName('');
        setPreset('');
        void loadKeys();
      } catch {
        addToast({
          message: l10n.getString('settings-local-api-keys-create-failed'),
          type: 'error',
        });
      } finally {
        setCreating(false);
      }
    }
  };

  const onRevoke = async (keyId: string) => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setRevoking(true);
      try {
        await revokeLocalApiKeyScoped(sessionToken, keyId);
        setConfirmKeyId(null);
        addToast({
          message: l10n.getString('settings-local-api-keys-revoke-done'),
          type: 'success',
        });
        void loadKeys();
      } catch {
        addToast({
          message: l10n.getString('settings-local-api-keys-revoke-failed'),
          type: 'error',
        });
      } finally {
        setRevoking(false);
      }
    }
  };

  const onRevokeAll = async () => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setRevoking(true);
      try {
        const count = await revokeAllLocalApiKeysScoped(sessionToken, storeId);
        setConfirmRevokeAll(false);
        addToast({
          message: l10n.getString('settings-local-api-keys-revoke-all-done', { count }),
          type: 'success',
        });
        void loadKeys();
      } catch {
        addToast({
          message: l10n.getString('settings-local-api-keys-revoke-all-failed'),
          type: 'error',
        });
      } finally {
        setRevoking(false);
      }
    }
  };

  const selectedPreset = preset ? localApiPresetByName(preset) : undefined;
  const liveKeys = keys.filter((k) => !k.revokedAt);
  const createDisabled = creating || !name.trim() || !preset;

  return (
    <div data-testid="local-api-keys-panel">
      <div className="settings-field settings-field--horizontal">
        <h3 className="settings-label">
          <Localized id="settings-local-api-keys-title">
            <span>API keys</span>
          </Localized>
        </h3>
        <span className="settings-field-input-wrap">
          <p className="settings-hint">
            <Localized id="settings-local-api-keys-intro">
              <span>
                Named keys for integrations. Each key works for one store, can be revoked on
                its own, and its secret is shown only once when created.
              </span>
            </Localized>
          </p>
          {storeName && (
            <p className="settings-hint">
              <Localized id="settings-local-api-keys-store" vars={{ store: storeName }}>
                <span>Keys for {storeName}</span>
              </Localized>
            </p>
          )}
        </span>
      </div>

      {keys.length === 0 ? (
        <p className="settings-hint">
          <Localized id="settings-local-api-keys-empty">
            <span>No API keys for this store yet.</span>
          </Localized>
        </p>
      ) : (
        keys.map((key) => (
          <ApiKeyRow
            key={key.id}
            apiKey={key}
            confirmKeyId={confirmKeyId}
            revoking={revoking}
            onRevoke={onRevoke}
            setConfirmKeyId={setConfirmKeyId}
          />
        ))
      )}

      {liveKeys.length > 0 && (
        <RevokeAllKeysRow
          confirmRevokeAll={confirmRevokeAll}
          revoking={revoking}
          onRevokeAll={onRevokeAll}
          setConfirmRevokeAll={setConfirmRevokeAll}
        />
      )}

      <CreateApiKeyForm
        name={name}
        setName={setName}
        preset={preset}
        setPreset={setPreset}
        expiry={expiry}
        setExpiry={setExpiry}
        selectedPreset={selectedPreset}
        presetDescId={presetDescId}
        neverWarningId={neverWarningId}
        creating={creating}
        createDisabled={createDisabled}
        onCreate={onCreate}
      />

      {created && (
        <ShownOnceSecret
          testId="local-api-key-secret-row"
          labelId="settings-local-api-keys-title"
          copyId="settings-local-api-keys-copy"
          copiedId="settings-local-api-keys-copied"
          value={created.plaintext}
          onCopy={onCopy}
          onDismiss={() => setCreated(null)}
        />
      )}
    </div>
  );
}

function ApiKeyRow({
  apiKey: key,
  confirmKeyId,
  revoking,
  onRevoke,
  setConfirmKeyId,
}: {
  apiKey: ApiKeyDto;
  confirmKeyId: string | null;
  revoking: boolean;
  onRevoke: (keyId: string) => Promise<void>;
  setConfirmKeyId: (id: string | null) => void;
}) {
  const { l10n } = useLocalization();
  const keyPreset = localApiPresetForPermissions(key.permissions);
  return (
  <div
    key={key.id}
    className="settings-field settings-field--horizontal"
    data-testid="local-api-key-row"
  >
    <span className="settings-label">{key.name}</span>
    <span className="settings-field-input-wrap">
      <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
        <span>{key.keyPrefix}…</span>
        <span>
          {keyPreset
            ? l10n.getString(keyPreset.labelId)
            : key.permissions.join(', ')}
        </span>
        {key.revokedAt && (
          <span className="settings-hint">
            <Localized id="settings-local-api-keys-revoked">
              <span>Revoked</span>
            </Localized>
          </span>
        )}
      </div>
      <p className="settings-hint">
        {l10n.getString('settings-local-api-keys-created', {
          date: datePart(key.createdAt),
        })}
        {' · '}
        {key.expiresAt
          ? l10n.getString('settings-local-api-keys-expires', {
              date: datePart(key.expiresAt),
            })
          : l10n.getString('settings-local-api-keys-expiry-never')}
        {' · '}
        {key.lastUsedAt
          ? l10n.getString('settings-local-api-keys-last-used', {
              date: datePart(key.lastUsedAt),
            })
          : l10n.getString('settings-local-api-keys-never-used')}
      </p>
      {!key.revokedAt &&
        (confirmKeyId === key.id ? (
          <>
            <p className="settings-hint">
              <Localized id="settings-local-api-keys-revoke-warning">
                <span>
                  Revoke this key? Integrations using it will stop working
                  immediately.
                </span>
              </Localized>
            </p>
            <div style={{ display: 'flex', gap: 8 }}>
              <Button
                variant="ghost"
                loading={revoking}
                onClick={() => void onRevoke(key.id)}
              >
                <Localized id="settings-local-api-keys-revoke-confirm">
                  <span>Confirm revoke</span>
                </Localized>
              </Button>
              <Button
                variant="ghost"
                disabled={revoking}
                onClick={() => setConfirmKeyId(null)}
              >
                <Localized id="settings-local-api-keys-cancel">
                  <span>Cancel</span>
                </Localized>
              </Button>
            </div>
          </>
        ) : (
          <Button variant="ghost" onClick={() => setConfirmKeyId(key.id)}>
            <Localized id="settings-local-api-keys-revoke">
              <span>Revoke</span>
            </Localized>
          </Button>
        ))}
    </span>
  </div>
  );
}

function RevokeAllKeysRow({
  confirmRevokeAll,
  revoking,
  onRevokeAll,
  setConfirmRevokeAll,
}: {
  confirmRevokeAll: boolean;
  revoking: boolean;
  onRevokeAll: () => Promise<void>;
  setConfirmRevokeAll: (confirm: boolean) => void;
}) {
  return (
  <div className="settings-field settings-field--horizontal">
    <span className="settings-label" />
    <span className="settings-field-input-wrap">
      {confirmRevokeAll ? (
        <>
          <p className="settings-hint">
            <Localized id="settings-local-api-keys-revoke-all-warning">
              <span>
                Revoke every live API key for this store? Integrations using them will
                stop working immediately.
              </span>
            </Localized>
          </p>
          <div style={{ display: 'flex', gap: 8 }}>
            <Button variant="ghost" loading={revoking} onClick={() => void onRevokeAll()}>
              <Localized id="settings-local-api-keys-revoke-all-confirm">
                <span>Confirm revoke all</span>
              </Localized>
            </Button>
            <Button
              variant="ghost"
              disabled={revoking}
              onClick={() => setConfirmRevokeAll(false)}
            >
              <Localized id="settings-local-api-keys-cancel">
                <span>Cancel</span>
              </Localized>
            </Button>
          </div>
        </>
      ) : (
        <Button variant="ghost" onClick={() => setConfirmRevokeAll(true)}>
          <Localized id="settings-local-api-keys-revoke-all">
            <span>Revoke all keys</span>
          </Localized>
        </Button>
      )}
    </span>
  </div>
  );
}

function CreateApiKeyForm(props: {
  name: string;
  setName: (value: string) => void;
  preset: string;
  setPreset: (value: string) => void;
  expiry: string;
  setExpiry: (value: string) => void;
  selectedPreset: ReturnType<typeof localApiPresetByName>;
  presetDescId: string;
  neverWarningId: string;
  creating: boolean;
  createDisabled: boolean;
  onCreate: () => Promise<void>;
}) {
  const { l10n } = useLocalization();
  const {
    name, setName, preset, setPreset, expiry, setExpiry, selectedPreset,
    presetDescId, neverWarningId, creating, createDisabled, onCreate,
  } = props;
  return (
    <>
<div className="settings-field settings-field--horizontal">
  <label htmlFor="local-api-key-name" className="settings-label">
    {l10n.getString('settings-local-api-keys-name')}
  </label>
  <span className="settings-field-input-wrap">
    <Localized id="settings-local-api-keys-name-placeholder" attrs={{ placeholder: true }}>
      <input
        className="settings-input"
        type="text"
        id="local-api-key-name"
        placeholder="accounting-export"
        maxLength={64}
        value={name}
        onChange={(e) => setName(e.target.value)}
      />
    </Localized>
  </span>
</div>

<div className="settings-field settings-field--horizontal">
  <label htmlFor="local-api-key-preset" className="settings-label">
    {l10n.getString('settings-local-api-keys-preset')}
  </label>
  <span className="settings-field-input-wrap">
    <select
      id="local-api-key-preset"
      className="settings-input"
      value={preset}
      aria-describedby={selectedPreset ? presetDescId : undefined}
      onChange={(e) => setPreset(e.target.value)}
    >
      <option value="">{l10n.getString('settings-local-api-keys-preset-choose')}</option>
      {LOCAL_API_PRESETS.map((p) => (
        <option key={p.name} value={p.name}>
          {l10n.getString(p.labelId)}
        </option>
      ))}
    </select>
    {selectedPreset && (
      <p className="settings-hint" id={presetDescId}>
        {l10n.getString(selectedPreset.descriptionId)}
      </p>
    )}
  </span>
</div>

<div className="settings-field settings-field--horizontal">
  <label htmlFor="local-api-key-expiry" className="settings-label">
    {l10n.getString('settings-local-api-keys-expiry')}
  </label>
  <span className="settings-field-input-wrap">
    <div
      className="settings-input-wrap"
      style={{ display: 'flex', gap: 8, alignItems: 'center' }}
    >
      <select
        id="local-api-key-expiry"
        className="settings-input"
        value={expiry}
        aria-describedby={expiry === 'never' ? neverWarningId : undefined}
        onChange={(e) => setExpiry(e.target.value)}
      >
        <option value="90">{l10n.getString('settings-local-api-keys-expiry-90')}</option>
        <option value="365">{l10n.getString('settings-local-api-keys-expiry-365')}</option>
        <option value="never">
          {l10n.getString('settings-local-api-keys-expiry-never')}
        </option>
      </select>
      <Button
        variant="ghost"
        loading={creating}
        disabled={createDisabled}
        onClick={() => void onCreate()}
      >
        <Localized id="settings-local-api-keys-create">
          <span>Create API key</span>
        </Localized>
      </Button>
    </div>
    {expiry === 'never' && (
      <p className="settings-hint" id={neverWarningId}>
        <Localized id="settings-local-api-keys-expiry-never-warning">
          <span>
            A key that never expires stays valid until you revoke it. Prefer an expiry
            unless the integration cannot be updated.
          </span>
        </Localized>
      </p>
    )}
  </span>
</div>
    </>
  );
}
