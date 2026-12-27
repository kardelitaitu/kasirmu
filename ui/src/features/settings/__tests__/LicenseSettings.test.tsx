import { useState } from 'react';
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import LicenseSettings from '../LicenseSettings';
import { POLL_INTERVAL_MS } from '../license-utils';
import { getLicenseStatus, checkLicenseStatusScoped } from '@/api/license';
import { setShellKind } from '@/utils/shellKind';
import type * as BrowserModule from '@/api/browser';

const mockAddToast = vi.fn();

vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast }),
}));

vi.mock('@/api/license', () => ({
  getLicenseStatus: vi.fn(),
  checkLicenseStatusScoped: vi.fn(),
}));

// ── The dashboard hand-off seam ────────────────────────────────
//
// The not-activated empty state tells the operator to activate a licence and
// used to stop there, on a screen that can only READ one. Activation is bound
// to the merchant ACCOUNT, so the section's only honest action is to open the
// web dashboard. Pinned below by clicking the button; the URL it builds is
// pinned in dashboardActivationUrl.test.ts.
const activationOpened = vi.hoisted(() => ({ locales: [] as string[] }));
vi.mock('@/api/browser', async (importOriginal) => ({
  ...(await importOriginal<typeof BrowserModule>()),
  openDashboardActivation: (locale: string) => {
    activationOpened.locales.push(locale);
  },
}));

