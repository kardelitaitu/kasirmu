// ── StaffRoster: the toolbar, the ordering rules and the card fallbacks ──
//
// The roster had no suite of its own: StaffManagementScreen mounts it, and those
// tests are about the SCREEN (load, create, deactivate), so the filter chips, the
// two sort modes, the three-rule ordering inside a role group and every per-card
// fallback had never been driven.

import { describe, it, expect, vi } from 'vitest';
import { screen, fireEvent } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import staffFtl from '@/locales/staff.ftl?raw';
import { StaffRoster } from '@/features/staff/components/StaffRoster';
import type { StaffMemberDto } from '@/api/staff';

const assignment = (over: Record<string, unknown> = {}) => ({
  scope_mode: 'scoped',
  branches_all: true,
  branch_ids: [],
  workspaces_all: false,
  workspace_keys: ['restaurant'],
  scope_type: 'organization',
  scope_id: null,
  ...over,
});

const member = (over: Record<string, unknown>): StaffMemberDto => ({
  id: 'staff-x',
  username: 'user',
  display_name: 'User Name',
  role_id: 'role-staff',
  role_name: 'staff',
  is_active: true,
  national_id_masked: '****1234',
  is_profile_complete: true,
  assignment: assignment(),
  created_at: '2026-01-01T00:00:00Z',
  avatar: null,
  phone: null,
  ...over,
} as unknown as StaffMemberDto);

const cardOrder = () =>
  Array.from(document.querySelectorAll('[data-testid^="staff-card-"]')).map((el) =>
    (el.getAttribute('data-testid') ?? '').replace('staff-card-', ''),
  );

const renderRoster = async (props: Record<string, unknown> = {}) => {
  const onEdit = vi.fn();
  const view = await renderInAct(
    withFluent(
      <StaffRoster
        staff={[]}
        roleCount={0}
        workspaceNameMap={new Map()}
        workspacesUnavailable={false}
        onEdit={onEdit}
        {...(props as object)}
      />,
      staffFtl,
    ),
  );
  return { onEdit, view };
};

const ROSTER: StaffMemberDto[] = [
  member({ id: 'owner-1', username: 'zack', display_name: 'Zack Owner', role_id: 'role-owner', role_name: 'owner', created_at: '2026-01-01T00:00:00Z' }),
  member({ id: 'mgr-1', username: 'bob', display_name: 'Bob Manager', role_id: 'role-manager', role_name: 'manager', is_active: false, created_at: '2026-02-01T00:00:00Z', phone: '+62 811' }),
  member({ id: 'staff-1', username: 'jane', display_name: 'Jane Staff', role_id: 'role-staff', role_name: 'staff', national_id_masked: '****6789', created_at: '2026-03-01T00:00:00Z', staff_code: 'STF-9' }),
];
describe('StaffRoster — stats and filters', () => {
  it('counts the roster on the chips and prints the role count', async () => {
    await renderRoster({ staff: ROSTER, roleCount: 4, workspaceNameMap: new Map([['restaurant', 'Restaurant']]) });
    expect(screen.getByTestId('staff-stat-total').textContent).toBe('3');
    expect(screen.getByTestId('staff-stat-active').textContent).toBe('2');
    expect(screen.getByTestId('staff-stat-inactive').textContent).toBe('1');
    expect(screen.getByTestId('staff-stat-roles').textContent).toBe('4');
    expect(screen.getByTestId('staff-filter-all').getAttribute('aria-selected')).toBe('true');
  });

  it('narrows to the inactive members and back', async () => {
    await renderRoster({ staff: ROSTER, workspaceNameMap: new Map() });
    expect(cardOrder()).toEqual(['owner-1', 'mgr-1', 'staff-1']);
    fireEvent.click(screen.getByTestId('staff-filter-inactive'));
    expect(cardOrder()).toEqual(['mgr-1']);
    expect(screen.getByTestId('staff-filter-inactive').getAttribute('aria-selected')).toBe('true');
    fireEvent.click(screen.getByTestId('staff-filter-active'));
    expect(cardOrder()).toEqual(['owner-1', 'staff-1']);
    fireEvent.click(screen.getByTestId('staff-filter-all'));
    expect(cardOrder()).toHaveLength(3);
  });
});

