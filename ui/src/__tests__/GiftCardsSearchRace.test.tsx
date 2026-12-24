import type { ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import giftCardsFtl from '@/locales/gift-cards.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

vi.mock('@/api/giftCards', () => ({
  listGiftCards: vi.fn(),
  freezeGiftCard: vi.fn(),
  unfreezeGiftCard: vi.fn(),
  topUpGiftCard: vi.fn(),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-test', activeWorkspace: null, logout: vi.fn() }),
  WorkspaceProvider: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

vi.mock('@/features/gift-cards/IssueGiftCardModal', () => ({ default: () => null }));

import GiftCardsScreen from '@/features/gift-cards/GiftCardsScreen';
import { listGiftCards } from '@/api/giftCards';

const mockListGiftCards = listGiftCards as ReturnType<typeof vi.fn>;

function cardFixture(number: string, balanceMinor: number) {
  return {
    card: {
      id: number,
      card_number: number,
      pin: '0000',
      initial_balance_minor: balanceMinor,
      current_balance_minor: balanceMinor,
      currency: 'IDR',
      status: 'active',
      issued_to: '',
      issue_date: '2026-01-01',
      expiry_date: null,
      created_by: null,
      updated_at: '2026-01-01T00:00:00Z',
    },
    transactions: [],
  };
}

const searchField = () => document.getElementById('gift-cards-search') as HTMLInputElement;

/** The Nth in-flight read, or a failure that names the harness bug rather than the
 *  screen's — `noUncheckedIndexedAccess` makes a bare index possibly undefined. */
function pendingRead<T>(pending: T[], index: number): T {
  const entry = pending[index];
  if (!entry) throw new Error(`no read #${index} was started (only ${pending.length} in flight)`);
  return entry;
}

// A search field that fires one list read per keystroke keeps several reads in
// flight at once. Nothing in GiftCardsScreen ordered their answers, so the list
// showed whichever HTTP response happened to land last — for a screen whose rows
// are stored value the store owes a customer, that is a balance from a query the
// operator has already moved on from.
describe('GiftCardsScreen — a slow read cannot answer a newer search', () => {
  it('keeps the newest answer when an earlier query lands late', async () => {
    const pending: Array<(value: unknown) => void> = [];
    mockListGiftCards.mockImplementation(() => new Promise((resolve) => { pending.push(resolve); }));

    renderWithFluentSync(<ToastProvider><GiftCardsScreen /></ToastProvider>, giftCardsFtl, sharedFtl);
    await waitFor(() => { expect(pending.length).toBe(1); }, { interval: 5, timeout: 1000 });

    fireEvent.change(searchField(), { target: { value: 'GC-2' } });
    await waitFor(() => { expect(pending.length).toBe(2); }, { interval: 5, timeout: 1000 });

    // The newest query answers first, as it would on a fast connection.
    pendingRead(pending, 1)([cardFixture('GC-2', 5000)]);
    await waitFor(() => { expect(screen.getByText('GC-2')).toBeInTheDocument(); }, { interval: 5, timeout: 1000 });

    // Then the abandoned first query answers with a different card.
    pendingRead(pending, 0)([cardFixture('GC-1', 1000)]);

    await waitFor(() => { expect(screen.queryByText('GC-1')).toBeNull(); }, { interval: 5, timeout: 800 });
    expect(screen.getByText('GC-2')).toBeInTheDocument();
  });

  it('does not report an abandoned query failure over a newer good answer', async () => {
    const pending: Array<{ resolve: (value: unknown) => void; reject: (error: unknown) => void }> = [];
    mockListGiftCards.mockImplementation(() => new Promise((resolve, reject) => { pending.push({ resolve, reject }); }));

    renderWithFluentSync(<ToastProvider><GiftCardsScreen /></ToastProvider>, giftCardsFtl, sharedFtl);
    await waitFor(() => { expect(pending.length).toBe(1); }, { interval: 5, timeout: 1000 });

    fireEvent.change(searchField(), { target: { value: 'GC-2' } });
    await waitFor(() => { expect(pending.length).toBe(2); }, { interval: 5, timeout: 1000 });

    pendingRead(pending, 1).resolve([cardFixture('GC-2', 5000)]);
    await waitFor(() => { expect(screen.getByText('GC-2')).toBeInTheDocument(); }, { interval: 5, timeout: 1000 });

    pendingRead(pending, 0).reject(new Error('network died'));
    await new Promise((resolve) => setTimeout(resolve, 80));

    expect(screen.queryByText('GC-2')).toBeInTheDocument();
    expect(document.querySelector('.gift-cards-load-error')).toBeNull();
  });
});
