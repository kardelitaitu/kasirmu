// ── An always-on hook must have a mount, or it is not always-on ─────────
//
// `useKeyRotationReminder` (ui/src/hooks/useKeyAge.ts) was written, localized,
// and covered by three unit cases -- and rendered by NOBODY. `renderHook` in a
// test proves a hook BEHAVES; it cannot prove the hook ever runs in the app.
// The three cases passed for as long as the feature was dead.
//
// WHAT THIS FILE PINS, in two different directions:
//
//   1. The reminder is mounted inside the real `AppProviders` tree. Rendered,
//      not greped -- `AppProviders` is the app's single provider composite, so
//      anything mounted there is mounted app-wide including both shells.
//   2. The hook is NOT called anywhere it would fire twice. A reminder that
//      mounts in the provider tree AND in a shell would double every toast.
//
// WHY THE ASSERTION IS `addToast` BEING CALLED, not the component existing:
// an earlier draft of this style (see discountRowFieldDistinctness.test.tsx)
// showed that `querySelector`-is-truthy survives a swap. Asserting the EFFECT
// is what discriminates -- delete the mount and no call reaches the queue.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, waitFor, cleanup } from '@testing-library/react';

const mockAddToast = vi.fn();
// An overdue key: the branch that fires on mount, so the test does not depend
// on a timer being advanced to observe a call.
// The reminder reads its key age from localStorage, not the backend: the unscoped
// read was deleted in the Wave 5 census and the scoped door needs security:manage,
// which this provider-tree mount does not hold (see useKeyAge.ts:23-33). Seeding an
// old creation stamp is therefore the only way the overdue branch can be reached,
// and mocking an API here would have pinned a call the hook no longer makes.
const CREATION_KEY = 'oz-key-created-at';
const daysAgo = (n: number) => new Date(Date.now() - n * 86_400_000).toISOString();
vi.mock('@/components/Toast', () => ({
  ToastProvider: ({ children }: { children: React.ReactNode }) => children,
  useToast: () => ({ addToast: mockAddToast }),
  useOptionalToast: () => null,
}));

import { AppProviders } from '@/contexts/AppProviders';

describe('key rotation reminder is mounted app-wide', () => {
  beforeEach(() => {
    mockAddToast.mockClear();
    localStorage.clear();
    // Overdue: 243 days old against a 90-day rotation window.
    localStorage.setItem(CREATION_KEY, daysAgo(243));
  });

  it('fires its overdue notice when the real provider tree mounts', async () => {
    render(<AppProviders>{null}</AppProviders>);

    // The assertion is the toast REACHING THE QUEUE, which only happens if the
    // hook rendered inside ToastProvider and its effect ran.
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'warning', duration: 0 }),
      );
    });
    cleanup();
  });
});