describe('StaffRoster — search', () => {
  it('matches name, username, masked id and staff code, case-insensitively', async () => {
    await renderRoster({ staff: ROSTER, workspaceNameMap: new Map() });
    const search = screen.getByTestId('staff-search');

    fireEvent.change(search, { target: { value: 'BOB' } });
    expect(cardOrder()).toEqual(['mgr-1']);

    fireEvent.change(search, { target: { value: 'jane' } });
    expect(cardOrder()).toEqual(['staff-1']);

    fireEvent.change(search, { target: { value: '6789' } });
    expect(cardOrder()).toEqual(['staff-1']);

    // The staff code is the FOURTH field: reaching it means the other three missed.
    fireEvent.change(search, { target: { value: 'stf-9' } });
    expect(cardOrder()).toEqual(['staff-1']);
  });

  it('shows the clear control only while there is something to clear', async () => {
    await renderRoster({ staff: ROSTER, workspaceNameMap: new Map() });
    const search = screen.getByTestId('staff-search');
    const clear = document.querySelector('.staff-mgmt-search-clear') as HTMLElement;
    expect(clear.getAttribute('aria-hidden')).toBe('true');
    expect(clear.getAttribute('tabindex')).toBe('-1');

    fireEvent.change(search, { target: { value: 'zzz' } });
    expect(screen.getByText('No staff match your search')).toBeInTheDocument();
    expect(clear.getAttribute('aria-hidden')).toBe('false');
    expect(clear.getAttribute('tabindex')).toBe('0');

    fireEvent.click(clear);
    expect((search as HTMLInputElement).value).toBe('');
    expect(cardOrder()).toHaveLength(3);
  });

  it('looks at the staff code of a member who owns one but does not match', async () => {
    // A member whose code exists and whose code does NOT match: the search must
    // still consult it (the optional call) and then filter them out.
    await renderRoster({ staff: ROSTER, workspaceNameMap: new Map() });
    fireEvent.change(screen.getByTestId('staff-search'), { target: { value: 'nobody' } });
    expect(cardOrder()).toEqual([]);
    expect(screen.getByText('No staff match your search')).toBeInTheDocument();
  });
});

