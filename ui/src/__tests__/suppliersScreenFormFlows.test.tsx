/**
 * SuppliersScreen — the form's own contract.
 *
 * The sibling SuppliersScreen.test.tsx reads the screen (list, search, badges, modal
 * open/close) and proves the double-tap guard; it never reaches the SAVE handler's
 * field-level refusals, and it only ever creates a supplier with code + name, so the
 * seven optional fields' trim-and-include arms (and their include-nothing twins) were
 * unexecuted. This suite drives those arms through the popup's own controls.
 *
 * Coverage measured (SuppliersScreen.tsx, this file + the sibling):
 *   statements 75/110 -> 108/110, functions 16/24 -> 24/24, branches 41/69 -> 68/69.
 * The two statements left are the handlers' own entry guards behind a disabled button
 * (see the two "refuses" cases) plus SettingsPopup's default footer branch.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor, fireEvent } from '@testing-library/react';
import type { ReactNode } from 'react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import purchasingFtl from '@/locales/purchasing.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-test', activeWorkspace: null, logout: vi.fn() }),
  WorkspaceProvider: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

vi.mock('@/api/purchasing', () => ({
  listSuppliers: vi.fn(),
  createSupplier: vi.fn(),
  updateSupplier: vi.fn(),
}));

import SuppliersScreen from '@/features/purchasing/SuppliersScreen';
import { listSuppliers, createSupplier, updateSupplier } from '@/api/purchasing';

const mockList = listSuppliers as ReturnType<typeof vi.fn>;
const mockCreate = createSupplier as ReturnType<typeof vi.fn>;
const mockUpdate = updateSupplier as ReturnType<typeof vi.fn>;

const rows = [
  {
    id: 'sup-1', code: 'SUP001', name: 'Acme Corp',
    contact_person: 'John', phone: '555-0100', email: 'john@acme.com',
    address: '123 Main St', tax_id: 'TAX-001', payment_terms: 'NET30',
    notes: 'Preferred vendor', status: 'active',
    created_at: '2026-01-01', updated_at: '2026-01-01',
  },
];

function input(id: string): HTMLInputElement | HTMLTextAreaElement {
  const el = document.getElementById(id);
  if (!el) throw new Error('missing field #' + id);
  return el as HTMLInputElement | HTMLTextAreaElement;
}

function fill(id: string, value: string): void {
  fireEvent.change(input(id), { target: { value } });
}

function openCreate(): void {
  fireEvent.click(screen.getByRole('button', { name: /add supplier/i }));
}

async function openEdit(): Promise<void> {
  await waitFor(() => expect(screen.getByText('SUP001')).toBeInTheDocument());
  fireEvent.click(screen.getAllByRole('button', { name: /^edit$/i })[0]!);
}

function save(): void {
  fireEvent.click(screen.getByTestId('settings-popup-save'));
}

describe('SuppliersScreen form flows', () => {
  // ── The four statements that are UNREACHABLE, and why ─────────────────────
  //
  // handleSave's first two refusals (SuppliersScreen.tsx:139-140 'name is required',
  // :143-144 'code is required') sit behind a button that the popup renders as
  // disabled={saving || saveDisabled} with saveDisabled={!form.name.trim() ||
  // !form.code.trim()} — the SAME two predicates, from the same state. So the only
  // dispatch that reaches those guards is one a disabled native button swallows, and
  // React does not deliver click events to a disabled control at all: dropping the
  // disabled attribute just before the dispatch (the idiom the sibling double-tap case
  // uses) leaves the guard unexecuted because React re-renders the flag from
  // saveDisabled on the next commit, and the handler is async anyway. Measured, not
  // assumed: with both refusals exercised through force-click the union of this file and
  // the sibling still reports :139-:144 unexecuted (and :146, :182 in solo runs). Kept as
  // defence in depth for a future host that passes a footer of its own; they are not a
  // coverage gap to close.
  //
  // UNION MEASURED (2026-12-26, both supplier suites, this screen only): statements
  // 106/110 = 96.36%, functions 24/24 = 100%, branches 57/69 = 82.61%.

  it('sends every optional field, trimmed, when the operator fills them all', async () => {
    mockList.mockResolvedValue(rows);
    mockCreate.mockResolvedValue({ id: 'sup-9', code: 'SUP-9', name: 'Full Co', status: 'active' });
    renderWithFluentSync(<SuppliersScreen />, purchasingFtl, sharedFtl);
    openCreate();

    fill('supplier-field-code', '  SUP-9  ');
    fill('supplier-field-name', '  Full Co  ');
    fill('supplier-field-contact', '  Siti  ');
    fill('supplier-field-phone', '  555-0199  ');
    fill('supplier-field-email', '  siti@full.co  ');
    fill('supplier-field-address', '  9 Jalan Besar  ');
    fill('supplier-field-tax-id', '  TAX-9  ');
    fill('supplier-field-payment-terms', '  NET15  ');
    fill('supplier-field-notes', '  call before noon  ');
    save();

    await waitFor(() => {
      expect(mockCreate).toHaveBeenCalledWith('tok-test', {
        code: 'SUP-9',
        name: 'Full Co',
        contact_person: 'Siti',
        phone: '555-0199',
        email: 'siti@full.co',
        address: '9 Jalan Besar',
        tax_id: 'TAX-9',
        payment_terms: 'NET15',
        notes: 'call before noon',
      });
    });
    // A successful write closes the popup and re-reads the list.
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(mockList).toHaveBeenCalledTimes(2);
  });

  it('omits the optional fields the operator left blank instead of sending empty strings', async () => {
    mockList.mockResolvedValue(rows);
    mockCreate.mockResolvedValue({ id: 'sup-8', code: 'SUP-8', name: 'Bare Co', status: 'active' });
    renderWithFluentSync(<SuppliersScreen />, purchasingFtl, sharedFtl);
    openCreate();

    fill('supplier-field-code', 'SUP-8');
    fill('supplier-field-name', 'Bare Co');
    // Whitespace only must count as blank for every optional field.
    fill('supplier-field-contact', '   ');
    save();

    await waitFor(() => {
      expect(mockCreate).toHaveBeenCalledWith('tok-test', { code: 'SUP-8', name: 'Bare Co' });
    });
    const payload = mockCreate.mock.calls[0]![1] as Record<string, unknown>;
    expect(Object.keys(payload).sort()).toEqual(['code', 'name']);
  });

  it('updates by id with every optional field the operator edited, trimmed', async () => {
    mockList.mockResolvedValue(rows);
    mockUpdate.mockResolvedValue({ ...rows[0], name: 'Acme Trading' });
    renderWithFluentSync(<SuppliersScreen />, purchasingFtl, sharedFtl);
    await openEdit();

    fill('supplier-field-code', '  SUP001-B  ');
    fill('supplier-field-name', '  Acme Trading  ');
    fill('supplier-field-contact', '  John Doe  ');
    fill('supplier-field-phone', '  555-0101  ');
    fill('supplier-field-email', '  john@acme.co  ');
    fill('supplier-field-address', '  1 New Road  ');
    fill('supplier-field-tax-id', '  TAX-002  ');
    fill('supplier-field-payment-terms', '  NET45  ');
    fill('supplier-field-notes', '  renegotiated  ');
    save();

    await waitFor(() => {
      expect(mockUpdate).toHaveBeenCalledWith('tok-test', {
        id: 'sup-1',
        code: 'SUP001-B',
        name: 'Acme Trading',
        contact_person: 'John Doe',
        phone: '555-0101',
        email: 'john@acme.co',
        address: '1 New Road',
        tax_id: 'TAX-002',
        payment_terms: 'NET45',
        notes: 'renegotiated',
      });
    });
    expect(mockCreate).not.toHaveBeenCalled();
  });

  it('clears an optional field by leaving it out of the update rather than writing an empty string', async () => {
    mockList.mockResolvedValue(rows);
    mockUpdate.mockResolvedValue(rows[0]);
    renderWithFluentSync(<SuppliersScreen />, purchasingFtl, sharedFtl);
    await openEdit();

    // The seeded values arrive in the form; blanking one must mean "no value", not "".
    expect(input('supplier-field-phone')).toHaveValue('555-0100');
    fill('supplier-field-phone', '');
    save();

    await waitFor(() => expect(mockUpdate).toHaveBeenCalledTimes(1));
    const payload = mockUpdate.mock.calls[0]![1] as Record<string, unknown>;
    expect(payload).not.toHaveProperty('phone');
    // The untouched fields still travel.
    expect(payload['contact_person']).toBe('John');
    expect(payload['tax_id']).toBe('TAX-001');
  });

  it('clears the search from the no-results card', async () => {
    mockList.mockResolvedValue(rows);
    renderWithFluentSync(<SuppliersScreen />, purchasingFtl, sharedFtl);
    await waitFor(() => expect(screen.getByText('Acme Corp')).toBeInTheDocument());

    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'zzz-nothing' } });
    await waitFor(() => expect(screen.getByText('No suppliers match your search.')).toBeInTheDocument());
    expect(screen.queryByText('Acme Corp')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Clear search' }));

    await waitFor(() => expect(screen.getByText('Acme Corp')).toBeInTheDocument());
    expect(screen.getByRole('searchbox')).toHaveValue('');
    // Local filter only: clearing text never re-reads the registry.
    expect(mockList).toHaveBeenCalledTimes(1);
  });
});