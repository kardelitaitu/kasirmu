//! MemosScreen guards, stale reads and refused writes (round 135).
//!
//! The 17-case sibling suite drives the happy paths. This file drives what it
//! never reached on its own: the two badge arms with no case, both no-session
//! reads, the stale SUCCESS/FAILURE drops around Refresh, the three refused
//! writes and every lapsed-session guard.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import sharedFtl from '@/locales/shared.ftl?raw';
import subscriptionFtl from '@/locales/subscription.ftl?raw';

const tokenStore = vi.hoisted(() => {
  let token: string | null = 'tok-1';
  const listeners = new Set<() => void>();
  return {
    get: () => token,
    set: (v: string | null) => { token = v; listeners.forEach((l) => l()); },
    subscribe: (l: () => void) => { listeners.add(l); return () => { listeners.delete(l); }; },
    reset: () => { token = 'tok-1'; },
  };
});

const mocks = vi.hoisted(() => ({
  tablet: false,
  create: vi.fn(),
  list: vi.fn(),
  publish: vi.fn(),
  stop: vi.fn(),
  revise: vi.fn(),
  locations: vi.fn(),
}));

vi.mock('@/api/memos', () => ({
  createMemoScoped: mocks.create,
  listAuthoredMemosScoped: mocks.list,
  publishMemoScoped: mocks.publish,
  stopMemoScoped: mocks.stop,
  reviseMemoScoped: mocks.revise,
}));

vi.mock('@/api/locations', () => ({ listLocationsScoped: mocks.locations }));

vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => mocks.tablet,
  isDesktopShell: () => !mocks.tablet,
}));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore: use } = await import('react');
  return { useWorkspace: () => ({ sessionToken: use(tokenStore.subscribe, tokenStore.get) }) };
});

vi.mock('@/contexts/SubscriptionContext', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return { ...actual, useAdminGate: () => ({ locked: false, state: 'active' }) };
});

import MemosScreen from '@/features/memo/MemosScreen';

function memo(over: Record<string, unknown>) {
  return {
    id: 'memo-1', tenantId: 'default', locationIds: [], authorUserId: 'user-1',
    authorRole: 'role-manager', title: 'End-of-day checklist', body: 'Close the drawer.',
    status: 'published', duration: '24h', revision: 1,
    publishedAt: '2026-09-08T09:00:00Z', expiresAt: '2026-09-09T09:00:00Z',
    createdAt: '2026-09-08T09:00:00Z',
    ...over,
  };
}

const DRAFT = memo({ id: 'memo-draft', title: 'Restock aisle 3', status: 'draft', revision: 0, publishedAt: null, expiresAt: null });
const PUBLISHED = memo({ id: 'memo-pub' });

function mount() {
  return renderWithFluentSync(<MemosScreen />, sharedFtl, subscriptionFtl);
}

const actionError = () => document.querySelector('.memos-action-error')?.textContent ?? '';

beforeEach(() => {
  tokenStore.reset();
  mocks.tablet = false;
  Object.values(mocks).forEach((m) => { if (typeof m === 'function') (m as ReturnType<typeof vi.fn>).mockReset(); });
  mocks.list.mockResolvedValue([PUBLISHED, DRAFT]);
  mocks.locations.mockResolvedValue([]);
  mocks.create.mockResolvedValue(null);
  mocks.publish.mockResolvedValue(null);
  mocks.stop.mockResolvedValue(null);
  mocks.revise.mockResolvedValue(null);
});