describe('StaffRoster — ordering', () => {
  it('groups by role in hierarchy order, heading printed in lower case', async () => {
    await renderRoster({ staff: ROSTER, workspaceNameMap: new Map() });
    const headings = Array.from(document.querySelectorAll('.staff-mgmt-role-group-title')).map((h) => h.textContent);
    expect(headings).toEqual(['owner', 'manager', 'staff']);
  });

  it('puts the older member first inside one role group', async () => {
    const young = member({ id: 'mgr-young', display_name: 'Young Manager', role_id: 'role-manager', role_name: 'manager', created_at: '2026-04-01T00:00:00Z' });
    const old = member({ id: 'mgr-old', display_name: 'Old Manager', role_id: 'role-manager', role_name: 'manager', created_at: '2026-02-01T00:00:00Z' });
    await renderRoster({ staff: [young, old], workspaceNameMap: new Map() });
    expect(cardOrder()).toEqual(['mgr-old', 'mgr-young']);
  });

  it('orders by name when the sort is switched', async () => {
    await renderRoster({ staff: ROSTER, workspaceNameMap: new Map() });
    fireEvent.change(screen.getByTestId('staff-sort'), { target: { value: 'name' } });
    expect(cardOrder()).toEqual(['mgr-1', 'staff-1', 'owner-1']);
    expect(document.querySelector('.staff-mgmt-role-groups')).toBeNull();
  });

  it('breaks an equal-rank tie on the role NAME, then on age', async () => {
    // 'role-owner' and 'owner' both rank 5 but are different strings: the tie is
    // broken alphabetically first, so the two groups never interleave.
    await renderRoster({
      staff: [
        member({ id: 'b', display_name: 'Bee', role_id: 'owner', role_name: 'owner', created_at: '2026-01-01T00:00:00Z' }),
        member({ id: 'a', display_name: 'Ay', role_id: 'owner', role_name: 'role-owner', created_at: '2026-05-01T00:00:00Z' }),
      ],
      workspaceNameMap: new Map(),
    });
    expect(cardOrder()).toEqual(['b', 'a']);
  });

  it('resolves a rank from the role id when the role name is a custom label', async () => {
    await renderRoster({
      staff: [
        member({ id: 'plain', display_name: 'Plain Staff', role_id: 'role-staff', role_name: 'staff' }),
        member({ id: 'custom-mgr', display_name: 'Supervisor', role_id: 'role-manager', role_name: 'Supervisor' }),
      ],
      workspaceNameMap: new Map(),
    });
    expect(cardOrder()).toEqual(['custom-mgr', 'plain']);
  });

  it('sinks members whose role is unknown everywhere', async () => {
    await renderRoster({
      staff: [
        member({ id: 'staff-a', display_name: 'Staff A', role_id: 'role-staff', role_name: 'staff' }),
        member({ id: 'ghost-b', display_name: 'Ghost B', role_id: 'custom-1', role_name: 'Ghost' }),
        member({ id: 'ghost-a', display_name: 'Ghost A', role_id: 'custom-1', role_name: 'Ghost' }),
        // No role id at all: the rank lookup has nothing else to consult and falls
        // through to 0 rather than defaulting a custom label to a preset.
        member({ id: 'ghost-no-id', display_name: 'Ghost C', role_id: undefined, role_name: 'Phantom' }),
      ],
      workspaceNameMap: new Map(),
    });
    // Rank 0 members sit below the lowest known role, alphabetical among themselves.
    expect(cardOrder()).toEqual(['staff-a', 'ghost-a', 'ghost-b', 'ghost-no-id']);
  });

  it('sinks a member with no creation stamp below the dated ones', async () => {
    await renderRoster({
      // The comparator runs as (candidate, incumbent), so the DATED member has to be
      // the second element for the hasA-and-not-hasB arm to be the one under test.
      staff: [
        member({ id: 'undated', display_name: 'Undated', role_id: 'role-staff', role_name: 'staff', created_at: undefined }),
        member({ id: 'dated', display_name: 'Dated', role_id: 'role-staff', role_name: 'staff', created_at: '2026-02-01T00:00:00Z' }),
      ],
      workspaceNameMap: new Map(),
    });
    // `hasA && !hasB` returns -1, so a member WITH a stamp sorts before one without:
    // an unknown creation date never displaces a known one from the top of the group.
    expect(cardOrder()).toEqual(['dated', 'undated']);
  });

  it('keeps the dated member above the undated one when the order is reversed', async () => {
    // The mirror of the arm above: with the UNDATED member as the candidate, the
    // comparator returns 1 for it instead of -1 for the other. Both arms exist so a
    // sort cannot depend on which member V8 happens to hand the comparator first.
    await renderRoster({
      staff: [
        member({ id: 'dated', display_name: 'Dated', role_id: 'role-staff', role_name: 'staff', created_at: '2026-02-01T00:00:00Z' }),
        member({ id: 'undated', display_name: 'Aaa Undated', role_id: 'role-staff', role_name: 'staff', created_at: undefined }),
      ],
      workspaceNameMap: new Map(),
    });
    expect(cardOrder()).toEqual(['dated', 'undated']);
  });

  it('falls back to name and then id when neither member has a stamp', async () => {
    await renderRoster({
      staff: [
        member({ id: 'zz', display_name: 'Same', role_id: 'role-staff', role_name: 'staff', created_at: undefined }),
        member({ id: 'aa', display_name: 'Same', role_id: 'role-staff', role_name: 'staff', created_at: undefined }),
        member({ id: 'mm', display_name: 'Aaron', role_id: 'role-staff', role_name: 'staff', created_at: undefined }),
      ],
      workspaceNameMap: new Map(),
    });
    expect(cardOrder()).toEqual(['mm', 'aa', 'zz']);
  });

  it('keeps equal timestamps in name order', async () => {
    const stamp = '2026-02-01T00:00:00Z';
    await renderRoster({
      staff: [
        member({ id: 'beta', display_name: 'Beta', role_id: 'role-staff', role_name: 'staff', created_at: stamp }),
        member({ id: 'alpha', display_name: 'Alpha', role_id: 'role-staff', role_name: 'staff', created_at: stamp }),
      ],
      workspaceNameMap: new Map(),
    });
    expect(cardOrder()).toEqual(['alpha', 'beta']);
  });
});

