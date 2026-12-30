import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, render, waitFor } from '@testing-library/react';
import { useContext } from 'react';
import { LocaleProvider } from '@/i18n/LocaleContext';
import { LocaleContext } from '@/i18n/locale-context';
import { OrgLocaleSync } from '@/i18n/OrgLocaleSync';

// OrgLocaleSync (regional slice 4): the bridge rendered BELOW
// WorkspaceProvider that pushes ONE read of the slice-1 regional chain
// into the locale negotiation — below the stored per-user choice, above
// the browser heuristic. LocaleProvider sits above WorkspaceProvider, so
// it can never observe a session by itself; the bridge is the only path
// the org default has into negotiation (mirrors CurrencyWorkspaceSync).

const wsState = vi.hoisted(() => ({ current: null as string | null }));
const mockGetPrimaryLocationScoped = vi.hoisted(() => vi.fn());
const mockGetRegionalConfigScoped = vi.hoisted(() => vi.fn());

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsState.current }),
}));

vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

vi.mock('@/api/regional', () => ({
  getRegionalConfigScoped: (...args: unknown[]) => mockGetRegionalConfigScoped(...args),
}));

beforeEach(() => {
  localStorage.clear();
  mockGetPrimaryLocationScoped.mockReset();
  mockGetRegionalConfigScoped.mockReset();
  wsState.current = null;
});

/** Renders the bridge and exposes the effective locale for assertions. */
function LocaleProbe() {
  const { locale, orgDefaultLocale } = useContext(LocaleContext);
  return <div data-testid="locale-probe" data-locale={locale} data-org={orgDefaultLocale ?? ''} />;
}

function Tree() {
  return (
    <LocaleProvider>
      <OrgLocaleSync />
      <LocaleProbe />
    </LocaleProvider>
  );
}

/** The probe's data-locale attribute, once mounted. */
async function probeLocale(): Promise<string> {
  const el = await waitFor(() => {
    const node = document.querySelector('[data-testid="locale-probe"]');
    expect(node).toBeTruthy();
    return node as HTMLElement;
  });
  return el.dataset['locale'] ?? '';
}

