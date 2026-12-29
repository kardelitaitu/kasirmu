import { useState, useEffect, useCallback, useRef } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { listTerminalsScoped, type TerminalDto } from '@/api/terminals';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { Card } from '@/components/Card';
import { Skeleton } from '@/components/Skeleton';
import './TerminalStatusPanel.css';
import { asArray } from '@/utils/ipc-payload';

const ONLINE_THRESHOLD_MS = 5 * 60 * 1000;

function formatLastSeen(iso: string | null, l10n: ReturnType<typeof useLocalization>['l10n']): string {
  if (!iso) return l10n.getString('terminal-status-never');
  const seenMs = new Date(iso).getTime();
  // An unparseable stamp is shown raw, as on the terminal management table:
  // NaN fails every age comparison below and would fall through to the date
  // arm, printing "Invalid Date" for a heartbeat the operator could read.
  if (Number.isNaN(seenMs)) return iso;
  const diff = Date.now() - seenMs;
  // A heartbeat dated far ahead of this clock is not fresh: unbounded, its
  // negative age passes every comparison below and reads "Just now" until
  // real time catches up, masking a dead terminal behind a skewed writer
  // clock. Skew within the online window either side of now is tolerated;
  // beyond it the stamp falls through to the date arm, so the future date
  // itself is what the operator sees.
  if (diff >= -ONLINE_THRESHOLD_MS) {
    if (diff < 60_000) return l10n.getString('terminal-status-just-now');
    if (diff < 3_600_000) return l10n.getString('terminal-status-minutes-ago', { n: Math.floor(diff / 60_000) });
    if (diff < 86_400_000) return l10n.getString('terminal-status-hours-ago', { n: Math.floor(diff / 3_600_000) });
  }
  // Older than a day (or implausibly future-dated) — render the date in the active Fluent locale
  // (toLocaleDateString with no locale uses the browser default).
  const locale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  return new Date(iso).toLocaleDateString(locale);
}

function isOnline(lastSeenAt: string | null): boolean {
  if (!lastSeenAt) return false;
  // Symmetric window: a far-future stamp (skewed writer clock) has a
  // negative age that passes a one-sided `< threshold` check for as long
  // as the skew lasts. An unparseable stamp is NaN and fails both sides.
  const ageMs = Date.now() - new Date(lastSeenAt).getTime();
  return ageMs >= -ONLINE_THRESHOLD_MS && ageMs < ONLINE_THRESHOLD_MS;
}

interface TerminalStatusPanelProps {
  refreshTrigger?: number;
}

/** Terminal status panel card — displays live online/offline status of all terminals with auto-refresh every 30 seconds. */
export default function TerminalStatusPanel({ refreshTrigger }: TerminalStatusPanelProps) {
  const { l10n } = useLocalization();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  const [terminals, setTerminals] = useState<TerminalDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);

  const load = useCallback(async () => {
    try {
      const data = await listTerminalsScoped(sessionToken);
      setTerminals(asArray<typeof data[number]>(data));
      setError(null);
    } catch {
      // Drop the list with the count: an UNKNOWN answer must not sit under a header that
      // still describes it as current. The error line below is the whole surface.
      setTerminals([]);
      setError(l10n.getString('terminal-status-error-load'));
    } finally {
      setLoading(false);
    }
  }, [l10n, sessionToken]);

  useEffect(() => { load(); }, [load, refreshTrigger]);

  useEffect(() => {
    intervalRef.current = setInterval(load, 30_000);
    return () => {
      if (intervalRef.current) clearInterval(intervalRef.current);
    };
  }, [load]);

  // Measured and left UNGUARDED, like the KDS device indicator and unlike the stock-alert
  // pollers (8c42f592f). Same mechanism -- clearing the interval does not cancel an
  // in-flight request -- but the consequence is display-only: `terminals` renders an
  // online count and a status table, and no handler takes an id from it into a write.
  //
  // A wrong store's terminals therefore show for up to 30s and correct on the next tick.
  const onlineCount = terminals.filter((t) => isOnline(t.lastSeenAt)).length;

  return (
    <Card
      shadow="sm"
      header={
        <div className="terminal-status-header">
          <span className="terminal-status-title">
            <Localized id="terminal-status-title"><span>Terminal Status</span></Localized>
          </span>
          {/* NOT while `error` is set. A failed poll keeps the previous `terminals`, so this
              header would print "N / M online" from the last successful read directly above
              the error line that says the read failed — the count reading as current at the
              moment the panel admits it is not. */}
          {!loading && !error && (
            <span className="terminal-status-count">
              <Localized id="terminal-status-online-count" vars={{ online: onlineCount, total: terminals.length }}>
                <span>{onlineCount} / {terminals.length} online</span>
              </Localized>
            </span>
          )}
        </div>
      }
    >
      {loading ? (
        <div className="terminal-status-loading-skeleton" aria-hidden="true">
          <div className="terminal-status-skeleton-header">
            <Skeleton width="8rem" height="1.25rem" />
            <Skeleton width="5rem" height="0.875rem" />
          </div>
          {Array.from({ length: 4 }, (_, i) => (
            <div key={i} className="terminal-status-skeleton-row">
              <Skeleton variant="circle" width="0.625rem" height="0.625rem" />
              <div className="terminal-status-skeleton-info">
                <Skeleton width="80%" height="0.875rem" />
                <Skeleton width="60%" height="0.75rem" />
              </div>
              <Skeleton width="2.5rem" height="0.75rem" />
            </div>
          ))}
        </div>
      ) : error ? (
        <p className="terminal-status-error">{error}</p>
      ) : terminals.length === 0 ? (
        <p className="terminal-status-empty">
          <Localized id="terminal-status-empty"><span>No terminals registered.</span></Localized>
        </p>
      ) : (
        <div className="terminal-status-list" role="list" aria-label={l10n.getString('terminal-status-list-aria')}>
          {terminals.map((terminal) => {
            const online = isOnline(terminal.lastSeenAt);
            return (
              <div key={terminal.id} className="terminal-status-item" role="listitem">
                <span
                  className={`terminal-status-dot ${online ? 'terminal-status-dot--online' : 'terminal-status-dot--offline'}`}
                  aria-label={online ? l10n.getString('terminal-status-online') : l10n.getString('terminal-status-offline')}
                />
                <div className="terminal-status-info">
                  <span className="terminal-status-item-name">{terminal.name}</span>
                  <span className="terminal-status-item-device">{terminal.deviceId}</span>
                </div>
                <span className="terminal-status-item-time">
                  {formatLastSeen(terminal.lastSeenAt, l10n)}
                </span>
              </div>
            );
          })}
        </div>
      )}
    </Card>
  );
}
