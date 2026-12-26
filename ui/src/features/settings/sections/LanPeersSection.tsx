import { useCallback, useEffect, useState } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useToast } from '@/components/Toast';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import {
  listPendingLanPeersScoped,
  approveLanPeerScoped,
  rejectLanPeerScoped,
  type PendingLanPeerDto,
} from '@/api/lanPeers';
import { isTabletShell } from '@/utils/shellKind';

/** Shorten a device key for display; the full key stays the identity. */
function shortKey(key: string): string {
  return key.length > 16 ? `${key.slice(0, 8)}…${key.slice(-8)}` : key;
}

function formatSeen(unixSeconds: number): string {
  return new Date(unixSeconds * 1000).toLocaleString();
}

/**
 * Settings → Devices & Connectivity: LAN terminal pin enrolment.
 *
 * The desktop owns the LAN listener and its pin list, so this section
 * is desktop-only (the tablet shell registers none of the three
 * doors) and shows the tablet a reason instead of controls. The
 * shell predicate is named at each call site, the shape
 * verify-ipc-parity.py reads as guarded.
 *
 * Approving a pin takes effect at the next desktop start, and the
 * first pin closes enrolment for other terminals at that restart —
 * the warning copy says both before the operator decides.
 */
export default function LanPeersSection() {
  const { l10n } = useLocalization();
  const { sessionToken } = useWorkspace();
  const { addToast } = useToast();

  const [peers, setPeers] = useState<PendingLanPeerDto[] | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    if (!sessionToken) return;
    if (isTabletShell()) {
      return;
    } else {
      try {
        const list = await listPendingLanPeersScoped(sessionToken);
        if (Array.isArray(list)) setPeers(list);
      } catch {
        addToast({ message: l10n.getString('settings-lan-peers-load-failed'), type: 'error' });
      }
    }
  }, [sessionToken, addToast, l10n]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const onApprove = async (key: string) => {
    if (isTabletShell()) {
      return;
    } else {
      // REPORT, not a silent return: a refresh can expire the token while the
      // operator stares at the pending list, and a click that does nothing reads as
      // a broken button.
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setBusyKey(key);
      try {
        setPeers(await approveLanPeerScoped(sessionToken, key));
        addToast({ message: l10n.getString('settings-lan-peers-approved'), type: 'success' });
      } catch {
        addToast({ message: l10n.getString('settings-lan-peers-action-failed'), type: 'error' });
        void refresh();
      } finally {
        setBusyKey(null);
      }
    }
  };

  const onReject = async (key: string) => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setBusyKey(key);
      try {
        setPeers(await rejectLanPeerScoped(sessionToken, key));
        addToast({ message: l10n.getString('settings-lan-peers-rejected'), type: 'success' });
      } catch {
        addToast({ message: l10n.getString('settings-lan-peers-action-failed'), type: 'error' });
        void refresh();
      } finally {
        setBusyKey(null);
      }
    }
  };

  if (isTabletShell()) {
    return (
      <Card
        shadow="sm"
        header={
          <Localized id="settings-section-lan-peers">
            <h2 className="settings-section-title">LAN terminals</h2>
          </Localized>
        }
      >
        <div className="settings-form">
          <p className="settings-hint" data-testid="settings-lan-peers-desktop-only">
            <Localized id="settings-lan-peers-desktop-only">
              <span>LAN terminals are managed on the desktop app.</span>
            </Localized>
          </p>
        </div>
      </Card>
    );
  }

  return (
    <Card
      shadow="sm"
      header={
        <Localized id="settings-section-lan-peers">
          <h2 className="settings-section-title">LAN terminals</h2>
        </Localized>
      }
    >
      <div className="settings-form">
        <p className="settings-hint">
          <Localized id="settings-lan-peers-intro">
            <span>
              Terminals that connected with the shop passphrase but are not pinned yet wait
              here for your approval.
            </span>
          </Localized>
        </p>
        <p className="settings-hint" data-testid="settings-lan-peers-warning">
          <Localized id="settings-lan-peers-warning">
            <span>
              An approved pin takes effect at the next desktop start. Approving the first
              terminal closes enrolment for other terminals at that restart — they will need
              approval here before they can connect.
            </span>
          </Localized>
        </p>

        {peers !== null && peers.length === 0 && (
          <p className="settings-hint" data-testid="settings-lan-peers-empty">
            <Localized id="settings-lan-peers-empty">
              <span>No terminals are waiting for approval.</span>
            </Localized>
          </p>
        )}

        {peers?.map((peer) => (
          <div
            key={peer.key}
            className="settings-field settings-field--horizontal"
            data-testid="settings-lan-peer-row"
          >
            <span className="settings-label">
              <span>{shortKey(peer.key)}</span>
              <br />
              <span>{peer.addr}</span>
              <br />
              <span>
                {l10n.getString('settings-lan-peers-first-seen', {
                  date: formatSeen(peer.first_seen),
                })}
              </span>
              <br />
              <span>
                {l10n.getString('settings-lan-peers-last-seen', {
                  date: formatSeen(peer.last_seen),
                })}
              </span>
            </span>
            <span className="settings-field-input-wrap">
              <div style={{ display: 'flex', gap: 8 }}>
                <Button
                  variant="ghost"
                  loading={busyKey === peer.key}
                  onClick={() => void onApprove(peer.key)}
                >
                  <Localized id="settings-lan-peers-approve">
                    <span>Approve</span>
                  </Localized>
                </Button>
                <Button
                  variant="ghost"
                  disabled={busyKey === peer.key}
                  onClick={() => void onReject(peer.key)}
                >
                  <Localized id="settings-lan-peers-reject">
                    <span>Reject</span>
                  </Localized>
                </Button>
              </div>
            </span>
          </div>
        ))}
      </div>
    </Card>
  );
}