describe('OrgLocaleSync', () => {
  it('does not read the chain without a session token', async () => {
    render(<Tree />);
    expect(await probeLocale()).toBe('en');
    expect(mockGetPrimaryLocationScoped).not.toHaveBeenCalled();
    expect(mockGetRegionalConfigScoped).not.toHaveBeenCalled();
  });

  it('feeds a configured org locale into negotiation on session start', async () => {
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'loc-1', is_primary: true });
    mockGetRegionalConfigScoped.mockResolvedValue({
      location_id: 'loc-1',
      locale: { value: 'id-ID', scope: 'organization' },
    });
    wsState.current = 'tok-1';
    const { rerender } = render(<Tree />);
    rerender(<Tree />);

    await waitFor(() =>
      expect(mockGetRegionalConfigScoped).toHaveBeenCalledWith('tok-1', 'loc-1'),
    );
    await waitFor(() => expect(probeLocale()).resolves.toBe('id'));
  });

  it('feeds nothing when the chain answers built_in (nothing configured)', async () => {
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'loc-1', is_primary: true });
    mockGetRegionalConfigScoped.mockResolvedValue({
      location_id: 'loc-1',
      locale: { value: 'en-US', scope: 'built_in' },
    });
    wsState.current = 'tok-1';
    const { rerender } = render(<Tree />);
    rerender(<Tree />);

    await waitFor(() => expect(mockGetRegionalConfigScoped).toHaveBeenCalled());
    // built_in = the org never configured a locale; the browser heuristic
    // (en-US here) must keep answering — the built-in default must not
    // masquerade as an org decision and flip every fresh device to 'en'.
    await waitFor(() => expect(probeLocale()).resolves.toBe('en'));
  });

  it('clears the org default on logout so it cannot outlive the session', async () => {
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'loc-1', is_primary: true });
    mockGetRegionalConfigScoped.mockResolvedValue({
      location_id: 'loc-1',
      locale: { value: 'id-ID', scope: 'organization' },
    });
    wsState.current = 'tok-1';
    const { rerender } = render(<Tree />);
    rerender(<Tree />);
    await waitFor(() => expect(probeLocale()).resolves.toBe('id'));

    wsState.current = null;
    rerender(<Tree />);
    await waitFor(() => expect(probeLocale()).resolves.toBe('en'));
  });

  it('ignores a slow org read from a previous session after a session switch', async () => {
    // Session A's primary-location read hangs; the cashier hot-swaps to
    // session B, whose chain answers built_in (no org default, browser
    // 'en' keeps answering). A's read then lands late carrying an
    // organization-configured 'id-ID'. That answer belongs to a session
    // that no longer exists: applying it would flip session B's UI to
    // the previous org's language, so the late answer must be dropped.
    let resolvePrimaryA: (v: { id: string; is_primary: boolean }) => void = () => {};
    mockGetPrimaryLocationScoped.mockImplementation((token: string) =>
      token === 'tok-a'
        ? new Promise((resolve) => { resolvePrimaryA = resolve; })
        : Promise.resolve({ id: 'loc-b', is_primary: true }),
    );
    mockGetRegionalConfigScoped.mockImplementation((token: string) =>
      Promise.resolve(
        token === 'tok-a'
          ? { location_id: 'loc-a', locale: { value: 'id-ID', scope: 'organization' } }
          : { location_id: 'loc-b', locale: { value: 'en-US', scope: 'built_in' } },
      ),
    );
    wsState.current = 'tok-a';
    const { rerender } = render(<Tree />);
    await waitFor(() =>
      expect(mockGetPrimaryLocationScoped).toHaveBeenCalledWith('tok-a'),
    );

    wsState.current = 'tok-b';
    rerender(<Tree />);
    await waitFor(() =>
      expect(mockGetRegionalConfigScoped).toHaveBeenCalledWith('tok-b', 'loc-b'),
    );
    await waitFor(() => expect(probeLocale()).resolves.toBe('en'));

    // A's hanging read finally answers, and its chain read completes too:
    // the config call for tok-a proves the late answer was processed up
    // to the cancellation guard rather than merely never arriving.
    await act(async () => {
      resolvePrimaryA({ id: 'loc-a', is_primary: true });
    });
    await waitFor(() =>
      expect(mockGetRegionalConfigScoped).toHaveBeenCalledWith('tok-a', 'loc-a'),
    );
    await act(async () => {});
    expect(await probeLocale()).toBe('en');
    const probe = document.querySelector('[data-testid="locale-probe"]') as HTMLElement;
    expect(probe.dataset['org']).toBe('');
  });

  it('clears the previous org default when the new session chain read fails', async () => {
    // Session A's org configured Indonesian. The cashier switches to
    // session B and B's regional-chain read fails outright: the catch
    // arm must hand negotiation back to the browser heuristic, not
    // leave session A's org language governing session B's UI just
    // because B's answer never arrived.
    mockGetPrimaryLocationScoped.mockImplementation((token: string) =>
      token === 'tok-a'
        ? Promise.resolve({ id: 'loc-a', is_primary: true })
        : Promise.reject(new Error('chain unavailable')),
    );
    mockGetRegionalConfigScoped.mockResolvedValue({
      location_id: 'loc-a',
      locale: { value: 'id-ID', scope: 'organization' },
    });
    wsState.current = 'tok-a';
    const { rerender } = render(<Tree />);
    await waitFor(() => expect(probeLocale()).resolves.toBe('id'));

    wsState.current = 'tok-b';
    rerender(<Tree />);
    await waitFor(() =>
      expect(mockGetPrimaryLocationScoped).toHaveBeenCalledWith('tok-b'),
    );
    await waitFor(() => expect(probeLocale()).resolves.toBe('en'));
    const probe = document.querySelector('[data-testid="locale-probe"]') as HTMLElement;
    expect(probe.dataset['org']).toBe('');
    expect(mockGetRegionalConfigScoped).not.toHaveBeenCalledWith('tok-b', expect.anything());
  });

  it('clears the previous org default when the new session has no primary location', async () => {
    // Session A's org configured Indonesian. The cashier switches to
    // session B, whose workspace has no primary location at all
    // (getPrimaryLocationScoped resolves null, a legitimate answer):
    // there is no location to read the regional chain for, so the
    // bridge must clear A's org default and hand negotiation back to
    // the browser heuristic instead of leaving A's language governing
    // B's UI, and must not invent a chain read for a location that
    // does not exist.
    mockGetPrimaryLocationScoped.mockImplementation((token: string) =>
      token === 'tok-a'
        ? Promise.resolve({ id: 'loc-a', is_primary: true })
        : Promise.resolve(null),
    );
    mockGetRegionalConfigScoped.mockResolvedValue({
      location_id: 'loc-a',
      locale: { value: 'id-ID', scope: 'organization' },
    });
    wsState.current = 'tok-a';
    const { rerender } = render(<Tree />);
    await waitFor(() => expect(probeLocale()).resolves.toBe('id'));

    wsState.current = 'tok-b';
    rerender(<Tree />);
    await waitFor(() =>
      expect(mockGetPrimaryLocationScoped).toHaveBeenCalledWith('tok-b'),
    );
    await waitFor(() => expect(probeLocale()).resolves.toBe('en'));
    const probe = document.querySelector('[data-testid="locale-probe"]') as HTMLElement;
    expect(probe.dataset['org']).toBe('');
    expect(mockGetRegionalConfigScoped).not.toHaveBeenCalledWith('tok-b', expect.anything());
  });
});
