//! LoyaltyManagementScreen guards and keyboard layer (round 132).
//!
//! The 27-case sibling suite proves the screen RENDERS and saves on the happy
//! path. This file drives what it never reached: the no-session load, an
//! unparsable stamp, a customer the list does not contain, the row's keyboard
//! toggle, the Accounts tab button, a refused tier save and the save latch.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import loyaltyFtl from '@/locales/loyalty.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { makeSubscriptionCaps } from '@/__tests__/test-utils/mocks/subscriptionCaps';

const wsState = vi.hoisted(() => ({ sessionToken: 'tok-1' as string | null }));

const loyaltyApiMocks = vi.hoisted(() => ({
  listAccounts: vi.fn(),
  listTiers: vi.fn(),
  updateTier: vi.fn(),
  listCustomers: vi.fn(),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsState.sessionToken }),
}));

vi.mock('@/contexts/SubscriptionContext', () => ({
  useSubscription: () => ({ caps: makeSubscriptionCaps({ supportsLoyalty: true }) }),
}));

vi.mock('@/api/loyalty', () => ({
  listLoyaltyAccounts: loyaltyApiMocks.listAccounts,
  listLoyaltyTiers: loyaltyApiMocks.listTiers,
  updateLoyaltyTier: loyaltyApiMocks.updateTier,
}));

vi.mock('@/api/customers', () => ({
  listCustomersScoped: loyaltyApiMocks.listCustomers,
}));

import LoyaltyManagementScreen from '@/features/loyalty/LoyaltyManagementScreen';

const TIERS = [
  { id: 'tier-bronze', name: 'Bronze', min_points: 0, points_per_unit: 10, earn_multiplier_millionths: 1_000_000, colour: '#cd7f32', sort_order: 1, created_at: '2025-01-01T00:00:00.000Z' },
];

const ACCOUNTS = [
  {
    account: { id: 'acct-1', customer_id: 'cust-1', points: 150, lifetime_points: 500, tier_id: 'tier-bronze', updated_at: '2026-07-01', created_at: '2026-01-01' },
    tier: TIERS[0],
    recent_transactions: [
      { id: 'txn-1', account_id: 'acct-1', sale_id: null, points: 100, txn_type: 'earn', description: 'Purchase earn', created_at: 'not-a-date' },
      { id: 'txn-2', account_id: 'acct-1', sale_id: null, points: -30, txn_type: 'redeem', description: 'Redeemed', created_at: '2026-06-20' },
    ],
    next_tier: null,
    points_to_next_tier: 0,
  },
  {
    account: { id: 'acct-2', customer_id: 'cust-unknown', points: 5, lifetime_points: 5, tier_id: null, updated_at: '2026-07-01', created_at: '2026-07-01' },
    tier: null,
    recent_transactions: [],
    next_tier: null,
    points_to_next_tier: 0,
  },
];

function mount() {
  return renderWithFluentSync(<LoyaltyManagementScreen />, loyaltyFtl, sharedFtl);
}

beforeEach(() => {
  loyaltyApiMocks.listAccounts.mockReset();
  loyaltyApiMocks.listTiers.mockReset();
  loyaltyApiMocks.updateTier.mockReset();
  loyaltyApiMocks.listCustomers.mockReset();
  wsState.sessionToken = 'tok-1';
  loyaltyApiMocks.listAccounts.mockResolvedValue(ACCOUNTS);
  loyaltyApiMocks.listTiers.mockResolvedValue(TIERS);
  loyaltyApiMocks.listCustomers.mockResolvedValue([{ id: 'cust-1', name: 'Alice' }]);
});