const { mockL10n, mockUseLocalization } = vi.hoisted(() => {
  const mockL10n = {
    getString: (id: string) => {
      const map: Record<string, string> = {
        'settings-loading': 'Loading…',
        'settings-retry': 'Retry',
        'settings-section-license': 'License',
        'settings-license-load-failed': 'Failed to load license info',
        'settings-license-tier': 'Tier',
        'settings-license-tier-free': 'Free',
        'settings-license-tier-pro': 'Pro',
        'settings-license-tier-premium': 'Premium',
        'settings-license-tier-enterprise': 'Enterprise',
        'settings-license-status-label': 'Status',
        'settings-license-status-active': 'active',
        'settings-license-expires': 'Expires',
        'settings-license-grace': 'Grace Period Until',
        'settings-license-max-stores': 'Max Stores',
        'settings-license-max-pos': 'Max POS Instances',
        'settings-license-unlimited': 'Unlimited',
        'settings-license-tenant-id': 'Tenant ID',
        'settings-license-allowed-types': 'Allowed Workspace Types',
        'settings-license-allowed-types-all': 'All',
        'settings-license-not-activated':
          'No license activated. Activate a license to see details here.',
        'settings-license-activate': 'Activate in the web dashboard',
        'settings-license-server-status': 'Server Status',
        'settings-license-live-online': 'Live',
        'settings-license-live-offline': 'Offline',
        'settings-license-live-inactive': 'Inactive',
        'settings-license-live-checking': 'Checking…',
        'settings-license-last-checked': 'Last checked: {when}',
        'settings-license-just-now': 'just now',
        'settings-license-seconds-ago': '{seconds}s ago',
        'settings-license-minutes-ago': '{minutes}m ago',
        'settings-license-refresh': 'Refresh',
        'settings-license-refresh-aria': 'Refresh license status',
        'settings-license-poll-offline': 'Server unreachable',
        'settings-license-server-tier': 'Server Tier',
        'settings-license-server-active': 'Server Active',
        'settings-license-server-expires': 'Server Expires',
        'settings-license-server-results': 'License Check Results',
        'settings-license-server-status-retrieved':
          'Server license status retrieved.',
        'settings-license-server-check-failed': 'Server check failed',
        'settings-license-yes': 'Yes',
        'settings-license-no': 'No',
        'settings-license-ws-retail': 'Retail',
        'settings-license-ws-restaurant': 'Restaurant',
        'settings-license-ws-cafe': 'Café',
        'settings-license-ws-warehouse': 'Warehouse',
        // Subscription actions (desktop-only, shell-gated).
        'settings-license-subscription-actions': 'Subscription',
        'settings-license-pause-subscription': 'Pause subscription',
        'settings-license-pause-aria': 'Pause subscription for 1 month',
        'settings-license-pause-success': 'Subscription paused. Resume anytime.',
        'settings-license-resume-subscription': 'Resume subscription',
        'settings-license-resume-aria': 'Resume paused subscription',
        'settings-license-resume-success': 'Subscription resumed!',
        'settings-license-paused-until': 'Paused until',
        // Exit survey modal (rendered by this card when Pause is pressed).
        'exit-survey-title': 'Before you pause...',
        // ADR #58 §2.3 pre-expiry re-authentication banner.
        'settings-license-reauth-banner-title': 'Subscription Renewal Check Required',
        'settings-license-reauth-banner-desc':
          'Your subscription expires in { $days } days. Connect to the internet to re-authenticate with the license server.',
        'settings-license-reauth-action': 'Verify Online Now',
        // OverQuotaCard (§J) — mounted by this card, drained by @/api/subscription in tests.
        'settings-license-quota-title': 'Quota status',
        'settings-license-quota-intro':
          'Resources measured against the { $tier } tier quotas \u2014 the same numbers the creation gates enforce.',
        'settings-license-quota-load-failed': 'Could not load the quota assessment.',
        'settings-license-quota-refresh': 'Refresh',
        'settings-license-quota-ok': 'Everything is within quota.',
        'settings-license-quota-over-aria': 'Over-quota resources',
        'settings-license-quota-over-heading': 'Over quota \u2014 archive or upgrade',
        'settings-license-quota-over-line': '{ $current } of { $limit } \u2014 { $excess } over',
        'settings-license-quota-guidance':
          'Archive unused resources in the relevant screen, or upgrade the tier to raise the limits. Nothing was deleted automatically.',
        'settings-license-quota-remedy-aria': 'Workspace register remediation',
        'settings-license-quota-remedy-title': 'Workspace registers',
        'settings-license-quota-remedy-hint':
          'Suspend the surplus registers of { $store }, or restore the ones an earlier downgrade suspended. Only this store is affected.',
        'settings-license-quota-remedy-suspend': 'Suspend surplus',
        'settings-license-quota-remedy-recover': 'Restore suspended',
        'settings-license-quota-remedy-suspended':
          '{ $count } surplus register(s) suspended. They are disabled, not deleted.',
        'settings-license-quota-remedy-recovered': '{ $count } suspended register(s) restored.',
        'settings-license-quota-remedy-none':
          'Nothing to change \u2014 no register of this store is over the limit or suspended.',
        'settings-license-quota-remedy-failed-detail':
          'That action failed: { $reason }. The quota numbers above are unchanged.',
        'settings-license-quota-loc-aria': 'Per-location quota limits',
        'settings-license-quota-loc-title': 'Per-location limits',
      };
      return map[id] || id;
    },
    // Empty bundles array: the en-US fallback is used by locale formatting.
    bundles: [],
  };
  const mockUseLocalization = vi.fn(() => ({ l10n: mockL10n }));
  return { mockL10n, mockUseLocalization };
});

vi.mock('@fluent/react', () => ({
  Localized: ({ children }: { children: React.ReactNode }) => <>{children}</>,
  useLocalization: mockUseLocalization,
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, header }: { children: React.ReactNode; header?: React.ReactNode }) => (
    <div data-testid="card">
      {header}
      {children}
    </div>
  ),
}));

vi.mock('@/components/Button', () => ({
  Button: ({ children, variant, loading, onClick, ...rest }: { children: React.ReactNode; variant?: string; loading?: boolean; onClick?: React.MouseEventHandler<HTMLButtonElement>; [key: string]: unknown }) => (
    <button
      onClick={onClick}
      disabled={loading}
      data-variant={variant}
      data-loading={loading ? 'true' : 'false'}
      aria-label={typeof rest['aria-label'] === 'string' ? rest['aria-label'] : undefined}
      aria-busy={loading ? 'true' : undefined}
      data-testid={typeof rest['data-testid'] === 'string' ? rest['data-testid'] : undefined}
    >
      {loading ? 'Loading…' : children}
    </button>
  ),
}));