describe('StaffRoster — the cards', () => {
  it('colours the role badge per role, including a tenant label and an unknown one', async () => {
    await renderRoster({
      staff: [
        member({ id: 'o', display_name: 'Owner', role_name: 'owner' }),
        member({ id: 'm', display_name: 'Manager', role_name: 'manager' }),
        member({ id: 'c', display_name: 'Custom', role_name: 'custom' }),
        member({ id: 'u', display_name: 'Unknown', role_name: 'wizard' }),
        member({ id: 'aud', display_name: 'Auditor', role_name: 'auditor' }),
        member({ id: 'aud-role', display_name: 'Role Auditor', role_name: 'role-auditor' }),
      ],
      workspaceNameMap: new Map(),
    });
    const badgeOf = (id: string) =>
      document.querySelector('[data-testid="staff-card-' + id + '"] .badge')?.className ?? '';
    expect(badgeOf('o')).toContain('badge--warning');
    expect(badgeOf('m')).toContain('badge--info');
    expect(badgeOf('c')).toContain('badge--default');
    expect(badgeOf('u')).toContain('badge--default');
    expect(badgeOf('aud')).toContain('badge--success');
    expect(badgeOf('aud-role')).toContain('badge--success');
  });

  it('names the workspace assignment, falling back to the key and then to an empty mark', async () => {
    await renderRoster({
      staff: [
        member({ id: 'all', display_name: 'All', assignment: assignment({ scope_mode: 'global' }) }),
        member({ id: 'named', display_name: 'Named', assignment: assignment({ workspace_keys: ['restaurant'] }) }),
        member({ id: 'unknown-key', display_name: 'Unknown Key', assignment: assignment({ workspace_keys: ['kitchen'] }) }),
        member({ id: 'none', display_name: 'None', assignment: assignment({ workspace_keys: [] }) }),
        member({ id: 'all-ws', display_name: 'All Ws', assignment: assignment({ workspaces_all: true }) }),
      ],
      workspaceNameMap: new Map([['restaurant', 'Restaurant Floor']]),
    });
    const metaOf = (id: string) =>
      document.querySelector('[data-testid="staff-card-' + id + '"] .staff-mgmt-meta-val')?.textContent ?? '';
    expect(metaOf('all')).toBe('All');
    expect(metaOf('all-ws')).toBe('All');
    expect(metaOf('named')).toBe('Restaurant Floor');
    // Not in the map: the raw key is honest; inventing a name would not be.
    expect(metaOf('unknown-key')).toBe('kitchen');
    expect(metaOf('none')).toBe('\u2014');
  });

  it('marks a missing phone and prints a present one, and shows the staff code badge', async () => {
    await renderRoster({
      staff: [
        member({ id: 'no-phone', display_name: 'No Phone', phone: null }),
        member({ id: 'phone', display_name: 'Phone', phone: '+62 811 222', staff_code: 'STF-1' }),
      ],
      workspaceNameMap: new Map(),
    });
    const phoneOf = (id: string) =>
      document.querySelector('[data-testid="staff-card-' + id + '"] .staff-mgmt-meta-val--empty, [data-testid="staff-card-' + id + '"] .staff-mgmt-mono')?.textContent ?? '';
    expect(phoneOf('no-phone')).toBe('\u2014');
    expect(phoneOf('phone')).toBe('+62 811 222');
    expect(screen.getByText('#STF-1')).toBeInTheDocument();
  });

  it('marks an inactive member and hands the whole card to onEdit', async () => {
    const { onEdit } = await renderRoster({
      staff: [member({ id: 'off', display_name: 'Off Duty', is_active: false })],
      workspaceNameMap: new Map(),
    });
    const card = screen.getByTestId('staff-edit-off');
    expect(card.className).toContain('staff-mgmt-card--inactive');
    expect(document.querySelector('.staff-mgmt-status-pill--inactive')).not.toBeNull();
    fireEvent.click(card);
    expect(onEdit).toHaveBeenCalledWith(expect.objectContaining({ id: 'off' }));
  });

  it('keeps the cards up when workspace data failed, and says so', async () => {
    await renderRoster({ staff: ROSTER, workspaceNameMap: new Map(), workspacesUnavailable: true });
    const banner = document.querySelector('.staff-mgmt-ws-unavailable');
    expect(banner).not.toBeNull();
    expect(banner?.getAttribute('role')).toBe('status');
    expect(cardOrder()).toHaveLength(3);
  });
});
