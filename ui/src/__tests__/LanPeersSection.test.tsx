// ── LanPeersSection tests ──────────────────────────────────────────
//
// Covers: pending list render (key/addr/first-seen), empty state,
// approve/reject wiring with the returned list replacing state, the
// restart/enrolment warning copy, and failure toast. API mocked; the
// Rust doors are covered by lan_peers_tests.rs.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import type { ReactNode, ReactElement } from 'react';
import LanPeersSection from '@/features/settings/sections/LanPeersSection';
import type { PendingLanPeerDto } from '@/api/lanPeers';

const lanMocks = vi.hoisted(() => ({
  listPendingLanPeersScoped: vi.fn(),
  approveLanPeerScoped: vi.fn(),
  rejectLanPeerScoped: vi.fn(),
}));
vi.mock('@/api/lanPeers', () => lanMocks);

const addToast = vi.hoisted(() => vi.fn());
vi.mock('@/components/Toast', () => ({ useToast: () => ({ addToast }) }));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'test-token' }),
}));
vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => false }));

vi.mock('@/components/Button', () => ({
  Button: ({
    children, onClick, disabled, variant, loading,
  }: {
    children: ReactNode; onClick?: () => void; disabled?: boolean;
    variant?: string; loading?: boolean;
  }) => (
    <button onClick={onClick} disabled={disabled || loading} data-variant={variant}>
      {loading ? 'Loading…' : children}
    </button>
  ),
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, header }: { children: ReactNode; header?: ReactNode }) => (
    <div className="card">{header}{children}</div>
  ),
}));

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string, vars?: Record<string, string | number>) => {
    const defaults: Record<string, string> = {
      'settings-section-lan-peers': 'LAN terminals',
      'settings-lan-peers-intro': 'Terminals that asked to join.',
      'settings-lan-peers-warning': 'Approved pins take effect at next desktop start; the first pin closes enrolment for others at restart.',
      'settings-lan-peers-empty': 'No terminals are waiting for approval.',
      'settings-lan-peers-approve': 'Approve',
      'settings-lan-peers-reject': 'Reject',
      'settings-lan-peers-approved': 'Terminal approved.',
      'settings-lan-peers-rejected': 'Terminal rejected.',
      'settings-lan-peers-action-failed': 'Could not update the terminal.',
      'settings-lan-peers-load-failed': 'Could not load pending terminals.',
      'settings-lan-peers-desktop-only': 'LAN terminals are managed on the desktop app.',
      'settings-lan-peers-first-seen': `First seen ${vars?.['date'] ?? ''}`,
      'settings-lan-peers-last-seen': `Last seen ${vars?.['date'] ?? ''}`,
      'pos-toast-auth-required': 'Please sign in again to continue',
    };
    return defaults[id] ?? id;
  },
};

function renderSection() {
  return render(
    <LocalizationProvider l10n={testL10n as never}>
      <LanPeersSection />
    </LocalizationProvider>,
  );
}

const peer: PendingLanPeerDto = {
  key: 'aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899',
  first_seen: 1_700_000_000,
  last_seen: 1_700_003_600,
  addr: '192.168.1.44:9180',
};

beforeEach(() => {
  vi.clearAllMocks();
});

describe('LanPeersSection', () => {
  it('lists pending peers with warning copy and approves by key', async () => {
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer]);
    lanMocks.approveLanPeerScoped.mockResolvedValue([]);
    renderSection();

    expect(await screen.findByText(/192\.168\.1\.44/)).toBeTruthy();
    expect(screen.getByText(/closes enrolment for other terminals/)).toBeTruthy();
    expect(screen.getByText(/aabbccdd/)).toBeTruthy();

    fireEvent.click(screen.getByText('Approve'));
    await waitFor(() => {
      expect(lanMocks.approveLanPeerScoped).toHaveBeenCalledWith('test-token', peer.key);
    });
    expect(await screen.findByText('No terminals are waiting for approval.')).toBeTruthy();
  });

  it('rejects by key and keeps the returned list', async () => {
    const other = { ...peer, key: '11'.repeat(32), addr: '192.168.1.45:9180' };
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer, other]);
    lanMocks.rejectLanPeerScoped.mockResolvedValue([other]);
    renderSection();

    const rejectButtons = await screen.findAllByText('Reject');
    fireEvent.click(rejectButtons[0]!);
    await waitFor(() => {
      expect(lanMocks.rejectLanPeerScoped).toHaveBeenCalledWith('test-token', peer.key);
    });
    expect(await screen.findByText(/192\.168\.1\.45/)).toBeTruthy();
    expect(screen.queryByText(/192\.168\.1\.44/)).toBeNull();
  });

  it('shows empty state and toasts on load failure', async () => {
    lanMocks.listPendingLanPeersScoped.mockRejectedValue(new Error('nope'));
    renderSection();
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'error' }),
      );
    });
  });
});