/** Build a valid license payload for tests. */
function makePayload(overrides: Record<string, unknown> = {}) {
  return {
    tenant_id: 'abc123-tenant',
    tier_key: 'pro',
    status: 'active',
    max_stores: 5,
    max_pos_instances: 10,
    allowed_types: ['retail', 'restaurant'],
    starts_at: '2025-01-01T00:00:00Z',
    expires_at: '2026-01-01T00:00:00Z',
    grace_until: '2026-02-01T00:00:00Z',
    issued_at: '2025-01-01T00:00:00Z',
    ...overrides,
  };
}

const VALID_LICENSE_STATUS = {
  isActive: true,
  status: 'valid' as const,
  tier: 'pro',
  payload: JSON.stringify(makePayload()),
  message: null,
};

const SERVER_STATUS = {
  tenantId: 'abc123-tenant',
  status: 'active',
  tier: 'pro',
  active: true,
  // ADR #58 §2.4a.2: the device verdict rides the status payload.
  deviceRevoked: false,
  expiresAt: '2026-01-01T00:00:00Z',
  graceUntil: '2026-02-01T00:00:00Z',
  maxLocations: 5,
};

describe('LicenseSettings', () => {
  // ── 1. Loading state ──────────────────────────────────────
  describe('Loading state', () => {
    it('shows skeleton loading while getLicenseStatus is pending', () => {
      let resolve: (value: typeof VALID_LICENSE_STATUS) => void = () => {};
      vi.mocked(getLicenseStatus).mockReturnValue(
        new Promise((r) => { resolve = r; }),
      );
      const { container } = render(<LicenseSettings />);
      // Skeleton rows replace the old "Loading…" text.
      expect(container.querySelector('.settings-license-skeleton')).toBeInTheDocument();
      expect(container.querySelector('.settings-license-skeleton-row')).toBeInTheDocument();
      resolve(VALID_LICENSE_STATUS);
    });

    it('loading container has role="status" for screen readers', async () => {
      let resolve: (value: typeof VALID_LICENSE_STATUS) => void = () => {};
      vi.mocked(getLicenseStatus).mockReturnValue(
        new Promise((r) => { resolve = r; }),
      );
      const { container } = render(<LicenseSettings />);
      const statusEl = container.querySelector('[role="status"]');
      expect(statusEl).toBeInTheDocument();
      expect(statusEl).toHaveAttribute('aria-live', 'polite');
      resolve(VALID_LICENSE_STATUS);
    });
  });

  // ── 2. Error state ────────────────────────────────────────
  describe('Error state', () => {
    it('shows error message when getLicenseStatus rejects', async () => {
      vi.mocked(getLicenseStatus).mockRejectedValue(
        new Error('Network offline'),
      );
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Failed to load license info')).toBeInTheDocument();
      });
    });

    it('shows generic error when rejection is not an Error instance', async () => {
      vi.mocked(getLicenseStatus).mockRejectedValue('some string error');
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          screen.getByText('Failed to load license info'),
        ).toBeInTheDocument();
      });
    });

    it('error container has role="alert"', async () => {
      vi.mocked(getLicenseStatus).mockRejectedValue(new Error('fail'));
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        expect(container.querySelector('[role="alert"]')).toBeInTheDocument();
      });
    });

    it('Retry button has aria-label', async () => {
      vi.mocked(getLicenseStatus).mockRejectedValue(new Error('fail'));
      render(<LicenseSettings />);
      await waitFor(() => {
        const btn = screen.getByRole('button', { name: /retry/i });
        expect(btn).toHaveAttribute('aria-label', 'Retry');
      });
    });

    it('clicking Retry re-invokes getLicenseStatus', async () => {
      vi.mocked(getLicenseStatus)
        .mockRejectedValueOnce(new Error('fail'))
        .mockResolvedValueOnce(VALID_LICENSE_STATUS);

      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Failed to load license info')).toBeInTheDocument();
      });
      expect(getLicenseStatus).toHaveBeenCalledTimes(1);

      await userEvent.click(screen.getByRole('button', { name: /retry/i }));
      expect(getLicenseStatus).toHaveBeenCalledTimes(2);
      await waitFor(() => {
        expect(screen.getByText('Pro')).toBeInTheDocument();
      });
    });
  });

  // ── 3. Not-activated state ────────────────────────────────
  describe('Not-activated state', () => {
    it('shows message when payload is null', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        isActive: false,
        status: 'missing',
        tier: null,
        payload: null,
        message: null,
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          screen.getByText(
            'No license activated. Activate a license to see details here.',
          ),
        ).toBeInTheDocument();
      });
    });

    it('not-activated message has role="status"', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        isActive: false,
        status: 'missing',
        tier: null,
        payload: null,
        message: null,
      });
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        const el = container.querySelector('[role="status"]');
        expect(el).toBeInTheDocument();
        // The empty state renders a lock icon SVG + text inside a div, not a <p>.
        expect(el!.tagName).toBe('DIV');
        expect(el!.querySelector('.settings-license-empty-icon')).toBeInTheDocument();
      });
    });

    it('offers the web dashboard as the way to act on it', async () => {
      // The copy is an instruction ("Activate a license…"), and before this
      // button the screen was a dead end: it can read a licence but never grant
      // one, because activation is bound to the merchant account.
      activationOpened.locales = [];
      vi.mocked(getLicenseStatus).mockResolvedValue({
        isActive: false,
        status: 'missing',
        tier: null,
        payload: null,
        message: null,
      });
      render(<LicenseSettings />);

      const button = await screen.findByTestId('settings-license-activate');
      expect(button).toHaveTextContent('Activate in the web dashboard');
      await userEvent.click(button);
      // No LocaleProvider here, so the context default (Indonesian, the product
      // default) is what the helper receives.
      expect(activationOpened.locales).toEqual(['id']);
    });

    it('does not offer the action once a licence is present', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue(VALID_LICENSE_STATUS);
      render(<LicenseSettings />);
      await waitFor(() => { expect(screen.getByText('Pro')).toBeInTheDocument(); });
      expect(screen.queryByTestId('settings-license-activate')).not.toBeInTheDocument();
    });
  });

  // ── 4. Normal render with valid payload ───────────────────
  describe('Normal render', () => {
    beforeEach(() => {
      vi.mocked(getLicenseStatus).mockResolvedValue(VALID_LICENSE_STATUS);
    });

    it('displays tier with correct label', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Pro')).toBeInTheDocument();
      });
    });

    it('applies correct CSS class for tier badge', async () => {
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          container.querySelector('.settings-license-value--tier-pro'),
        ).toBeInTheDocument();
      });
    });

    it('displays status field', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('active')).toBeInTheDocument();
      });
    });

    it('active status has --active CSS class', async () => {
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          container.querySelector('.settings-license-value--active'),
        ).toBeInTheDocument();
      });
    });

    it('non-active status has --warning CSS class', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(makePayload({ status: 'gracePeriod' })),
      });
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          container.querySelector('.settings-license-value--warning'),
        ).toBeInTheDocument();
      });
    });

    it('displays formatted expiry date', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        // formatDate converts RFC 3339 to locale date; year appears in both
        // the local expiry row and the server check results, so getAllByText
        const yearMatches = screen.getAllByText(/2026/);
        expect(yearMatches.length).toBeGreaterThanOrEqual(1);
      });
    });

    it('displays formatted grace period date', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText(/February/)).toBeInTheDocument();
      });
    });

    it('displays max stores count', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('5')).toBeInTheDocument();
      });
    });

    it('shows "Unlimited" when max_stores is 0', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(makePayload({ max_stores: 0 })),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getAllByText('Unlimited').length).toBeGreaterThanOrEqual(1);
      });
    });

    it('displays max POS instances count', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('10')).toBeInTheDocument();
      });
    });

    it('shows "Unlimited" when max_pos_instances is 0', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(makePayload({ max_pos_instances: 0 })),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getAllByText('Unlimited').length).toBeGreaterThanOrEqual(1);
      });
    });

    it('displays tenant ID in monospace', async () => {
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          container.querySelector('.settings-license-value--mono'),
        ).toBeInTheDocument();
        expect(screen.getByText('abc123-tenant')).toBeInTheDocument();
      });
    });

    it('license section container has role="region" with aria-label', async () => {
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        const region = container.querySelector(
          '.settings-license-section[role="region"]',
        );
        expect(region).toHaveAttribute('aria-label', 'License');
      });
    });
  });

  // ── 5. Allowed types display ──────────────────────────────
  describe('Allowed workspace types', () => {
    it('displays comma-joined workspace type labels', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(
          makePayload({ allowed_types: ['retail', 'restaurant', 'cafe'] }),
        ),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          screen.getByText('Retail, Restaurant, Café'),
        ).toBeInTheDocument();
      });
    });

    it('shows localized "All" when allowed_types is empty', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(makePayload({ allowed_types: [] })),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('All')).toBeInTheDocument();
      });
    });

    it('gracefully handles null allowed_types (null-safe guard)', async () => {
      // Simulate an older payload that omits allowed_types
      const payloadWithoutTypes = {
        tenant_id: 'abc123-tenant',
        tier_key: 'pro',
        status: 'active',
        max_stores: 5,
        max_pos_instances: 10,
        starts_at: '2025-01-01T00:00:00Z',
        expires_at: '2026-01-01T00:00:00Z',
        grace_until: '2026-02-01T00:00:00Z',
        issued_at: '2025-01-01T00:00:00Z',
      };
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(payloadWithoutTypes),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        // Should not crash, and should show "All" since undefined ?? [] = []
        expect(screen.getByText('All')).toBeInTheDocument();
      });
    });

    it('falls back to raw slug for unmapped workspace types', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(
          makePayload({ allowed_types: ['unknown-type'] }),
        ),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('unknown-type')).toBeInTheDocument();
      });
    });
  });

  // ── 6. JSON payload edge cases ────────────────────────────
  describe('JSON payload edge cases', () => {
    it('handles malformed JSON payload gracefully', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        isActive: true,
        status: 'valid',
        tier: null,
        payload: '{ not valid json }',
        message: null,
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        // Should fall through to error state since JSON.parse throws
        expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
      });
    });

    it('handles empty string payload gracefully', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        isActive: true,
        status: 'valid',
        tier: null,
        payload: '',
        message: null,
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        // Empty string is falsy, so payload is treated as null → not-activated
        expect(
          screen.getByText(
            'No license activated. Activate a license to see details here.',
          ),
        ).toBeInTheDocument();
      });
    });

    it('handles payload with unexpected shape (missing all fields)', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        isActive: true,
        status: 'valid',
        tier: null,
        payload: '{}',
        message: null,
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        // When fields are undefined, String(undefined) renders the literal
        // string "undefined" for both max_stores and max_pos_instances.
        // The component doesn't crash.
        const undefs = screen.getAllByText('undefined');
        expect(undefs.length).toBeGreaterThanOrEqual(2);
      });
    });

    it('handles numeric 0 expiry gracefully', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(makePayload({ max_stores: 0, max_pos_instances: 0 })),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        const unlimited = screen.getAllByText('Unlimited');
        expect(unlimited.length).toBe(2); // both stores and instances
      });
    });
  });

  // ── 7. Server status check (manual refresh) ───────────────
  describe('Manual refresh', () => {
    beforeEach(() => {
      vi.mocked(getLicenseStatus).mockResolvedValue(VALID_LICENSE_STATUS);
      // Auto-poll succeeds on first call; individual tests override for error cases.
      vi.mocked(checkLicenseStatusScoped).mockReset();
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue(SERVER_STATUS);
    });

    it('Refresh button is present after first poll and has aria-label', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        const btn = screen.getByRole('button', {
          name: /refresh license status/i,
        });
        expect(btn).toHaveAttribute('aria-label', 'Refresh license status');
      });
    });

    it('clicking Refresh calls checkLicenseStatusScoped', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          screen.getByRole('button', { name: /refresh license status/i }),
        ).toBeInTheDocument();
      });

      const initialCount = vi.mocked(checkLicenseStatusScoped).mock.calls.length;
      await userEvent.click(
        screen.getByRole('button', { name: /refresh license status/i }),
      );
      expect(vi.mocked(checkLicenseStatusScoped).mock.calls.length).toBe(initialCount + 1);
    });

    it('shows server results after successful refresh', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        // Server section auto-appears after first poll
        const tierMatches = screen.getAllByText('Pro');
        expect(tierMatches.length).toBeGreaterThanOrEqual(2);
        expect(screen.getByText('Yes')).toBeInTheDocument();
      });
    });

    it('shows "No" when server active is false', async () => {
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue({
        ...SERVER_STATUS,
        active: false,
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('No')).toBeInTheDocument();
      });
    });

    it('server results region has role="region" with aria-label', async () => {
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        const region = container.querySelector(
          '.settings-license-server-section[role="region"]',
        );
        expect(region).toHaveAttribute('aria-label', 'License Check Results');
      });
    });

    it('does not show expiresAt row when server returns null', async () => {
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue({
        ...SERVER_STATUS,
        expiresAt: null,
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Yes')).toBeInTheDocument();
      });
      expect(screen.queryByText('Server Expires')).not.toBeInTheDocument();
    });

    it('shows info toast on successful refresh', async () => {
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          screen.getByRole('button', { name: /refresh license status/i }),
        ).toBeInTheDocument();
      });

      await userEvent.click(
        screen.getByRole('button', { name: /refresh license status/i }),
      );

      await waitFor(() => {
        expect(mockAddToast).toHaveBeenCalledWith({
          type: 'info',
          message: 'Server license status retrieved.',
        });
      });
    });

    it('shows error toast on failed refresh', async () => {
      // Auto-poll uses the resolved mock; the click will use the Once.
      vi.mocked(checkLicenseStatusScoped)
        .mockResolvedValueOnce(SERVER_STATUS)
        .mockRejectedValueOnce(new Error('Server unreachable'));

      render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          screen.getByRole('button', { name: /refresh license status/i }),
        ).toBeInTheDocument();
      });

      await userEvent.click(
        screen.getByRole('button', { name: /refresh license status/i }),
      );

      await waitFor(() => {
        expect(mockAddToast).toHaveBeenCalledWith({
          type: 'error',
          message: 'Server check failed',
        });
      });
    });

    it('shows generic error toast for non-Error rejection', async () => {
      // Auto-poll succeeds, then manual click fails.
      vi.mocked(checkLicenseStatusScoped)
        .mockResolvedValueOnce(SERVER_STATUS)
        .mockRejectedValueOnce('timeout');

      render(<LicenseSettings />);
      await waitFor(() => {
        expect(
          screen.getByRole('button', { name: /refresh license status/i }),
        ).toBeInTheDocument();
      });

      await userEvent.click(
        screen.getByRole('button', { name: /refresh license status/i }),
      );

      await waitFor(() => {
        expect(mockAddToast).toHaveBeenCalledWith({
          type: 'error',
          message: 'Server check failed',
        });
      });
    });
  });

  // ── 8. Polling behavior ───────────────────────────────────
  describe('Polling behavior', () => {
    let origSetInterval: typeof globalThis.setInterval;

    beforeEach(() => {
      vi.mocked(getLicenseStatus).mockResolvedValue(VALID_LICENSE_STATUS);
      origSetInterval = globalThis.setInterval;
    });

    afterEach(() => {
      // Always restore real timers + setInterval to prevent leakage.
      vi.useRealTimers();
      globalThis.setInterval = origSetInterval;
    });

    it('registers the poll interval at POLL_INTERVAL_MS (5 min, not 30 s)', async () => {
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue(SERVER_STATUS);
      const intervals: number[] = [];
      globalThis.setInterval = ((fn: (...args: unknown[]) => void, ms: number, ...args: unknown[]) => {
        intervals.push(ms);
        return origSetInterval(fn, Number.MAX_SAFE_INTEGER, ...args);
      }) as typeof globalThis.setInterval;

      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Live')).toBeInTheDocument();
      });

      // The licence server meters a shared credential lane, so the poll must be
      // minutes apart, not the 30 s cadence (120 requests/hour) it used to spend.
      expect(POLL_INTERVAL_MS).toBe(300_000);
      expect(intervals).toContain(POLL_INTERVAL_MS);
      expect(intervals).not.toContain(30_000);
    });

    it('shows "Checking…" before first poll completes', async () => {
      vi.mocked(checkLicenseStatusScoped).mockReturnValue(
        new Promise(() => {}), // never resolves
      );
      render(<LicenseSettings />);
      // waitFor: payload loads async → polling effect fires → "Checking…" renders
      await waitFor(() => {
        expect(screen.getByText('Checking…')).toBeInTheDocument();
      });
    });

    it('shows "Live" after successful poll with active status', async () => {
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue(SERVER_STATUS);
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Live')).toBeInTheDocument();
      });
    });

    it('shows "Inactive" after poll with inactive status', async () => {
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue({
        ...SERVER_STATUS,
        active: false,
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Inactive')).toBeInTheDocument();
      });
    });

    it('shows "Offline" after MAX_POLL_FAILURES consecutive failures', async () => {
      vi.mocked(checkLicenseStatusScoped)
        .mockResolvedValueOnce(SERVER_STATUS)   // auto-poll (immediate)
        .mockRejectedValueOnce(new Error('f1')) // interval tick 1
        .mockRejectedValueOnce(new Error('f2')) // interval tick 2
        .mockRejectedValueOnce(new Error('f3')); // interval tick 3

      // Override setInterval to fire the callback 3× synchronously.
      globalThis.setInterval = ((fn: (...args: unknown[]) => void, _ms: number, ...args: unknown[]) => {
        fn(...args);
        fn(...args);
        fn(...args);
        return origSetInterval(fn, Number.MAX_SAFE_INTEGER, ...args);
      }) as typeof globalThis.setInterval;

      render(<LicenseSettings />);

      await waitFor(() => {
        expect(screen.getByText('Offline')).toBeInTheDocument();
      });
    });

    it('shows live dot with online class after successful poll', async () => {
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue(SERVER_STATUS);
      const { container } = render(<LicenseSettings />);
      await waitFor(() => {
        const dot = container.querySelector('.settings-license-live-dot--online');
        expect(dot).toBeInTheDocument();
      });
    });

    it('shows live dot with offline class after failures', async () => {
      vi.mocked(checkLicenseStatusScoped)
        .mockResolvedValueOnce(SERVER_STATUS)   // auto-poll (immediate)
        .mockRejectedValueOnce(new Error('f1')) // interval tick 1
        .mockRejectedValueOnce(new Error('f2')) // interval tick 2
        .mockRejectedValueOnce(new Error('f3')); // interval tick 3

      globalThis.setInterval = ((fn: (...args: unknown[]) => void, _ms: number, ...args: unknown[]) => {
        fn(...args);
        fn(...args);
        fn(...args);
        return origSetInterval(fn, Number.MAX_SAFE_INTEGER, ...args);
      }) as typeof globalThis.setInterval;

      const { container } = render(<LicenseSettings />);

      await waitFor(() => {
        const dot = container.querySelector('.settings-license-live-dot--offline');
        expect(dot).toBeInTheDocument();
      });
    });

    it('shows last-checked timestamp after poll', async () => {
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue(SERVER_STATUS);
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText(/Last checked:/)).toBeInTheDocument();
        expect(screen.getByText(/just now/)).toBeInTheDocument();
      });
    });

    it('does not re-fire getLicenseStatus on parent re-render with unstable l10n', async () => {
      vi.mocked(checkLicenseStatusScoped).mockResolvedValue(SERVER_STATUS);
      vi.mocked(getLicenseStatus).mockClear();

      // Simulate LocaleProvider creating a new ReactLocalization on every render
      // (the pre-fix behavior that caused the "Checking…" hang).
      let callCount = 0;
      mockUseLocalization.mockImplementation(() => ({
        l10n: { getString: (id: string) => mockL10n.getString(id), _seq: callCount++, bundles: [] },
      }));

      // Use a test harness that forces parent re-renders.
      function Harness() {
        const [, force] = useState(0);
        return (
          <div>
            <LicenseSettings />
            <button data-testid="force-render" onClick={() => force((n) => n + 1)}>
              Force
            </button>
          </div>
        );
      }

      render(<Harness />);

      // Wait for initial load + first poll to complete.
      await waitFor(() => {
        expect(screen.getByText('Live')).toBeInTheDocument();
      });

      // getLicenseStatus should be called exactly once (initial mount).
      expect(getLicenseStatus).toHaveBeenCalledTimes(1);
      expect(checkLicenseStatusScoped).toHaveBeenCalledTimes(1);

      // Force several parent re-renders.
      const forceBtn = screen.getByTestId('force-render');
      await userEvent.click(forceBtn);
      await userEvent.click(forceBtn);
      await userEvent.click(forceBtn);

      // After re-renders with unstable l10n, getLicenseStatus must NOT have
      // been called again — the empty-dep useCallback for load() prevents it.
      expect(getLicenseStatus).toHaveBeenCalledTimes(1);
      // checkLicenseStatusScoped should still be exactly 1 (the initial poll).
      // The polling effect's interval was never reset because pollTick has
      // stable deps (no l10n dependency).
      expect(checkLicenseStatusScoped).toHaveBeenCalledTimes(1);
    });
  });

  // ── 8. Tier variants ──────────────────────────────────────
  describe('Tier badge variants', () => {
    it.each([
      ['free', 'Free', 'settings-license-value--tier-free'],
      ['pro', 'Pro', 'settings-license-value--tier-pro'],
      ['premium', 'Premium', 'settings-license-value--tier-premium'],
      ['enterprise', 'Enterprise', 'settings-license-value--tier-enterprise'],
    ])(
      'displays %s tier with label "%s" and CSS class %s',
      async (tierKey, expectedLabel, expectedClass) => {
        vi.mocked(getLicenseStatus).mockResolvedValue({
          ...VALID_LICENSE_STATUS,
          payload: JSON.stringify(makePayload({ tier_key: tierKey })),
        });
        const { container } = render(<LicenseSettings />);
        await waitFor(() => {
          expect(screen.getByText(expectedLabel)).toBeInTheDocument();
          expect(
            container.querySelector(`.${expectedClass}`),
          ).toBeInTheDocument();
        });
      },
    );

    it('shows raw tier slug for unknown tiers', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(makePayload({ tier_key: 'custom_tier' })),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('custom_tier')).toBeInTheDocument();
      });
    });
  });

  // ── Shell-gated subscription actions ───────────────────────
  //
  // pause_subscription[_scoped] and resume_subscription[_scoped] are
  // registered on the desktop shell only, so the tablet must not offer the two
  // buttons: a control that always fails is worse than an absent one, and the
  // pause path PERSISTS the exit-survey answer (set_setting_scoped, which the
  // tablet does register) before the pause invoke rejects — a retention signal
  // for an action that never happened.
  //
  // The shell is switched through the same seam the entry points use
  // (setShellKind), the way useAuthConnection.test.tsx already does.
  //
  // `stepAccountCopy.test.tsx` was named here too until round 176: it was deleted with
  // the setup wizard (`badd31d2e`), so the citation pointed at a file that no longer
  // exists. Removed rather than re-pointed — the surviving name is the one test that
  // both uses `setShellKind` and is itself a connection test, which is the likeness the
  // sentence is drawing.
  describe('Shell-gated subscription actions', () => {
    afterEach(() => {
      // Restored, so no later case can inherit the tablet shell.
      setShellKind('desktop');
    });

    it('renders pause for an active licence on the desktop shell', async () => {
      setShellKind('desktop');
      vi.mocked(getLicenseStatus).mockResolvedValue(VALID_LICENSE_STATUS);
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Pause subscription')).toBeInTheDocument();
      });
    });

    it('hides pause for an active licence on the tablet shell', async () => {
      setShellKind('tablet');
      vi.mocked(getLicenseStatus).mockResolvedValue(VALID_LICENSE_STATUS);
      render(<LicenseSettings />);
      // The screen still mounts and shows the subscription state...
      await waitFor(() => {
        expect(screen.getByText('Pro')).toBeInTheDocument();
      });
      // ...without the action that cannot run there.
      expect(screen.queryByText('Pause subscription')).not.toBeInTheDocument();
    });

    it('hides resume for a paused licence on the tablet shell', async () => {
      setShellKind('tablet');
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(makePayload({ status: 'paused' })),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Paused until')).toBeInTheDocument();
      });
      expect(screen.queryByText('Resume subscription')).not.toBeInTheDocument();
    });

    it('renders resume for a paused licence on the desktop shell', async () => {
      setShellKind('desktop');
      vi.mocked(getLicenseStatus).mockResolvedValue({
        ...VALID_LICENSE_STATUS,
        payload: JSON.stringify(makePayload({ status: 'paused' })),
      });
      render(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText('Resume subscription')).toBeInTheDocument();
      });
    });
  });
});
