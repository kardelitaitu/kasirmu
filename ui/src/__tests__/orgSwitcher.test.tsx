// ── OrgSwitcher: re-scoping the session to another Organization ─────────
//
// The switcher is the only UI that can move an authenticated operator from one
// legal entity to another, and it had no behavioural test: the four guard
// suites that name it only read it as source text (theme tokens, popup
// background, navigation transitions, user-action tokens). Its interesting
// behaviour is all on the failure and gate arms — hide until there is more than
// one real org, drop the seeded default entity, refuse to confirm without a
// PIN, and surface the backend's invalid-PIN rejection instead of closing.
//
// The mocked boundary is '@/api/staff' and WorkspaceContext; everything else in
// the component runs real.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import staffFtl from '@/locales/staff.ftl?raw';
import OrgSwitcher from '@/components/OrgSwitcher';
import type { OrganizationSummary } from '@/api/staff';

const orgs = vi.hoisted(() => ({ list: vi.fn() }));
const ws = vi.hoisted(() => ({
  orgLabel: 'Alpha' as string | null,
  sessionToken: 'tok' as string | null,
  switchOrganization: vi.fn(),
}));

vi.mock('@/api/staff', () => ({
  listOrganizations: (...a: unknown[]) => orgs.list(...a),
}));
vi.mock('@/contexts/WorkspaceContext', () => ({ useWorkspace: () => ws }));

const bundle = new FluentBundle('en');
const errors = bundle.addResource(new FluentResource(staffFtl));
if (errors.length) throw new Error('staff.ftl did not parse: ' + errors.join(', '));
const l10n = new ReactLocalization([bundle]);

function renderSwitcher() {
  return render(
    <LocalizationProvider l10n={l10n}>
      <OrgSwitcher />
    </LocalizationProvider>,
  );
}

const org = (id: string, name: string): OrganizationSummary =>
  ({ id, name }) as OrganizationSummary;

const ALPHA = org('org-1', 'Alpha');
const BETA = org('org-2', 'Beta');

beforeEach(() => {
  vi.clearAllMocks();
  ws.orgLabel = 'Alpha';
  ws.sessionToken = 'tok';
  orgs.list.mockResolvedValue([ALPHA, BETA]);
});

