import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, screen, waitFor, fireEvent } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import SecurityTrailScreen from '@/features/audit/SecurityTrailScreen';
import { useAdminGate } from '@/contexts/SubscriptionContext';
import { ACTION_FLUENT_IDS } from '@/features/audit/auditCatalog';
import sharedFtl from '@/locales/shared.ftl?raw';
import sharedIdFtl from '@/locales/shared.id.ftl?raw';
import subscriptionFtl from '@/locales/subscription.ftl?raw';
import type { AuditEntryDto, AuditLogPageDto } from '@/api/audit';
import type * as SubscriptionContextModule from '@/contexts/SubscriptionContext';

/**
 * The screen a §J audit-baseline scoping report called "one call site short": the
 * command, its filters and its pagination were all landed and tested, and nothing
 * rendered them. These tests therefore pin the parts that only a CONSUMER can
 * prove — that the actions this trail emits have labels, and that the args the
 * backend documents actually go over the wire.
 */

const { mockListSecurityEvents } = vi.hoisted(() => ({
  mockListSecurityEvents: vi.fn(),
}));

vi.mock('@/api/audit', () => ({
  listSecurityEventsScoped: (token: string, args: unknown) => mockListSecurityEvents(token, args),
}));

// A MUTABLE box: the trail's three session guards (the first read, the load-more
// read and its own no-cursor twin) are only reachable by a token that changes
// after mount, and a frozen literal makes them unreachable by construction.
const wsBox = vi.hoisted(() => ({ token: 'tok' }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsBox.token }),
}));

vi.mock('@/contexts/SubscriptionContext', async (importOriginal) => {
  const actual = await importOriginal<typeof SubscriptionContextModule>();
  return {
    ...actual,
    useAdminGate: vi.fn().mockReturnValue({ locked: false, state: 'active' }),
    useSubscription: vi.fn((...args: unknown[]) =>
      (actual.useSubscription as (...a: unknown[]) => unknown)(...args),
    ),
  };
});

function makeL10n(locale: string, ftl: string): ReactLocalization {
  const bundle = new FluentBundle(locale);
  bundle.addResource(new FluentResource(ftl));
  return new ReactLocalization([bundle]);
}

function entry(over: Partial<AuditEntryDto>): AuditEntryDto {
  return {
    id: 'sec-1',
    user_id: 'user-1',
    action: 'logout',
    target_type: 'session',
    target_id: 'sess-1',
    details: '',
    outcome: 'success',
    created_at: '2026-09-09T10:00:00.000Z',
    ...over,
  };
}

function page(items: AuditEntryDto[], hasMore = false): AuditLogPageDto {
  return { items, total: items.length, has_more: hasMore };
}

const adminGate = vi.mocked(useAdminGate);

/** A promise a case can settle by hand, for the stale-answer cases. */
function deferred() {
  let resolve: (v: AuditLogPageDto) => void = () => {};
  let reject: (e: unknown) => void = () => {};
  const promise = new Promise<AuditLogPageDto>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  adminGate.mockReturnValue({ locked: false, state: 'active' });
  wsBox.token = 'tok';
  mockListSecurityEvents.mockReset();
  mockListSecurityEvents.mockResolvedValue(page([entry({})]));
});

afterEach(() => {
  vi.restoreAllMocks();
  adminGate.mockReset();
  adminGate.mockReturnValue({ locked: false, state: 'active' });
});

function renderWith(l10n: ReactLocalization) {
  return render(
    <LocalizationProvider l10n={l10n}>
      <SecurityTrailScreen />
    </LocalizationProvider>,
  );
}

import { render } from '@testing-library/react';