describe('LoyaltyManagementScreen — guards and keyboard', () => {
  it('loads nothing and says so when there is no session token', async () => {
    wsState.sessionToken = null;
    mount();
    await waitFor(() => expect(screen.getByText('No loyalty accounts yet')).toBeTruthy());
    expect(loyaltyApiMocks.listAccounts).not.toHaveBeenCalled();
    expect(loyaltyApiMocks.listTiers).not.toHaveBeenCalled();
    expect(loyaltyApiMocks.listCustomers).not.toHaveBeenCalled();
  });

  it('prints an unparsable stamp verbatim and a negative delta without a plus sign', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Alice')).toBeTruthy());
    fireEvent.click(document.querySelector('tr.loyalty-table-row')!);
    expect(screen.getByText('not-a-date')).toBeTruthy();
    expect(screen.getByText('+100')).toBeTruthy();
    expect(screen.getByText('-30')).toBeTruthy();
  });

  it('falls back to the customer id when the account names an unknown customer', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Alice')).toBeTruthy());
    expect(screen.getByText('cust-unknown')).toBeTruthy();
  });

  it('toggles the row from the keyboard, and ignores other keys', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Alice')).toBeTruthy());
    const row = document.querySelector('tr.loyalty-table-row')! as HTMLElement;

    fireEvent.keyDown(row, { key: 'x' });
    expect(row.getAttribute('aria-expanded')).toBe('false');

    fireEvent.keyDown(row, { key: 'Enter' });
    expect(row.getAttribute('aria-expanded')).toBe('true');
    expect(row.getAttribute('aria-label')).toBe('Collapse Alice');

    fireEvent.keyDown(row, { key: ' ' });
    expect(row.getAttribute('aria-expanded')).toBe('false');
    expect(row.getAttribute('aria-label')).toBe('Expand Alice');
  });

  it('returns to the Accounts tab through the tab button', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Alice')).toBeTruthy());
    fireEvent.click(screen.getByText('Tiers'));
    await waitFor(() => expect(document.querySelector('.loyalty-tier-name')?.textContent).toBe('Bronze'));
    fireEvent.click(screen.getByText('Accounts'));
    await waitFor(() => expect(screen.getByText('Alice')).toBeTruthy());
  });

  it('reports a refused tier save and lets the operator retry', async () => {
    loyaltyApiMocks.updateTier.mockRejectedValueOnce(new Error('db is locked'));
    loyaltyApiMocks.updateTier.mockResolvedValueOnce({ ...TIERS[0], points_per_unit: 12, colour: '#112233' });
    mount();
    await waitFor(() => expect(screen.getByText('Alice')).toBeTruthy());
    fireEvent.click(screen.getByText('Tiers'));
    await waitFor(() => expect(document.querySelector('.loyalty-tier-name')?.textContent).toBe('Bronze'));
    fireEvent.click(screen.getByText('Edit'));

    fireEvent.change(screen.getByLabelText('Points per unit'), { target: { value: '12' } });
    fireEvent.change(screen.getByLabelText('Tier colour'), { target: { value: '#112233' } });
    fireEvent.click(screen.getByText('Save'));

    await waitFor(() => expect(screen.getByText('Failed to save tier')).toBeTruthy());
    expect(screen.queryByText(/db is locked/)).toBeNull();

    fireEvent.click(screen.getByText('Save'));
    await waitFor(() => expect(loyaltyApiMocks.updateTier).toHaveBeenCalledTimes(2));
    expect(loyaltyApiMocks.updateTier.mock.calls[0]![1]).toMatchObject({ points_per_unit: 12, colour: '#112233' });
  });

  it('writes once for a Save replay that lands while the first save is in flight', async () => {
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { release = resolve; });
    loyaltyApiMocks.updateTier.mockImplementationOnce(() => held);
    mount();
    await waitFor(() => expect(screen.getByText('Alice')).toBeTruthy());
    fireEvent.click(screen.getByText('Tiers'));
    await waitFor(() => expect(document.querySelector('.loyalty-tier-name')?.textContent).toBe('Bronze'));
    fireEvent.click(screen.getByText('Edit'));

    const save = screen.getByText('Save');
    act(() => {
      fireEvent.click(save);
      fireEvent.click(save);
    });
    release({ ...TIERS[0] });
    await waitFor(() => expect(loyaltyApiMocks.updateTier).toHaveBeenCalledTimes(1));
  });

  it('refuses to write a tier once the session has lapsed', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Alice')).toBeTruthy());
    fireEvent.click(screen.getByText('Tiers'));
    await waitFor(() => expect(document.querySelector('.loyalty-tier-name')?.textContent).toBe('Bronze'));
    fireEvent.click(screen.getByText('Edit'));

    wsState.sessionToken = null;
    // Re-render through a fresh mount so the handler sees the lapsed token.
    fireEvent.click(screen.getByText('Cancel'));
    fireEvent.click(screen.getByText('Accounts'));
    fireEvent.click(screen.getByText('Tiers'));
    await waitFor(() => expect(screen.getByText('Edit')).toBeTruthy());
    fireEvent.click(screen.getByText('Edit'));
    fireEvent.click(screen.getByText('Save'));
    expect(loyaltyApiMocks.updateTier).not.toHaveBeenCalled();
  });

// ── Coverage ceiling, measured (96.15% branches, 100% statements) ─────
// LoyaltyManagementScreen.tsx:47  [...l10n.bundles][0]?.locales[0] ?? 'en-US'
//   The fallback needs a LocalizationProvider with NO bundle, and the same
//   component calls l10n.getString and renders Localized elements on every
//   branch above it, so a bundle-less tree throws before reaching render.
// LoyaltyManagementScreen.tsx:155-156  tiers.find(...)?.sort_order ?? 0 and
//   created_at ?? ''
//   The edit is opened FROM the tiers array and the save fires before any
//   reload can replace it, so find() always matches; simulating a vanished
//   tier would need a second writer to mutate `tiers` mid-edit.
});