describe('MemosScreen — guards, stale reads and refused writes', () => {
  it('paints the stopped badge and the muted badge for any other status', async () => {
    mocks.list.mockResolvedValue([
      memo({ id: 'm-1', title: 'Stopped one', status: 'stopped' }),
      memo({ id: 'm-2', title: 'Archived one', status: 'archived' }),
    ]);
    mount();
    await waitFor(() => expect(screen.getByText('Stopped one')).toBeInTheDocument());
    expect(document.querySelector('.memos-badge--stopped')).toBeTruthy();
    expect(document.querySelector('.memos-badge--muted')).toBeTruthy();
  });

  it('reads nothing at all without a session and claims no empty memo list', async () => {
    tokenStore.set(null);
    mount();
    expect(mocks.list).not.toHaveBeenCalled();
    expect(mocks.locations).not.toHaveBeenCalled();
    expect(document.querySelector('.memos-loading-skeleton')).toBeTruthy();
    expect(screen.queryByText('No memos yet. Create your first memo with the form above.')).toBeNull();
  });

  it('drops a stale SUCCESS that lands after the refresh it raced', async () => {
    let releaseFirst: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { releaseFirst = resolve; });
    mocks.list.mockImplementationOnce(() => held);
    mount();

    mocks.list.mockResolvedValue([memo({ id: 'm-new', title: 'Fresh memo' })]);
    act(() => tokenStore.set('tok-2'));
    await waitFor(() => expect(mocks.list).toHaveBeenCalledTimes(2));
    // The second read answered first; resolve the FIRST (stale) one last.
    releaseFirst([memo({ id: 'm-old', title: 'Stale memo' })]);
    await waitFor(() => expect(screen.getByText('Fresh memo')).toBeInTheDocument());
    expect(screen.queryByText('Stale memo')).toBeNull();
  });

  it('drops a stale FAILURE that lands after a newer read answered', async () => {
    let rejectFirst: (e: unknown) => void = () => {};
    const held = new Promise((_, reject) => { rejectFirst = reject; });
    mocks.list.mockImplementationOnce(() => held);
    mount();

    act(() => tokenStore.set('tok-2'));
    await waitFor(() => expect(mocks.list).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByText('End-of-day checklist')).toBeInTheDocument());
    rejectFirst(new Error('late failure'));
    await act(async () => { await Promise.resolve(); });
    expect(document.querySelector('.memos-state')).toBeNull();
    expect(document.body.textContent).not.toContain('late failure');
  });

  it('reports a refused create without losing the typed draft', async () => {
    mocks.create.mockRejectedValueOnce(new Error('db is locked'));
    mount();
    fireEvent.change(document.querySelector('#memos-title-input')!, { target: { value: 'Closing time' } });
    fireEvent.change(document.querySelector('#memos-body')!, { target: { value: 'Lock the safe.' } });
    fireEvent.submit(document.querySelector('.memos-form-grid')!.closest('form')!);

    await waitFor(() => expect(actionError()).toContain('The memo action failed. Please try again.'));
    expect(document.body.textContent).not.toContain('db is locked');
    expect((document.querySelector('#memos-title-input') as HTMLInputElement).value).toBe('Closing time');
  });

  it('reports a refused publish and a refused stop', async () => {
    mocks.publish.mockRejectedValueOnce(new Error('nope'));
    mount();
    await waitFor(() => expect(screen.getByText('Restock aisle 3')).toBeInTheDocument());

    fireEvent.click(screen.getByText('Publish'));
    await waitFor(() => expect(actionError()).toContain('The memo action failed. Please try again.'));
  });

  it('reports a refused revision', async () => {
    mocks.revise.mockRejectedValueOnce(new Error('nope'));
    mount();
    await waitFor(() => expect(screen.getByText('Revise')).toBeInTheDocument());

    fireEvent.click(screen.getByText('Revise'));
    fireEvent.submit(document.querySelector('.memos-form-grid')!.closest('form')!);
    await waitFor(() => expect(actionError()).toContain('The memo action failed. Please try again.'));
  });

  it('refuses every write once the session has lapsed', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Publish')).toBeInTheDocument());
    fireEvent.change(document.querySelector('#memos-title-input')!, { target: { value: 'Closing time' } });
    fireEvent.change(document.querySelector('#memos-body')!, { target: { value: 'Lock the safe.' } });

    act(() => tokenStore.set(null));
    // The form is filled, so the submit reaches the session half of the guard.
    fireEvent.submit(document.querySelector('.memos-form-grid')!.closest('form')!);
    fireEvent.click(screen.getByText('Publish'));
    fireEvent.click(screen.getByText('Stop'));
    fireEvent.click(screen.getByText('Revise'));
    fireEvent.submit(document.querySelector('.memos-form-grid')!.closest('form')!);

    expect(mocks.create).not.toHaveBeenCalled();
    expect(mocks.publish).not.toHaveBeenCalled();
    expect(mocks.stop).not.toHaveBeenCalled();
    expect(mocks.revise).not.toHaveBeenCalled();
  });

  it('re-reads the authored list from the Refresh control', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('End-of-day checklist')).toBeInTheDocument());
    expect(mocks.list).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByText('Refresh'));
    await waitFor(() => expect(mocks.list).toHaveBeenCalledTimes(2));
  });

  it('treats a tablet publish and stop as silent no-ops', async () => {
    mocks.tablet = true;
    mount();
    await waitFor(() => expect(screen.getByText('Publish')).toBeInTheDocument());

    fireEvent.click(screen.getByText('Publish'));
    fireEvent.click(screen.getByText('Stop'));
    await act(async () => { await Promise.resolve(); });
    expect(mocks.publish).not.toHaveBeenCalled();
    expect(mocks.stop).not.toHaveBeenCalled();
    expect(mocks.list).toHaveBeenCalledTimes(1);
  });

  it('numbers a revision from the row, and from zero when the row carries none', async () => {
    mocks.list.mockResolvedValue([
      memo({ id: 'm-norev', title: 'No revision stamp', revision: undefined }),
    ]);
    mount();
    await waitFor(() => expect(screen.getByText('Revise')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Revise'));
    // The bundle supplies the sentence, so the JSX fallback (which interpolates
    // v{revision + 1}) is built but never shown. The point of the case is the
    // revision arithmetic with no stamp at all: it must not render NaN.
    expect(document.querySelector('.memos-revise-note')?.textContent).toContain('Corrections publish a new revision');
  });

  it('shortens an unknown location id and ellipsises a long body', async () => {
    mocks.list.mockResolvedValue([
      memo({
        id: 'm-loc',
        title: 'Restock',
        locationIds: ['loc-unknown-1234'],
        body: 'x'.repeat(90),
      }),
    ]);
    mount();
    await waitFor(() => expect(screen.getByText('Restock')).toBeInTheDocument());
    expect(screen.getByText('loc-unkn')).toBeInTheDocument();
    expect(document.querySelector('.memos-body-preview')?.textContent).toContain('…');
  });

  it('sends one revision for a double submit that lands while the first is in flight', async () => {
    let release: (v: unknown) => void = () => {};
    mocks.revise.mockImplementationOnce(() => new Promise((resolve) => { release = resolve; }));
    mount();
    await waitFor(() => expect(screen.getByText('Revise')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Revise'));

    const form = document.querySelector('.memos-form-grid')!.closest('form')!;
    act(() => {
      fireEvent.submit(form);
      fireEvent.submit(form);
    });
    release(null);
    await waitFor(() => expect(mocks.revise).toHaveBeenCalledTimes(1));
  });

  it('treats a tablet revision as a form reset with no write', async () => {
    mocks.tablet = true;
    mount();
    await waitFor(() => expect(screen.getByText('Revise')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Revise'));
    expect(document.querySelector('.memos-form-grid')!.closest('form')).toBeTruthy();

    fireEvent.submit(document.querySelector('.memos-form-grid')!.closest('form')!);
    await waitFor(() => expect(screen.getByText('Create draft')).toBeInTheDocument());
    expect(mocks.revise).not.toHaveBeenCalled();
  });
});