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
// ── Contract tests for fiscal.ts (regional slice 5) ─────────────────────────────────────
//
// The statutory number series and fiscal scheme doors are reached only from
// the settings cards; a renamed command or a dropped legal-entity id shows up
// there as an empty configuration surface, which reads like "nothing configured".

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  getDocumentNumberSequenceScoped,
  upsertDocumentNumberSequenceScoped,
  listDocumentNumberSequencesScoped,
  listDocumentNumberSequencesForEntityScoped,
  listFiscalSchemesScoped,
} from '@/api/fiscal';

describe('fiscal.ts contract', () => {
  beforeEach(() => vi.clearAllMocks());

  const series = {
    legalEntityId: 'le-1',
    documentKind: 'invoice',
    prefix: 'INV',
    currentValue: 7,
    resetPolicy: 'yearly',
    isActive: true,
  };

  it('getDocumentNumberSequenceScoped forwards the entity and document kind', async () => {
    mockInvoke.mockResolvedValue(series);
    await expect(getDocumentNumberSequenceScoped('tok', 'le-1', 'invoice')).resolves.toEqual(series);
    expect(mockInvoke).toHaveBeenCalledWith('get_document_number_sequence_scoped', {
      sessionToken: 'tok',
      legalEntityId: 'le-1',
      documentKind: 'invoice',
    });
  });

  it('getDocumentNumberSequenceScoped passes a null answer through', async () => {
    // null is the honest "not configured" answer the settings card branches on —
    // turning it into a throw would read as a backend outage.
    mockInvoke.mockResolvedValue(null);
    await expect(getDocumentNumberSequenceScoped('tok', 'le-1', 'receipt')).resolves.toBeNull();
  });

  it('upsertDocumentNumberSequenceScoped sends args and normalises null to void', async () => {
    const args = {
      legalEntityId: 'le-1',
      documentKind: 'invoice',
      prefix: 'INV',
      resetPolicy: 'yearly',
    } as unknown as Parameters<typeof upsertDocumentNumberSequenceScoped>[1];
    mockInvoke.mockResolvedValue(null);
    await expect(upsertDocumentNumberSequenceScoped('tok', args)).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('upsert_document_number_sequence_scoped', {
      sessionToken: 'tok',
      args,
    });
  });

  it('listDocumentNumberSequencesScoped reads the tenant-wide series', async () => {
    mockInvoke.mockResolvedValue([series]);
    await expect(listDocumentNumberSequencesScoped('tok')).resolves.toEqual([series]);
    expect(mockInvoke).toHaveBeenCalledWith('list_document_number_sequences_scoped', {
      sessionToken: 'tok',
    });
  });

  it('listDocumentNumberSequencesForEntityScoped scopes to one legal entity', async () => {
    mockInvoke.mockResolvedValue([series]);
    await listDocumentNumberSequencesForEntityScoped('tok', 'le-1');
    expect(mockInvoke).toHaveBeenCalledWith('list_document_number_sequences_for_entity_scoped', {
      sessionToken: 'tok',
      legalEntityId: 'le-1',
    });
  });

  it('listFiscalSchemesScoped reads the tenant schemes', async () => {
    const scheme = { legalEntityId: 'le-1', schemeCode: 'ID-FAKTUR', isActive: true };
    mockInvoke.mockResolvedValue([scheme]);
    await expect(listFiscalSchemesScoped('tok')).resolves.toEqual([scheme]);
    expect(mockInvoke).toHaveBeenCalledWith('list_fiscal_schemes_scoped', {
      sessionToken: 'tok',
    });
  });
});