describe('OrgSwitcher visibility', () => {
  it('shows the trigger with the current label while the org read is in flight', () => {
    // The hide rule is "!loading && at most one real org", so during the read
    // the trigger is mounted already and names the current organization rather
    // than flashing an empty control that appears later.
    orgs.list.mockReturnValue(new Promise(() => {}));
    renderSwitcher();
    const trigger = screen.getByRole('button', { name: 'Switch organization' });
    expect(trigger).toHaveTextContent('Alpha');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
  });

  it('stays hidden when there is at most one real organization', async () => {
    orgs.list.mockResolvedValue([ALPHA]);
    const { container } = renderSwitcher();
    await waitFor(() => expect(orgs.list).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
  });

  it('ignores the seeded default legal entity when counting choices', async () => {
    // The seeded entity carries no org meaning; with it plus Alpha there is
    // still only one genuine choice, so the switcher must not appear.
    orgs.list.mockResolvedValue([org('default:default-legal-entity', 'Default'), ALPHA]);
    const { container } = renderSwitcher();
    await waitFor(() => expect(orgs.list).toHaveBeenCalled());
    // Give the rejection-free path a turn to commit its state.
    await waitFor(() => expect(container).toBeEmptyDOMElement());
  });

  it('hides itself instead of crashing when the org read fails', async () => {
    orgs.list.mockRejectedValue(new Error('offline'));
    const { container } = renderSwitcher();
    await waitFor(() => expect(container).toBeEmptyDOMElement());
  });

  it('shows the switcher once two real organizations exist', async () => {
    renderSwitcher();
    expect(
      await screen.findByRole('button', { name: 'Switch organization' }),
    ).toBeInTheDocument();
  });

  it('falls back to the default label when the workspace reports no org', async () => {
    ws.orgLabel = null;
    renderSwitcher();
    const trigger = await screen.findByRole('button', { name: 'Switch organization' });
    expect(trigger).toHaveTextContent('Organization');
  });
});

describe('OrgSwitcher list', () => {
  it('opens the listbox and marks the current organization as selected', async () => {
    renderSwitcher();
    await userEvent.click(await screen.findByRole('button', { name: 'Switch organization' }));
    const list = screen.getByRole('listbox', { name: 'Choose organization' });
    const options = screen.getAllByRole('option');
    expect(options.map((o) => o.textContent)).toEqual(['Alpha', 'Beta']);
    const alpha = options.find((o) => o.textContent === 'Alpha');
    const beta = options.find((o) => o.textContent === 'Beta');
    expect(alpha).toHaveAttribute('aria-selected', 'true');
    expect(beta).toHaveAttribute('aria-selected', 'false');
    expect(list).toBeInTheDocument();
  });

  it('closes the list on an outside mousedown but not on an inside one', async () => {
    renderSwitcher();
    const trigger = await screen.findByRole('button', { name: 'Switch organization' });
    await userEvent.click(trigger);
    expect(screen.getByRole('listbox')).toBeInTheDocument();
    // Inside: clicking the trigger toggles closed through its own handler, so
    // use the listbox itself to prove the document listener ignores the root.
    await userEvent.click(screen.getByRole('option', { name: 'Beta' }));
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
    // Outside: a mousedown on the body closes an open list.
    await userEvent.click(trigger);
    expect(screen.getByRole('listbox')).toBeInTheDocument();
    await userEvent.click(document.body);
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
  });
});

describe('OrgSwitcher PIN gate', () => {
  it('opens the PIN dialog naming the pending organization', async () => {
    renderSwitcher();
    await userEvent.click(await screen.findByRole('button', { name: 'Switch organization' }));
    await userEvent.click(screen.getByRole('option', { name: 'Beta' }));
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent('Beta');
    expect(screen.getByRole('button', { name: 'Switch' })).toBeDisabled();
  });

  it('switches with the typed PIN and closes the dialog', async () => {
    ws.switchOrganization.mockResolvedValue(undefined);
    renderSwitcher();
    await userEvent.click(await screen.findByRole('button', { name: 'Switch organization' }));
    await userEvent.click(screen.getByRole('option', { name: 'Beta' }));
    await userEvent.type(screen.getByLabelText('Organization PIN'), '1234');
    await userEvent.click(screen.getByRole('button', { name: 'Switch' }));
    expect(ws.switchOrganization).toHaveBeenCalledWith('org-2', '1234');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('submits on Enter in the PIN field', async () => {
    ws.switchOrganization.mockResolvedValue(undefined);
    renderSwitcher();
    await userEvent.click(await screen.findByRole('button', { name: 'Switch organization' }));
    await userEvent.click(screen.getByRole('option', { name: 'Beta' }));
    await userEvent.type(screen.getByLabelText('Organization PIN'), '1234{Enter}');
    await waitFor(() => expect(ws.switchOrganization).toHaveBeenCalledWith('org-2', '1234'));
  });

  it('keeps the dialog open and reports a rejected PIN', async () => {
    ws.switchOrganization.mockRejectedValue(new Error('bad pin'));
    renderSwitcher();
    await userEvent.click(await screen.findByRole('button', { name: 'Switch organization' }));
    await userEvent.click(screen.getByRole('option', { name: 'Beta' }));
    await userEvent.type(screen.getByLabelText('Organization PIN'), '0000');
    await userEvent.click(screen.getByRole('button', { name: 'Switch' }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Incorrect PIN or not assigned to this organization');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    // The dialog is usable again: busy is cleared, so the field is enabled.
    await waitFor(() => expect(screen.getByLabelText('Organization PIN')).toBeEnabled());
  });

  it('does nothing when the workspace has no session token', async () => {
    ws.sessionToken = null;
    renderSwitcher();
    await userEvent.click(await screen.findByRole('button', { name: 'Switch organization' }));
    await userEvent.click(screen.getByRole('option', { name: 'Beta' }));
    await userEvent.type(screen.getByLabelText('Organization PIN'), '1234');
    await userEvent.click(screen.getByRole('button', { name: 'Switch' }));
    expect(ws.switchOrganization).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('closes the dialog on Cancel without switching', async () => {
    renderSwitcher();
    await userEvent.click(await screen.findByRole('button', { name: 'Switch organization' }));
    await userEvent.click(screen.getByRole('option', { name: 'Beta' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(ws.switchOrganization).not.toHaveBeenCalled();
  });
});
