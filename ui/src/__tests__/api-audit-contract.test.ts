/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...args),
}));

import {
  listAuditLogScoped,
  markAuditReviewedScoped,
  exportAuditLogScoped,
  listSecurityEventsScoped,
  exportSecurityEventsScoped,
  getAuditReviewStatusScoped,
} from '@/api/audit';

// tauri-specta rc.29 generated commands forward an optional InvokeOptions
// argument, so loggedInvoke now receives a trailing undefined options arg.
// Assert the exact call tuple strictly: toHaveBeenCalledWith would treat a
// trailing undefined as redundant, while toStrictEqual pins the arity.
const expectSingleInvoke = (expected: unknown[]) => {
  expect(mockInvoke.mock.calls).toStrictEqual([expected]);
};

describe('audit.ts API contract', () => {
  const TOKEN = 'tok_audit';

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('listAuditLogScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ entries: [], total: 0 });
    await listAuditLogScoped(TOKEN, { limit: 50 });
    expectSingleInvoke(['list_audit_log_scoped', {
      sessionToken: TOKEN,
      args: { limit: 50 },
    }, undefined]);
  });

  it('markAuditReviewedScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ reviewedAt: '2026-01-01' });
    await markAuditReviewedScoped(TOKEN, {
      reviewedThroughCreatedAt: '2026-01-01T00:00:00Z',
      reviewedThroughId: 'entry-1',
    });
    expectSingleInvoke(['mark_audit_reviewed_scoped', {
      sessionToken: TOKEN,
      args: {
        reviewedThroughCreatedAt: '2026-01-01T00:00:00Z',
        reviewedThroughId: 'entry-1',
      },
    }, undefined]);
  });

  it('exportAuditLogScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ csv: 'col1,col2', row_count: 10 });
    const result = await exportAuditLogScoped(TOKEN, { outcome: 'success' });
    expectSingleInvoke(['export_audit_log_scoped', {
      sessionToken: TOKEN,
      args: { outcome: 'success' },
    }, undefined]);
    expect(result.row_count).toBe(10);
  });

  it('getAuditReviewStatusScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ total: 100, reviewed: 50 });
    await getAuditReviewStatusScoped(TOKEN);
    expectSingleInvoke(['get_audit_review_status_scoped', {
      sessionToken: TOKEN,
    }, undefined]);
  });

  it('listSecurityEventsScoped forwards the paging and filter args', async () => {
    mockInvoke.mockResolvedValue({ events: [], nextCursor: null });
    const args = { limit: 25, outcome: 'failure', query: 'pin' } as Parameters<typeof listSecurityEventsScoped>[1];
    await listSecurityEventsScoped(TOKEN, args);
    expectSingleInvoke(['list_security_events_scoped', { sessionToken: TOKEN, args }, undefined]);
  });

  it('exportSecurityEventsScoped forwards the export bounds', async () => {
    mockInvoke.mockResolvedValue({ path: '/tmp/security.csv', rowCount: 2 });
    const args = { from: '2026-01-01', to: '2026-02-01' } as Parameters<typeof exportSecurityEventsScoped>[1];
    await exportSecurityEventsScoped(TOKEN, args);
    expectSingleInvoke(['export_security_events_scoped', { sessionToken: TOKEN, args }, undefined]);
  });
});