describe('SecurityTrailScreen', () => {  // WHY THIS IS A DOM ASSERTION AND NOT AN AXE RUN.
  //
  // axe's `page-has-heading-one` cannot reach a verdict under jsdom: a document
  // WITH an <h1> and one WITHOUT both come back `incomplete` / `error-occurred`
  // (`document.elementFromPoint is not a function`). Measured 2026-10-27. So the
  // structure is pinned directly.
  //
  // The page title was an <h2> while the screen had no <h1>, so the outline
  // started at level two. Confirmed by mutation: reverting to <h2> left all 30
  // cases in this file and its two siblings green.
  it('exposes the screen title as the page heading', () => {
    const { container } = renderWith(makeL10n('en-US', sharedFtl));
    const h1s = Array.from(container.querySelectorAll('h1'));
    expect(h1s, 'the security trail must carry exactly one level-one heading').toHaveLength(1);
    expect(h1s[0]!.textContent?.trim()).toBe('Security Trail');
  });

  it('labels every action the trail emits, using the real shared bundle', async () => {
    // The weld this slice exists to close: SECURITY_ACTION_LOGOUT and the two
    // impersonate actions were emitted by the backend with no catalog entry and
    // no FTL key. Resolving them against the ACTUAL bundle text (not a stub)
    // is what makes "the label exists" a checked claim rather than a promise.
    mockListSecurityEvents.mockResolvedValue(
      page([
        entry({ id: 'a', action: 'logout' }),
        entry({ id: 'b', action: 'impersonate.start' }),
        entry({ id: 'c', action: 'impersonate.stop' }),
      ]),
    );
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getAllByTestId('security-trail-row')).toHaveLength(3);
    });
    expect(screen.getByText('Logged out')).toBeInTheDocument();
    expect(screen.getByText('Impersonation started')).toBeInTheDocument();
    expect(screen.getByText('Impersonation stopped')).toBeInTheDocument();
    // Not one row fell through to the unknown-action fallback.
    expect(screen.queryByText('Unknown action')).not.toBeInTheDocument();
  });

  it('resolves the Indonesian labels from the id sibling', async () => {
    mockListSecurityEvents.mockResolvedValue(page([entry({ action: 'logout' })]));
    renderWith(makeL10n('id-ID', sharedIdFtl));
    await waitFor(() => {
      expect(screen.getByText('Keluar dari sesi')).toBeInTheDocument();
    });
  });

  it('sends the outcome filter and search query as args', async () => {
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(mockListSecurityEvents).toHaveBeenCalled();
    });
    fireEvent.click(screen.getByTestId('security-trail-outcome-failure'));
    await waitFor(() => {
      expect(mockListSecurityEvents).toHaveBeenLastCalledWith('tok', {
        limit: 50,
        outcome: 'failure',
      });
    });
  });

  it('pages with the keyset cursor taken from the last row received', async () => {
    mockListSecurityEvents.mockResolvedValueOnce(
      page([entry({ id: 'first' }), entry({ id: 'last', created_at: '2026-09-09T09:00:00.000Z' })], true),
    );
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-load-more')).toBeInTheDocument();
    });
    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'older' })]));
    fireEvent.click(screen.getByTestId('security-trail-load-more'));
    await waitFor(() => {
      expect(mockListSecurityEvents).toHaveBeenLastCalledWith('tok', {
        limit: 50,
        beforeCreatedAt: '2026-09-09T09:00:00.000Z',
        beforeId: 'last',
      });
    });
  });

  it('shows the tier refusal rather than an empty trail when the backend refuses', async () => {
    // The distinguishing behavior of this surface: a below-Premium session is
    // REFUSED, and an empty list means "no events". Rendering the empty state for
    // a refusal would tell an owner they have no security history when the truth
    // is that the feature is above their plan.
    mockListSecurityEvents.mockRejectedValue(
      // `AppError::PermissionDenied` as it crosses the IPC boundary — the shape the
      // real backend sends, not an Error carrying its sentence (ERR-05/06).
      { kind: 'permissionDenied', message: 'audit log requires the Premium plan or above' },
    );
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-error')).toBeInTheDocument();
    });
    expect(screen.getByTestId('security-trail-error')).toHaveTextContent(
      "You don't have permission to do this.",
    );
    // The backend sentence stays out of the DOM; only the mapped copy renders.
    expect(screen.getByTestId('security-trail-error')).not.toHaveTextContent('Premium plan');
    expect(screen.queryByTestId('security-trail-empty')).not.toBeInTheDocument();
  });

  it('locks while the subscription is not active', async () => {
    adminGate.mockReturnValue({ locked: true, state: 'grace' });
    renderWith(makeL10n('en-US', `${subscriptionFtl}\n${sharedFtl}`));
    await waitFor(() => {
      expect(screen.getByText('Administrative features locked')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('security-trail')).not.toBeInTheDocument();
    expect(mockListSecurityEvents).not.toHaveBeenCalled();
  });

  it('keeps the catalog honest about what it maps', () => {
    // The catalog's own test welds each value to a bundle key; this pins the
    // other direction, that the three actions added for this screen are actually
    // reachable from the trail's action set.
    expect(ACTION_FLUENT_IDS['logout']).toBe('audit-action-logout');
    expect(ACTION_FLUENT_IDS['impersonate.start']).toBe('audit-action-impersonate-start');
    expect(ACTION_FLUENT_IDS['impersonate.stop']).toBe('audit-action-impersonate-stop');
  });
});
// ── Round 107: the read lifecycle — debounce, stale answers, load-more, retry ──
//
// Measured dark before this block: the debounce body, both stale guards of the
// first read, both guards of the load-more, its catch, the retry button, the
// cursor-from-empty helper, the locale fallback and the stamp formatter's catch.
describe('SecurityTrailScreen — the read lifecycle', () => {
  const bundleWith = (locales: string[] | null): ReactLocalization => {
    const bundle = new FluentBundle('en-US');
    bundle.addResource(new FluentResource(sharedFtl));
    Object.defineProperty(bundle, 'locales', { value: locales, configurable: true });
    return new ReactLocalization([bundle]);
  };

  it('holds the spinner with no session and loads as soon as one arrives', async () => {
    wsBox.token = '';
    renderWith(makeL10n('en-US', sharedFtl));

    expect(screen.getByTestId('security-trail-loading')).toBeInTheDocument();
    expect(mockListSecurityEvents).not.toHaveBeenCalled();

    // The token arrives late (workspace hydration). Any re-render rebuilds `load`,
    // whose identity is the effect's dependency, so the read is issued then.
    wsBox.token = 'tok';
    fireEvent.change(screen.getByTestId('security-trail-search'), { target: { value: 'a' } });

    await waitFor(() => {
      expect(screen.getAllByTestId('security-trail-row')).toHaveLength(1);
    });
    expect(mockListSecurityEvents).toHaveBeenCalledWith('tok', { limit: 50 });
  });

  it('debounces the search box into a single read of the trimmed text', async () => {
    vi.useFakeTimers();
    try {
      renderWith(makeL10n('en-US', sharedFtl));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
      mockListSecurityEvents.mockClear();

      fireEvent.change(screen.getByTestId('security-trail-search'), {
        target: { value: '  alice  ' },
      });

      // Nothing leaves the window before the 300ms debounce elapses: the global
      // identity database must not be read once per keystroke.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(mockListSecurityEvents).not.toHaveBeenCalled();

      await act(async () => {
        await vi.advanceTimersByTimeAsync(100);
      });
      expect(mockListSecurityEvents).toHaveBeenCalledTimes(1);
      expect(mockListSecurityEvents).toHaveBeenLastCalledWith('tok', {
        limit: 50,
        query: 'alice',
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it('drops a slow page that lands after a newer filter', async () => {
    const first = deferred();
    mockListSecurityEvents.mockReturnValueOnce(first.promise);
    renderWith(makeL10n('en-US', sharedFtl));

    await waitFor(() => {
      expect(mockListSecurityEvents).toHaveBeenCalledTimes(1);
    });
    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'new' })]));
    fireEvent.click(screen.getByTestId('security-trail-outcome-failure'));

    await waitFor(() => {
      expect(screen.getAllByTestId('security-trail-row')).toHaveLength(1);
    });

    // The abandoned read answers with MORE rows and would repaint them under the
    // new filter if the sequence guard were missing.
    await act(async () => {
      first.resolve(page([entry({ id: 'old-1' }), entry({ id: 'old-2' })]));
    });
    expect(screen.getAllByTestId('security-trail-row')).toHaveLength(1);
  });

  it('drops a slow FAILURE that lands after a newer read', async () => {
    const first = deferred();
    mockListSecurityEvents.mockReturnValueOnce(first.promise);
    renderWith(makeL10n('en-US', sharedFtl));

    await waitFor(() => {
      expect(mockListSecurityEvents).toHaveBeenCalledTimes(1);
    });
    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'new' })]));
    fireEvent.click(screen.getByTestId('security-trail-outcome-success'));
    await waitFor(() => {
      expect(screen.getAllByTestId('security-trail-row')).toHaveLength(1);
    });

    // A stale rejection must not paint an error over a page that already loaded.
    await act(async () => {
      first.reject(new Error('first read lost the race'));
    });
    expect(screen.queryByTestId('security-trail-error')).not.toBeInTheDocument();
    expect(screen.getAllByTestId('security-trail-row')).toHaveLength(1);
  });

  it('treats an empty page as having no cursor at all', async () => {
    mockListSecurityEvents.mockResolvedValue(page([], true));
    renderWith(makeL10n('en-US', sharedFtl));

    await waitFor(() => {
      expect(screen.getByTestId('security-trail-empty')).toBeInTheDocument();
    });
    // has_more is true but there is no last row to key from, so no Load More
    // control can exist -- an empty page has nowhere to continue from.
    expect(screen.queryByTestId('security-trail-load-more')).not.toBeInTheDocument();
    expect(mockListSecurityEvents).toHaveBeenCalledTimes(1);
  });

  it('refuses a load-more once the session has lapsed', async () => {
    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'a' })], true));
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-load-more')).toBeInTheDocument();
    });

    wsBox.token = '';
    // Any re-render rebinds the handler to the new (empty) token.
    fireEvent.change(screen.getByTestId('security-trail-search'), { target: { value: 'x' } });
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-load-more')).toBeInTheDocument();
    });
    fireEvent.click(screen.getByTestId('security-trail-load-more'));

    expect(mockListSecurityEvents).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('security-trail-error')).not.toBeInTheDocument();
  });

  it('ignores a load-more answer that a second press superseded', async () => {
    const first = deferred();
    const second = deferred();
    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'a' })], true));
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-load-more')).toBeInTheDocument();
    });

    mockListSecurityEvents.mockReturnValueOnce(first.promise);
    mockListSecurityEvents.mockReturnValueOnce(second.promise);

    const more = screen.getByTestId('security-trail-load-more');
    // Both presses land before React commits the disabled attribute.
    await act(async () => {
      fireEvent.click(more);
      more.removeAttribute('disabled');
      fireEvent.click(more);
    });
    expect(mockListSecurityEvents).toHaveBeenCalledTimes(3);

    await act(async () => {
      first.resolve(page([entry({ id: 'old' })]));
      second.resolve(page([entry({ id: 'new' })]));
    });

    // Only the newer page is appended: the superseded one must not duplicate rows.
    await waitFor(() => {
      expect(screen.getAllByTestId('security-trail-row')).toHaveLength(2);
    });
  });

  it('keeps the loaded rows visible when a load-more is refused', async () => {
    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'a' })], true));
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-load-more')).toBeInTheDocument();
    });

    mockListSecurityEvents.mockRejectedValueOnce(new Error('sync channel busy'));
    fireEvent.click(screen.getByTestId('security-trail-load-more'));

    const alert = await screen.findByTestId('security-trail-error');
    // The mapped copy, never the backend's sentence (ERR-05).
    expect(alert).not.toHaveTextContent('sync channel busy');
    // Failing to load OLDER events must not blank the events already on screen.
    expect(screen.getAllByTestId('security-trail-row')).toHaveLength(1);
  });

  it('re-reads from the retry button after a refusal', async () => {
    mockListSecurityEvents.mockRejectedValueOnce(new Error('offline'));
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-error')).toBeInTheDocument();
    });

    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'back' })]));
    fireEvent.click(screen.getByTestId('security-trail-retry'));

    await waitFor(() => {
      expect(screen.getAllByTestId('security-trail-row')).toHaveLength(1);
    });
    expect(screen.queryByTestId('security-trail-error')).not.toBeInTheDocument();
  });

  it('falls back to the en locale when the bundle declares none', async () => {
    renderWith(bundleWith(null));

    const cell = await screen.findByText((t) => t.includes('2026'));
    // localeOf returns 'en' and the stamp still formats (never the raw ISO text).
    expect(cell.textContent).not.toContain('T10:00:00');
  });

  it('prints the raw stamp when the locale cannot format it', async () => {
    // An invalid BCP-47 tag makes toLocaleString throw a RangeError, which the
    // formatter catches: a broken locale must cost the formatting, not the row.
    renderWith(bundleWith(['%%%']));

    await waitFor(() => {
      expect(screen.getByText('2026-09-09T10:00:00.000Z')).toBeInTheDocument();
    });
  });
});
// ── Round 107 part 2: catalog fallbacks, the system actor and cursor retention ──
describe('SecurityTrailScreen — unknown values and cursor retention', () => {
  it('labels an action outside the catalog with the fallback copy', async () => {
    mockListSecurityEvents.mockResolvedValue(
      page([entry({ id: 'x', action: 'SECURITY_MFA_RESET' })]),
    );
    renderWith(makeL10n('en-US', sharedFtl));

    // An action emitted by a newer backend than this build must keep rendering a
    // readable row rather than the raw wire token.
    await waitFor(() => {
      expect(screen.getByText('Unknown Action')).toBeInTheDocument();
    });
    expect(screen.queryByText('SECURITY_MFA_RESET')).not.toBeInTheDocument();
  });

  it('labels an outcome outside success/failure and names the system actor', async () => {
    mockListSecurityEvents.mockResolvedValue(
      page([
        // system actor: the backend writes no user for a scheduled or migration
        // event, though the DTO types the field as a string.
        entry({
          id: 'sys',
          outcome: 'denied',
          user_id: null as unknown as string,
          action: 'login.failed',
        }),
      ]),
    );
    renderWith(makeL10n('en-US', sharedFtl));

    await waitFor(() => {
      expect(screen.getByText('Unknown')).toBeInTheDocument();
    });
    // A row with no user is the SYSTEM acting (a scheduled purge, a migration),
    // never a blank cell and never the literal 'null'.
    expect(screen.getByText('system')).toBeInTheDocument();
    // The badge class still carries the raw value so the CSS can style it.
    expect(document.querySelector('.audit-log-badge--denied')).not.toBeNull();
  });

  it('keeps the previous cursor when an appended page is empty', async () => {
    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'a' })], true));
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-load-more')).toBeInTheDocument();
    });

    // A page that answers no rows but still claims has_more leaves nothing to key
    // from, so the PREVIOUS cursor must survive; clearing it would strand the trail.
    mockListSecurityEvents.mockResolvedValueOnce(page([], true));
    fireEvent.click(screen.getByTestId('security-trail-load-more'));
    await waitFor(() => {
      expect(mockListSecurityEvents).toHaveBeenCalledTimes(2);
    });

    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'c' })]));
    fireEvent.click(screen.getByTestId('security-trail-load-more'));
    await waitFor(() => {
      expect(mockListSecurityEvents).toHaveBeenCalledTimes(3);
    });
    expect(mockListSecurityEvents).toHaveBeenLastCalledWith('tok', {
      limit: 50,
      beforeCreatedAt: '2026-09-09T10:00:00.000Z',
      beforeId: 'a',
    });
  });

  it('drops a superseded load-more FAILURE', async () => {
    const first = deferred();
    const second = deferred();
    mockListSecurityEvents.mockResolvedValueOnce(page([entry({ id: 'a' })], true));
    renderWith(makeL10n('en-US', sharedFtl));
    await waitFor(() => {
      expect(screen.getByTestId('security-trail-load-more')).toBeInTheDocument();
    });

    mockListSecurityEvents.mockReturnValueOnce(first.promise);
    mockListSecurityEvents.mockReturnValueOnce(second.promise);
    const more = screen.getByTestId('security-trail-load-more');
    await act(async () => {
      fireEvent.click(more);
      more.removeAttribute('disabled');
      fireEvent.click(more);
    });

    await act(async () => {
      first.reject(new Error('older page lost the race'));
      second.resolve(page([entry({ id: 'new' })]));
    });

    // The abandoned press failed, but the newer one answered: no banner, and the
    // newer page is on screen beside the first.
    await waitFor(() => {
      expect(screen.getAllByTestId('security-trail-row')).toHaveLength(2);
    });
    expect(screen.queryByTestId('security-trail-error')).not.toBeInTheDocument();
  });

  it('renders the action key only when the entry names a target', async () => {
    mockListSecurityEvents.mockResolvedValue(
      page([
        entry({ id: 'with', target_id: 'sess-1' }),
        // The DTO types target_id as string, but the wire can carry a null for an
        // event with no object (a failed login is about a PERSON, not a row).
        entry({ id: 'without', target_id: null as unknown as string }),
      ]),
    );
    renderWith(makeL10n('en-US', sharedFtl));

    await waitFor(() => {
      expect(screen.getAllByTestId('security-trail-row')).toHaveLength(2);
    });
    const keys = document.querySelectorAll('.audit-log-action-key');
    expect(keys).toHaveLength(1);
    expect(keys[0]!.textContent).toBe('sess-1');
  });});