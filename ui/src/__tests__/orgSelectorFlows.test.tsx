// ── OrgSelector: the pre-login organization picker's own arms ─────────
//
// WorkspaceHomeOrgSelector.test.tsx proves the selector is MOUNTED on the
// loaded home screen; it never opens it. So the outside-click dismissal, the
// choose() path that hands the routing hint to setPendingOrgId, the toggle and
// the "chosen org was filtered out" fallback had never run.

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import staffFtl from '@/locales/staff.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const { mockListOrgs, mockSetPendingOrgId, wsBox } = vi.hoisted(() => ({
  mockListOrgs: vi.fn(),
  mockSetPendingOrgId: vi.fn(),
  // Mutable so one case can mount WITHOUT a setter (the optional-call arm).
  wsBox: {} as { setPendingOrgId?: ((orgId: string) => void) | undefined },
}));

vi.mock('@/api/staff', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return { ...actual, listOrganizations: mockListOrgs };
});

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => wsBox,
}));

import OrgSelector from '@/components/OrgSelector';

const ORGS = [
  { id: 'tenant-a:legal-entity-1', name: 'Alpha Co', tenant_id: 'tenant-a' },
  { id: 'tenant-a:legal-entity-2', name: 'Bravo Co', tenant_id: 'tenant-a' },
];

async function mount() {
  const view = await renderWithProviders(<OrgSelector />, staffFtl, sharedFtl);
  return view;
}

beforeEach(() => {
  mockListOrgs.mockReset();
  mockSetPendingOrgId.mockReset();
  wsBox.setPendingOrgId = mockSetPendingOrgId;
});

describe('OrgSelector — visibility', () => {
  it('renders nothing while the read is in flight', async () => {
    mockListOrgs.mockReturnValue(new Promise(() => undefined));
    await mount();
    expect(screen.queryByText('Organization')).toBeNull();
  });

  it('renders nothing when the device has a single organization', async () => {
    mockListOrgs.mockResolvedValue([ORGS[0]]);
    await mount();
    await waitFor(() => expect(mockListOrgs).toHaveBeenCalledTimes(1));
    expect(screen.queryByText('Organization')).toBeNull();
  });

  it('hides the seeded default legal entity before deciding', async () => {
    // Two rows, one of them the seeded default: the real count is ONE, so the
    // selector must stay hidden. Without the filter this renders a picker with
    // a single meaningless choice.
    mockListOrgs.mockResolvedValue([
      { id: 'default:default-legal-entity', name: 'Default Legal Entity', tenant_id: 'default' },
      ORGS[0],
    ]);
    await mount();
    await waitFor(() => expect(mockListOrgs).toHaveBeenCalledTimes(1));
    expect(screen.queryByText('Organization')).toBeNull();
  });

  it('survives a failed read by rendering nothing', async () => {
    mockListOrgs.mockRejectedValue(new Error('offline'));
    await mount();
    await waitFor(() => expect(mockListOrgs).toHaveBeenCalledTimes(1));
    expect(screen.queryByText('Organization')).toBeNull();
  });

  it('shows the trigger with the default label once two organizations exist', async () => {
    mockListOrgs.mockResolvedValue(ORGS);
    await mount();
    const trigger = await screen.findByRole('button', { name: /Organization/ });
    expect(trigger).toHaveTextContent('Default organization');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
  });
});

describe('OrgSelector — the picker', () => {
  it('opens on the trigger and closes on a second press', async () => {
    mockListOrgs.mockResolvedValue(ORGS);
    await mount();
    const trigger = await screen.findByRole('button', { name: /Organization/ });

    fireEvent.click(trigger);
    expect(screen.getByRole('listbox')).toBeInTheDocument();
    expect(trigger).toHaveAttribute('aria-expanded', 'true');

    fireEvent.click(trigger);
    expect(screen.queryByRole('listbox')).toBeNull();
  });

  it('closes on an outside mousedown but not on a press inside', async () => {
    mockListOrgs.mockResolvedValue(ORGS);
    await mount();
    fireEvent.click(await screen.findByRole('button', { name: /Organization/ }));
    fireEvent.mouseDown(screen.getByRole('listbox'));
    expect(screen.getByRole('listbox')).toBeInTheDocument();

    fireEvent.mouseDown(document.body);
    await waitFor(() => expect(screen.queryByRole('listbox')).toBeNull());
  });

  it('hands the chosen organization to setPendingOrgId and shows its name', async () => {
    mockListOrgs.mockResolvedValue(ORGS);
    await mount();
    fireEvent.click(await screen.findByRole('button', { name: /Organization/ }));

    fireEvent.click(screen.getByRole('option', { name: 'Bravo Co' }));

    // The choice is a ROUTING HINT carried into the next create_session; the
    // backend re-derives authority, so nothing else is minted here.
    expect(mockSetPendingOrgId).toHaveBeenCalledWith('tenant-a:legal-entity-2');
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(screen.getByRole('button', { name: /Organization/ })).toHaveTextContent('Bravo Co');
  });

  it('marks the chosen option as selected when reopened', async () => {
    mockListOrgs.mockResolvedValue(ORGS);
    await mount();
    const trigger = await screen.findByRole('button', { name: /Organization/ });
    fireEvent.click(trigger);
    fireEvent.click(screen.getByRole('option', { name: 'Alpha Co' }));
    fireEvent.click(trigger);

    expect(screen.getByRole('option', { name: 'Alpha Co' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('option', { name: 'Bravo Co' })).toHaveAttribute('aria-selected', 'false');
  });

  it('still selects when the workspace context exposes no setter', async () => {
    // The optional call is load-bearing: WorkspaceHome can render the trigger
    // before the provider supplies setPendingOrgId, and a missing setter must
    // not throw the picker away.
    wsBox.setPendingOrgId = undefined;
    mockListOrgs.mockResolvedValue(ORGS);
    await mount();
    fireEvent.click(await screen.findByRole('button', { name: /Organization/ }));
    fireEvent.click(screen.getByRole('option', { name: 'Bravo Co' }));

    expect(screen.queryByRole('listbox')).toBeNull();
    expect(screen.getByRole('button', { name: /Organization/ })).toHaveTextContent('Bravo Co');
  });
});
